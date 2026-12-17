//! SurfaceRelativeThresholdFilter uses the ocean floor even in dry caves.
//! The two placements deliberately draw X, Y and Z in different orders.
use super::*;
use crate::terrain::read::int;
mod lichen;
use lichen::Lichen;

pub(in crate::terrain::ore) enum Threshold {
    Magma {
        cover: Vec<u8>,
        water: u32,
        block: u32,
    },
    Lichen(Box<Lichen>),
}

impl Threshold {
    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
        tree: Arc<vegetation::Tree>,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [count, first, second, filter, biome] = list(&row["placement"])? else {
            return Err(invalid("missing surface threshold modifiers"));
        };
        let count = Count::read(count)?;
        let def = &row["definition"];
        let (square, range, limit, kind) = match text(&row["name"])? {
            "minecraft:underwater_magma" if matches!(count, Count::Uniform(44, 52)) => {
                if def["type"] != "minecraft:underwater_magma"
                    || def["floor_search_range"] != 5
                    || def["placement_radius_around_floor"] != 1
                    || def["placement_probability_per_valid_position"].as_f64() != Some(0.5)
                {
                    return Err(invalid("unexpected magma floor feature"));
                }
                let mut cover = (0..registry.block_states().len())
                    .map(|i| {
                        registry
                            .block_metadata(i as u32)
                            .map(|m| if m.solid_render { 63u8 } else { 0 })
                            .ok_or_else(|| invalid("missing magma face metadata"))
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                let mut previous = None;
                let entries = root["magma_cover"]
                    .as_array()
                    .filter(|entries| entries.len() <= cover.len())
                    .ok_or_else(|| invalid("invalid magma cover list"))?;
                for entry in entries {
                    let packed = int(entry)? as usize;
                    let id = packed >> 6;
                    if id >= cover.len() || previous.is_some_and(|n| id <= n) {
                        return Err(invalid("invalid magma covering faces"));
                    }
                    cover[id] = (packed & 63) as u8;
                    previous = Some(id);
                }
                (
                    first,
                    second,
                    -2,
                    Self::Magma {
                        cover,
                        water: block_id(registry, "minecraft:water")?,
                        block: state(registry, "minecraft:magma_block")?,
                    },
                )
            }
            "minecraft:glow_lichen" if matches!(count, Count::Uniform(104, 157)) => (
                second,
                first,
                -13,
                Self::Lichen(Box::new(Lichen::read(def, registry, tree)?)),
            ),
            _ => return Err(invalid("unknown surface threshold placement")),
        };
        if square["type"] != "minecraft:in_square"
            || range["type"] != "minecraft:height_range"
            || range["height"]["type"] != "minecraft:uniform"
            || range["height"]["min_inclusive"]["above_bottom"] != 0
            || range["height"]["max_inclusive"]["absolute"] != 256
            || filter["type"] != "minecraft:surface_relative_threshold_filter"
            || filter["heightmap"] != "OCEAN_FLOOR_WG"
            || filter["max_inclusive"] != limit
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("unsupported surface threshold"));
        }
        Ok((
            count,
            Placement::ChunkOrigin,
            Feature::Threshold(Box::new(kind)),
        ))
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, _, z]: Pos,
        biomes: &[bool],
    ) -> bool {
        let height = Height {
            low: grid.generation_min,
            high: 256,
            plateau: None,
        };
        let (pos, offset) = match self {
            Self::Magma { .. } => {
                let x = x + random.next_bounded(16);
                let z = z + random.next_bounded(16);
                ([x, height.sample(random), z], 2)
            }
            Self::Lichen(_) => {
                let y = height.sample(random);
                (
                    [x + random.next_bounded(16), y, z + random.next_bounded(16)],
                    13,
                )
            }
        };
        if pos[1] > grid.ocean_floor_wg(pos[0], pos[2]) - offset || !biomes[grid.biome(pos)] {
            return false;
        }
        match self {
            Self::Lichen(lichen) => lichen.place(grid, random, pos),
            Self::Magma {
                cover,
                water,
                block,
            } => magma(grid, random, pos, cover, *water, *block),
        }
    }
}

fn magma(
    grid: &mut Grid,
    random: &mut Random,
    [x, mut y, z]: Pos,
    cover: &[u8],
    water: u32,
    block: u32,
) -> bool {
    if grid.state([x, y, z]).block != water {
        return false;
    }
    // Column.scan starts at the origin and takes at most range - 1 steps.
    for _ in 1..5 {
        if grid.state([x, y, z]).block != water {
            break;
        }
        y -= 1;
    }
    if grid.state([x, y, z]).block == water {
        return false;
    }
    let mut placed = false;
    for zz in z - 1..=z + 1 {
        for yy in y - 1..=y + 1 {
            for xx in x - 1..=x + 1 {
                if random.next_float() >= 0.5 {
                    continue;
                }
                let p = [xx, yy, zz];
                let old = grid.state(p);
                if old.air || old.block == water {
                    continue;
                }
                let covered = [
                    ([xx, yy - 1, zz], 1),
                    ([xx, yy, zz - 1], 3),
                    ([xx + 1, yy, zz], 4),
                    ([xx, yy, zz + 1], 2),
                    ([xx - 1, yy, zz], 5),
                ];
                if covered
                    .into_iter()
                    .all(|(q, face)| cover[grid.state_id(q) as usize] & (1 << face) != 0)
                {
                    grid.set(p, block);
                    // Java 26.3 marks the cell above each magma placement,
                    // including solids and repeated locations. At this point
                    // the covering state may still change during decoration.
                    if !grid.generation_floors.is_empty() && yy < 319 {
                        grid.post_processing.push([xx, yy + 1, zz]);
                    }
                    placed = true;
                }
            }
        }
    }
    placed
}
