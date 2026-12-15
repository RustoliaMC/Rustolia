//! CavePlacements applies its scan and vertical offset before the biome
//! filter. The same origin can therefore decorate a different vertical biome.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{list, text};
use serde_json::Value;

mod column;
mod patch;
use column::{CaveVines, Dripleaf};
pub(super) use patch::Ground;
use patch::{Cover, PatchKind};

type Pos = [i32; 3];
pub(in crate::terrain::ore) const NAMES: [&str; 7] = [
    "minecraft:rooted_sulfur_spring",
    "minecraft:rooted_azalea_tree",
    "minecraft:cave_vines",
    "minecraft:spore_blossom",
    "minecraft:lush_caves_vegetation",
    "minecraft:lush_caves_ceiling_vegetation",
    "minecraft:lush_caves_clay",
];

fn state(registry: &RegistrySnapshot, name: &str) -> io::Result<u32> {
    registry
        .default_block_state(name)
        .ok_or_else(|| invalid("missing lush cave block"))
}

fn properties(registry: &RegistrySnapshot, name: &str, values: &[(&str, &str)]) -> io::Result<u32> {
    registry
        .block_state_id(name, values)
        .ok_or_else(|| invalid("missing cave plant state"))
}

pub(in crate::terrain::ore) struct Planting {
    dy: i32,
    kind: Kind,
}

enum Kind {
    Vines(CaveVines),
    Blossom(u32),
    Rooted(roots::RootSystem),
    Patch(Ground, Box<Cover>),
}

impl Planting {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        tree: Arc<Tree>,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [count, square, range, scan, offset, biome] = list(&row["placement"])? else {
            return Err(invalid("invalid lush cave placement"));
        };
        let (tries, dy, expected, kind) = match text(&row["name"])? {
            "minecraft:rooted_azalea_tree" | "minecraft:rooted_sulfur_spring" => (
                2,
                1,
                "minecraft:root_system",
                Kind::Rooted(roots::RootSystem::read(tree, root, row, registry)?),
            ),
            "minecraft:cave_vines" => (
                188,
                1,
                "minecraft:block_column",
                Kind::Vines(CaveVines::read(registry)?),
            ),
            "minecraft:spore_blossom" => (
                25,
                1,
                "minecraft:simple_block",
                Kind::Blossom(state(registry, "minecraft:spore_blossom")?),
            ),
            "minecraft:lush_caves_vegetation" => (
                125,
                -1,
                "minecraft:vegetation_patch",
                Kind::Patch(
                    Ground::read(root, registry, PatchKind::Floor)?,
                    Box::new(Cover::moss(registry)?),
                ),
            ),
            "minecraft:lush_caves_ceiling_vegetation" => (
                125,
                1,
                "minecraft:vegetation_patch",
                Kind::Patch(
                    Ground::read(root, registry, PatchKind::Ceiling)?,
                    Box::new(Cover::Vines(CaveVines::read(registry)?)),
                ),
            ),
            "minecraft:lush_caves_clay" => (
                62,
                -1,
                "minecraft:random_boolean_selector",
                Kind::Patch(
                    Ground::read(root, registry, PatchKind::Clay)?,
                    Box::new(Cover::Dripleaf(Dripleaf::read(root, registry)?)),
                ),
            ),
            _ => return Err(invalid("unknown lush cave feature")),
        };
        let count = match Count::read(count)? {
            Count::Uniform(1, 2) if matches!(kind, Kind::Rooted(_)) => Count::Uniform(1, 2),
            Count::Fixed(n) if !matches!(kind, Kind::Rooted(_)) && n == tries => Count::Fixed(n),
            _ => return Err(invalid("unsupported lush cave count")),
        };
        if row["definition"]["type"] != expected
            || square["type"] != "minecraft:in_square"
            || range["type"] != "minecraft:height_range"
            || range["height"]["type"] != "minecraft:uniform"
            || range["height"]["min_inclusive"]["above_bottom"] != 0
            || range["height"]["max_inclusive"]["absolute"] != 256
            || scan["type"] != "minecraft:environment_scan"
            || scan["max_steps"] != 12
            || scan["direction_of_search"] != if dy == 1 { "up" } else { "down" }
            || offset["type"] != "minecraft:offset"
            || offset["y"] != -dy
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("unsupported lush cave placement"));
        }
        Ok((
            count,
            Placement::Range(Height {
                low: -64,
                high: 256,
                plateau: None,
            }),
            Feature::Lush(Box::new(Self { dy, kind })),
        ))
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        mut pos: Pos,
        biomes: &[bool],
    ) -> io::Result<bool> {
        // The terminal cell may be the first one that failed ONLY_IN_AIR.
        for _ in 0..12 {
            if !grid.state(pos).plant.air_tag {
                return Ok(false);
            }
            pos[1] += self.dy;
            if grid.index(pos).is_none() {
                return Ok(false);
            }
            let target = grid.state(pos);
            let found = match self.kind {
                Kind::Vines(_) => target.plant.faces & 1 != 0,
                _ => target.legacy_solid,
            };
            if found {
                let supports_center = target.plant.center_down;
                pos[1] -= self.dy;
                if !biomes[grid.biome(pos)] {
                    return Ok(false);
                }
                return Ok(match &self.kind {
                    Kind::Rooted(roots) => roots.place(grid, random, pos)?,
                    Kind::Blossom(id) => {
                        if !supports_center || grid.state(pos).plant.water {
                            return Ok(false);
                        }
                        grid.set(pos, *id);
                        true
                    }
                    Kind::Vines(vines) => {
                        vines.place(grid, random, pos, false);
                        true
                    }
                    Kind::Patch(ground, cover) => ground.decorate(grid, random, pos, cover),
                });
            }
        }
        Ok(false)
    }
}
