//! TemplateFeature centers its rotated offset independently on the two
//! horizontal axes and consumes a palette draw even for a single palette.
mod fossil;
use super::{Grid, Random, RandomSource, SpringTick, invalid};
use crate::nbt::Compound;
use crate::random::{LegacyRandomSource, position_seed};
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::caverns::sulfur::{read_entity, set_entity};
use crate::terrain::ore::liquids::{Source, Waterlogging, wet_state};
use crate::terrain::read::int;
use crate::terrain::structure::TempleContainer;
pub(super) use fossil::Fossil;
use serde_json::Value;
use std::io;

type Pos = [i32; 3];

pub(super) struct Template {
    size: Pos,
    // Relative to the center, in the palette's original block order.
    cells: Vec<(Pos, usize)>,
    palette: Vec<State>,
    water: u32,
    entities: Vec<(usize, String, Compound)>,
}

struct State {
    dry: u32,
    wet: u32,
    post: Option<i32>,
    source: Source,
}

impl Template {
    pub(super) fn read(
        data: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let width = int(&data["width"])?;
        let height = int(&data["height"])?;
        let depth = int(&data["depth"])?;
        let states = data["states"]
            .as_array()
            .ok_or_else(|| invalid("missing template states"))?;
        let cells = data["cells"]
            .as_array()
            .ok_or_else(|| invalid("missing template cells"))?;
        if !(1..=33).contains(&width)
            || !(1..=33).contains(&depth)
            || !(1..=512).contains(&height)
            || states.is_empty()
            || states.len() % 4 != 0
            || states.len() > 4096
            || cells.is_empty()
            || cells.len() > (width * height * depth) as usize
        {
            return Err(invalid("invalid feature template shape"));
        }
        let palette = states
            .iter()
            .map(|value| {
                let id = int(value)? as u32;
                let name = registry
                    .block_state(id)
                    .ok_or_else(|| invalid("missing feature template state"))?
                    .name
                    .as_str();
                let post = match name {
                    "minecraft:brown_mushroom" | "minecraft:red_mushroom" => Some(0),
                    "minecraft:magma_block" | "minecraft:soul_sand" => Some(1),
                    _ => None,
                };
                Ok(State {
                    dry: id,
                    wet: wet_state(registry, id),
                    source: Source::at(registry, id),
                    post,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        let nbt = data["entities"]
            .as_object()
            .ok_or_else(|| invalid("missing feature template entities"))?;
        let mut entries = Vec::with_capacity(cells.len());
        let mut entities = Vec::new();
        for (i, packed) in cells.iter().enumerate() {
            let n = int(packed)?;
            let (x, y, z, base) = (
                (n >> 10) & 63,
                n >> 22,
                (n >> 16) & 63,
                ((n & 1023) * 4) as usize,
            );
            if x >= width || z >= depth || y < 0 || y >= height || base >= palette.len() {
                return Err(invalid("invalid feature template block"));
            }
            entries.push(([x - width / 2, y, z - depth / 2], base));
            let id = palette[base].dry;
            let name = &registry.block_states()[id as usize].name;
            if name == "minecraft:suspicious_sand" {
                // The desert well's RuleProcessor always overwrites the
                // suspicious sand loot and seeds it at the transformed cell.
                entities.push((i, name.clone(), Compound::new()));
                continue;
            }
            let tag = nbt
                .get(&i.to_string())
                .or_else(|| (name == "minecraft:potent_sulfur").then_some(&root["potent_sulfur"]));
            if let Some(tag) = tag {
                if !registry
                    .block_metadata(id)
                    .is_some_and(|m| m.has_block_entity)
                {
                    return Err(invalid("template entity on ordinary block"));
                }
                entities.push((i, name.clone(), read_entity(tag, name)?));
            }
        }
        Ok(Self {
            size: [width, height, depth],
            water: registry
                .default_block_state("minecraft:water")
                .ok_or_else(|| invalid("missing water"))?,
            cells: entries,
            palette,
            entities,
        })
    }

    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        center: Pos,
    ) -> io::Result<()> {
        let rotation = random.next_bounded(4) as usize;
        self.place_rotated(grid, random, center, rotation, |_, _, _, id| Some(id))
    }

    fn place_rotated(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
        rotation: usize,
        mut process: impl FnMut(&Grid, &mut Random, Pos, u32) -> Option<u32>,
    ) -> io::Result<()> {
        random.next_bounded(1);
        let at = |[dx, dy, dz]: Pos| {
            let (dx, dz) = [(dx, dz), (-dz, dx), (-dx, -dz), (dz, -dx)][rotation];
            [x + dx, y + dy, z + dz]
        };
        let mut liquids = Waterlogging::default();
        let mut placed = Vec::with_capacity(self.cells.len());
        for &(offset, base) in &self.cells {
            let p = at(offset);
            let state = &self.palette[base + rotation];
            let Some(dry) = process(grid, random, p, state.dry) else {
                continue;
            };
            if grid.index(p).is_none() {
                continue;
            }
            placed.push(p);
            // The only state-changing feature processor replaces coal ore
            // with deepslate diamond ore. Both are inert full blocks.
            let wet = if dry == state.dry { state.wet } else { dry };
            let id = liquids.place(p, dry, wet, state.source, || grid.state(p).plant.source);
            grid.set(p, id);
            if id != dry {
                grid.fluid_ticks.push(SpringTick::water(p, self.water));
            }
            if let Some(dy) = state.post {
                let post = [p[0], p[1] + dy, p[2]];
                if grid.index(post).is_some() {
                    grid.post_processing.push(post);
                }
            }
        }
        liquids.fill_grid(grid, |grid, p, id| {
            grid.set(p, id);
            grid.fluid_ticks.push(SpringTick::water(p, self.water));
        });
        for (i, block, nbt) in &self.entities {
            let p = at(self.cells[*i].0);
            if grid.index(p).is_some() {
                if block == "minecraft:suspicious_sand" {
                    let [x, y, z] = p;
                    let container = TempleContainer {
                        pos: p,
                        id: "minecraft:brushable_block",
                        loot_table: "minecraft:archaeology/desert_well",
                        loot_seed: LegacyRandomSource::new(position_seed(x, y, z)).next_long(),
                    };
                    set_entity(grid, p, block, &container.to_nbt());
                } else {
                    set_entity(grid, p, block, nbt);
                }
            }
        }

        if let Some(registry) = grid.registry {
            let edges = crate::terrain::structure::feature_edges(
                registry,
                &|p| grid.template_state(p),
                &placed,
            )?;
            for (p, id) in edges.blocks {
                // The placement region permits writes in the source chunk
                // and its eight immediate neighbors only.
                let dx = (p[0] >> 4) - grid.nw_x - (grid.center % grid.width) as i32;
                let dz = (p[2] >> 4) - grid.nw_z - (grid.center / grid.width) as i32;
                if dx.abs() <= 1 && dz.abs() <= 1 && grid.state_id(p) != id {
                    grid.set(p, id);
                }
            }
            grid.block_ticks.extend(edges.ticks);
            grid.fluid_ticks.extend(edges.fluids);
        }
        Ok(())
    }
}
