//! Cactus and sugar cane share BlockColumnFeature's upward probe and
//! truncation rules. Bamboo has a separate vertical growth and soil pass.
use super::compile::{is_air, water_filter};
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{float, int, list, text};
use serde_json::{Value, json};

pub(in crate::terrain::ore) const NAMES: [&str; 8] = [
    "minecraft:patch_cactus_desert",
    "minecraft:patch_cactus_decorated",
    "minecraft:patch_sugar_cane",
    "minecraft:patch_sugar_cane_desert",
    "minecraft:patch_sugar_cane_swamp",
    "minecraft:patch_sugar_cane_badlands",
    "minecraft:bamboo",
    "minecraft:bamboo_light",
];

type Pos = [i32; 3];
const SIDES: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

pub(in crate::terrain::ore) struct Stalk {
    support: Vec<u32>,
    kind: Kind,
}

enum Kind {
    Bamboo {
        probability: f32,
        dirt: Vec<u32>,
        podzol: u32,
        trunk: u32,
        small: u32,
        large: u32,
        tip: u32,
    },
    Column {
        spread: [i32; 3],
        attempts: i32,
        stem: u32,
        minimum: i32,
        cactus: Option<Cactus>,
    },
}

struct Cactus {
    flower: u32,
    lava: Vec<u32>,
    liquids: Vec<u32>,
}

impl Stalk {
    pub(super) fn is_structure_bamboo(&self) -> bool {
        matches!(self.kind, Kind::Bamboo { probability, .. } if probability == 0.0)
    }

    pub(super) fn is_cactus_patch(&self) -> bool {
        matches!(
            self.kind,
            Kind::Column {
                cactus: Some(_),
                attempts: 10,
                ..
            }
        )
    }

    pub(in crate::terrain::ore) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let name = text(&row["name"])?;
        let def = &row["definition"];
        let tag = |key: &str| {
            list(&root["tags"][key])?
                .iter()
                .map(|v| block_id(registry, text(v)?))
                .collect::<io::Result<Vec<_>>>()
        };
        let state = |name: &str| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid(format!("missing stalk state {name}")))
        };
        let placements = list(&row["placement"])?;
        let (count, rest) = match placements {
            [first, rest @ ..] if first["type"] == "minecraft:rarity_filter" => {
                (Count::read(first)?, rest)
            }
            [first, rest @ ..]
                if first["type"] == "minecraft:noise_based_count"
                    && name == "minecraft:bamboo"
                    && first["noise_offset"] == 0.3
                    && first["noise_factor"] == 80.0
                    && first["noise_to_count_ratio"] == 160 =>
            {
                (
                    Count::NoiseBased {
                        ratio: 160,
                        factor: 80.,
                        offset: 0.3,
                    },
                    rest,
                )
            }
            _ => (Count::Fixed(1), placements),
        };
        let [square, height, biome, tail @ ..] = rest else {
            return Err(invalid("missing stalk modifiers"));
        };
        if square["type"] != "minecraft:in_square"
            || height["type"] != "minecraft:heightmap"
            || biome["type"] != "minecraft:biome"
            || row["step"] != 9
        {
            return Err(invalid("invalid stalk modifiers"));
        }
        let map = match height["heightmap"].as_str() {
            Some("WORLD_SURFACE_WG") if name == "minecraft:bamboo" => PlantMap::WorldWg,
            Some("MOTION_BLOCKING") => PlantMap::Motion,
            _ => return Err(invalid("unsupported stalk heightmap")),
        };
        let stalk = if matches!(name, "minecraft:bamboo" | "minecraft:bamboo_light") {
            let probability = float(&def["probability"])?;
            if def["type"] != "minecraft:bamboo"
                || !tail.is_empty()
                || !(0.0..=1.0).contains(&probability)
            {
                return Err(invalid("unsupported bamboo settings"));
            }
            let bamboo = |leaves: &str, stage: &str| {
                registry
                    .block_state_id(
                        "minecraft:bamboo",
                        &[("age", "1"), ("leaves", leaves), ("stage", stage)],
                    )
                    .ok_or_else(|| invalid("missing bamboo state"))
            };
            Self {
                support: tag("minecraft:supports_bamboo")?,
                kind: Kind::Bamboo {
                    probability,
                    dirt: tag("minecraft:beneath_bamboo_podzol_replaceable")?,
                    podzol: state("minecraft:podzol")?,
                    trunk: bamboo("none", "0")?,
                    small: bamboo("small", "0")?,
                    large: bamboo("large", "0")?,
                    tip: bamboo("large", "1")?,
                },
            }
        } else {
            let [tries, offset, filter] = tail else {
                return Err(invalid("incomplete column modifiers"));
            };
            let attempts = int(&tries["count"])?;
            let flower = name.starts_with("minecraft:patch_cactus_");
            let spread = if flower { [7, 3, 7] } else { [4, 0, 4] };
            let minimum = if flower { 1 } else { 2 };
            let block = if flower {
                "minecraft:cactus"
            } else {
                "minecraft:sugar_cane"
            };
            let layers = list(&def["layers"])?;
            if tries["type"] != "minecraft:count"
                || !(1..=128).contains(&attempts)
                || offset["type"] != "minecraft:offset"
                || filter["type"] != "minecraft:block_predicate_filter"
                || def["type"] != "minecraft:block_column"
                || def["direction"] != "up"
                || def["prioritize_tip"] != false
                || !is_air(&def["allowed_placement"])
                || layers.len() != 1 + usize::from(flower)
                || layers[0]["provider"]["id"] != block
                || layers[0]["height"]["type"] != "minecraft:biased_to_bottom"
                || layers[0]["height"]["min_inclusive"] != minimum
                || layers[0]["height"]["max_inclusive"] != minimum + 2
            {
                return Err(invalid("invalid column settings"));
            }
            for (axis, n) in ["x", "y", "z"].into_iter().zip(spread) {
                if offset[axis]
                    != json!({"type":"minecraft:trapezoid","min":-n,"max":n,"plateau":0})
                {
                    return Err(invalid("unsupported column spread"));
                }
            }
            let mut support = tag(if flower {
                "minecraft:supports_cactus"
            } else {
                "minecraft:supports_sugar_cane"
            })?;
            support.push(block_id(registry, block)?);
            let cactus = if flower {
                let pred = &filter["predicate"];
                if pred["type"] != "minecraft:all_of"
                    || !is_air(&pred["predicates"][0])
                    || pred["predicates"][1]["type"] != "minecraft:would_survive"
                    || pred["predicates"][1]["state"] != block
                    || layers[1]["height"]["type"] != "minecraft:weighted_list"
                    || layers[1]["height"]["distribution"]
                        != json!([{"data":0,"weight":3},{"data":1,"weight":1}])
                    || layers[1]["provider"]["id"] != "minecraft:cactus_flower"
                {
                    return Err(invalid("invalid cactus settings"));
                }
                let states = |key: &str| {
                    list(&root[key])?
                        .iter()
                        .map(|v| {
                            let id = int(v)? as u32;
                            registry
                                .block_state(id)
                                .map(|_| id)
                                .ok_or_else(|| invalid("invalid liquid state"))
                        })
                        .collect::<io::Result<Vec<_>>>()
                };
                Some(Cactus {
                    flower: state("minecraft:cactus_flower")?,
                    lava: states("lava")?,
                    liquids: states("liquids")?,
                })
            } else {
                water_filter(filter, block)?;
                None
            };
            Self {
                support,
                kind: Kind::Column {
                    spread,
                    attempts,
                    minimum,
                    stem: state(block)?,
                    cactus,
                },
            }
        };
        Ok((
            count,
            Placement::Patch { map, rare: None },
            Feature::Stalk(Box::new(stalk)),
        ))
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> bool {
        match &self.kind {
            Kind::Column {
                spread,
                attempts,
                minimum,
                stem,
                cactus,
            } => {
                let mut placed = false;
                for _ in 0..*attempts {
                    let [dx, dy, dz] =
                        spread.map(|r| random.next_bounded(r + 1) - random.next_bounded(r + 1));
                    let (x, y, z) = (x + dx, y + dy, z + dz);
                    if !grid.state([x, y, z]).plant.air_tag
                        || !self.support.contains(&grid.state([x, y - 1, z]).block)
                    {
                        continue;
                    }
                    if let Some(c) = cactus {
                        if !c.survives(grid, [x, y, z]) {
                            continue;
                        }
                    } else if !SIDES
                        .iter()
                        .any(|[dx, dz]| grid.state([x + dx, y - 1, z + dz]).plant.water)
                    {
                        continue;
                    }
                    placed = true;
                    let cap = random.next_bounded(3) + 1;
                    let height = *minimum + random.next_bounded(cap);
                    let flower = cactus.as_ref().filter(|_| random.next_bounded(4) == 3);
                    let states =
                        std::iter::repeat_n(*stem, height as usize).chain(flower.map(|c| c.flower));
                    for (i, state) in states.enumerate() {
                        // BlockColumnFeature probes the cell above the next
                        // write and discards the top layers first.
                        let y = y + i as i32;
                        if !grid.state([x, y + 1, z]).plant.air_tag {
                            break;
                        }
                        grid.set([x, y, z], state);
                    }
                }
                placed
            }
            Kind::Bamboo {
                probability,
                dirt,
                podzol,
                trunk,
                small,
                large,
                tip,
            } => {
                if !grid.air([x, y, z]) {
                    return false;
                }
                // BambooFeature reports success on any empty origin, even
                // when the ground cannot support the stalk.
                if !self.support.contains(&grid.state([x, y - 1, z]).block) {
                    return true;
                }
                let height = random.next_bounded(12) + 5;
                if random.next_float() < *probability {
                    let r = random.next_bounded(4) + 1;
                    for u in x - r..=x + r {
                        for v in z - r..=z + r {
                            if (u - x) * (u - x) + (v - z) * (v - z) > r * r {
                                continue;
                            }
                            let Some([_, top, _]) = PlantMap::World.top(grid, u, v) else {
                                continue;
                            };
                            let soil = [u, top - 1, v];
                            if dirt.contains(&grid.state(soil).block) {
                                grid.set(soil, *podzol);
                            }
                        }
                    }
                }
                let mut top = y;
                while top < y + height && grid.air([x, top, z]) {
                    grid.set([x, top, z], *trunk);
                    top += 1;
                }
                if top - y >= 3 {
                    grid.set([x, top, z], *tip);
                    grid.set([x, top - 1, z], *large);
                    grid.set([x, top - 2, z], *small);
                }
                true
            }
        }
    }
}

impl Cactus {
    fn survives(&self, grid: &Grid, [x, y, z]: Pos) -> bool {
        !self.liquids.contains(&grid.state_id([x, y + 1, z]))
            && SIDES.iter().all(|[dx, dz]| {
                let side = [x + dx, y, z + dz];
                !grid.state(side).legacy_solid && !self.lava.contains(&grid.state_id(side))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::ore::tests::{decorator, volume};

    fn place(stalk: Stalk, wet: bool, obstacle: bool) -> DecorationStats {
        let mut sample = decorator();
        sample.states[0].plant.air_tag = true;
        sample.states[1].plant.water = wet;
        // A non-motion-blocking obstruction stops a column's upward
        // probe without moving the initial heightmap sample.
        sample.states[2].motion_blocking = false;
        let feature = &mut sample.features[0];
        feature.count = Count::Fixed(1);
        feature.placement = Placement::Patch {
            map: PlantMap::Motion,
            rare: None,
        };
        feature.kind = Feature::Stalk(Box::new(stalk));
        let mut base = volume();
        for column in base.cells.states.as_chunks_mut::<16>().0 {
            column[1..].fill(0);
            if obstacle {
                column[3] = 2;
            }
        }
        let mut grid = vec![base; 9];
        let mut chunks = grid
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        sample.decorate_grid(-1, -1, 3, &mut chunks).unwrap()
    }

    #[test]
    fn sugar_cane_needs_adjacent_water_and_keeps_clearance_above_its_tip() {
        let cane = || Stalk {
            support: vec![1],
            kind: Kind::Column {
                spread: [0; 3],
                attempts: 1,
                stem: 2,
                minimum: 2,
                cactus: None,
            },
        };
        assert_eq!(place(cane(), false, false).successful, 0);
        assert_eq!(place(cane(), true, true).blocks, 1);
        assert!((2..=4).contains(&place(cane(), true, false).blocks));
    }

    #[test]
    fn bamboo_skips_invalid_ground_without_consuming_height_or_soil_draws() {
        let bamboo = |support| Stalk {
            support,
            kind: Kind::Bamboo {
                probability: 0.,
                dirt: vec![1],
                podzol: 2,
                trunk: 2,
                small: 2,
                large: 2,
                tip: 2,
            },
        };
        let invalid = place(bamboo(vec![]), false, true);
        let valid = place(bamboo(vec![1]), false, true);
        assert_eq!((invalid.successful, invalid.blocks), (1, 0));
        assert_eq!((valid.successful, valid.blocks), (1, 2));
        assert_eq!(valid.random_draws, invalid.random_draws + 2);
    }
}
