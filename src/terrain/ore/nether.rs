//! Nether decorators use the original dimension's 128-layer noise range.
//! FeaturePlacer collects an entire modifier output before applying the
//! next modifier. Forest patches sample all floors before offset draws.
use super::compile::block_id;
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::read::{int, list, text};
use serde_json::{Value, json};

pub(super) mod features;
pub const VANILLA_NETHER_FEATURES: &str = "target/registry/nether_features.bin";
pub const VANILLA_NETHER_PATCHES: &str = "target/registry/nether_patches.bin";

pub(super) const NAMES: [&str; 12] = [
    "minecraft:basalt_blobs",
    "minecraft:blackstone_blobs",
    "minecraft:glowstone",
    "minecraft:glowstone_extra",
    "minecraft:patch_fire",
    "minecraft:patch_soul_fire",
    "minecraft:patch_crimson_roots",
    "minecraft:brown_mushroom_nether",
    "minecraft:red_mushroom_nether",
    "minecraft:nether_sprouts",
    "minecraft:warped_forest_vegetation",
    "minecraft:crimson_forest_vegetation",
];

pub(super) enum Deposit {
    Blob {
        target: u32,
        state: u32,
        low: i32,
        high: i32,
    },
    Glowstone {
        supports: [u32; 3],
        state: u32,
        attempts: i32,
    },
}

// Deliberately check both anchors. The upper bound for these features
// comes from the noise generator depth, not the dimension build height.
pub(super) fn height(range: &Value) -> io::Result<Height> {
    let h = &range["height"];
    let margin = int(&h["min_inclusive"]["above_bottom"])?;
    if range["type"] != "minecraft:height_range"
        || h["type"] != "minecraft:uniform"
        || !matches!(margin, 0 | 4)
        || h["max_inclusive"]["below_top"] != margin
    {
        return Err(invalid("unsupported Nether height range"));
    }
    Ok(Height {
        low: margin,
        high: 127 - margin,
        plateau: None,
    })
}

impl Deposit {
    pub(super) fn read(
        row: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [first, square, range, filters @ .., biome] = list(&row["placement"])? else {
            return Err(invalid("missing Nether deposit placement"));
        };
        if first["type"] != "minecraft:count"
            || square["type"] != "minecraft:in_square"
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("invalid Nether deposit placement"));
        }
        let count = if first["count"]
            == json!({"type":"minecraft:biased_to_bottom","min_inclusive":0,"max_inclusive":9})
        {
            Count::BiasedToBottom(10)
        } else {
            Count::read(first)?
        };
        let def = &row["definition"];
        let name = text(&row["name"])?;
        let state = |id: &str| {
            registry
                .default_block_state(id)
                .ok_or_else(|| invalid("missing Nether feature state"))
        };
        let deposit = match name {
            "minecraft:basalt_blobs" | "minecraft:blackstone_blobs" => {
                let radius = &def["radius"];
                let low = int(&radius["min_inclusive"])?;
                let high = int(&radius["max_inclusive"])?;
                let replacement = name.strip_suffix("_blobs").unwrap();
                if !filters.is_empty()
                    || def["type"] != "minecraft:netherrack_replace_blobs"
                    || def["target"] != "minecraft:netherrack"
                    || def["state"] != replacement
                    || radius["type"] != "minecraft:uniform"
                    || !(1..=7).contains(&low)
                    || !(low..=7).contains(&high)
                {
                    return Err(invalid("unsupported Nether replacement blob"));
                }
                Self::Blob {
                    target: block_id(registry, "minecraft:netherrack")?,
                    state: state(replacement)?,
                    low,
                    high,
                }
            }
            "minecraft:glowstone" | "minecraft:glowstone_extra" => {
                let [filter] = filters else {
                    return Err(invalid("missing glowstone predicate"));
                };
                let air = json!({"type":"minecraft:matching_block_tag", "tag":"minecraft:air"});
                let above = json!({"type":"minecraft:matching_blocks", "offset":[0,1,0], "blocks":["minecraft:netherrack","minecraft:basalt","minecraft:blackstone"]});
                if def["type"] != "minecraft:random_neighbor_spread"
                    || def["block"]["id"] != "minecraft:glowstone"
                    || def["accepted_neighbors"] != "minecraft:glowstone"
                    || def["attempts"] != 1500
                    || def["can_replace"] != air
                    || def["xz_offset"]
                        != json!({"min":-7,"max":7,"plateau":0,"type":"minecraft:trapezoid"})
                    || def["y_offset"]
                        != json!({"min_inclusive":-11,"max_inclusive":0,"type":"minecraft:uniform"})
                    || filter["type"] != "minecraft:block_predicate_filter"
                    || filter["predicate"]
                        != json!({"type":"minecraft:all_of","predicates":[air,above]})
                {
                    return Err(invalid("unsupported glowstone cluster"));
                }
                Self::Glowstone {
                    supports: [
                        block_id(registry, "minecraft:netherrack")?,
                        block_id(registry, "minecraft:basalt")?,
                        block_id(registry, "minecraft:blackstone")?,
                    ],
                    state: state("minecraft:glowstone")?,
                    attempts: int(&def["attempts"])?,
                }
            }
            _ => return Err(invalid("unsupported Nether deposit")),
        };
        Ok((
            count,
            Placement::Range(height(range)?),
            Feature::Deposit(deposit),
        ))
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: [i32; 3]) -> bool {
        match *self {
            Self::Blob {
                target,
                state,
                low,
                high,
            } => {
                let Some(cy) = (2..=y)
                    .rev()
                    .find(|&cy| grid.state([x, cy, z]).block == target)
                else {
                    return false;
                };
                let [rx, ry, rz] = [(); 3].map(|_| low + random.next_bounded(high - low + 1));
                // withinBoxByManhattanDistance stops at the largest radius.
                // Each replacement depends only on the block at that position.
                let radius = rx.max(ry).max(rz);
                for dx in -rx..=rx {
                    let depth = rz.min(radius - dx.abs());
                    for dz in -depth..=depth {
                        let height = ry.min(radius - dx.abs() - dz.abs());
                        for dy in -height..=height {
                            let p = [x + dx, cy + dy, z + dz];
                            if grid.state(p).block == target {
                                grid.set(p, state);
                            }
                        }
                    }
                }
                true
            }
            Self::Glowstone {
                supports,
                state,
                attempts,
            } => {
                if !grid.state([x, y, z]).plant.air_tag
                    || !supports.contains(&grid.state([x, y + 1, z]).block)
                {
                    return false;
                }
                grid.set([x, y, z], state);
                for _ in 0..attempts {
                    let x = x + random.next_bounded(8) - random.next_bounded(8);
                    let y = y - 11 + random.next_bounded(12);
                    let z = z + random.next_bounded(8) - random.next_bounded(8);
                    if grid.state([x, y, z]).plant.air_tag
                        && [
                            [x, y - 1, z],
                            [x, y + 1, z],
                            [x, y, z - 1],
                            [x, y, z + 1],
                            [x - 1, y, z],
                            [x + 1, y, z],
                        ]
                        .into_iter()
                        .filter(|&p| grid.state_id(p) == state)
                        .take(2)
                        .count()
                            == 1
                    {
                        grid.set([x, y, z], state);
                    }
                }
                true
            }
        }
    }
}

/// CountOnEveryLayerPlacement advances as long as one floor was found,
/// even when every biome check or substrate check rejected that floor.
pub(super) struct Layers {
    attempts: i32,
    bedrock: u32,
    fluids: [u32; 2],
    nylium: Vec<u32>,
}

impl Layers {
    pub(super) fn read(
        count: &Value,
        filter: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let attempts = int(&count["count"])?;
        if count["type"] != "minecraft:count_on_every_layer"
            || !(1..=16).contains(&attempts)
            || filter["type"] != "minecraft:block_predicate_filter"
            || filter["predicate"]
                != json!({"type":"minecraft:matching_block_tag","offset":[0,-1,0],"tag":"minecraft:nylium"})
        {
            return Err(invalid("unsupported Nether forest layer placement"));
        }
        let nylium = list(&root["tags"]["minecraft:nylium"])?
            .iter()
            .map(|v| block_id(registry, text(v)?))
            .collect::<io::Result<Vec<_>>>()?;
        if nylium.is_empty() {
            return Err(invalid("missing nylium support"));
        }
        Self::new(registry, attempts, nylium)
    }

    fn new(registry: &RegistrySnapshot, attempts: i32, nylium: Vec<u32>) -> io::Result<Self> {
        Ok(Self {
            attempts,
            nylium,
            bedrock: block_id(registry, "minecraft:bedrock")?,
            fluids: [
                block_id(registry, "minecraft:water")?,
                block_id(registry, "minecraft:lava")?,
            ],
        })
    }

    fn floor(&self, grid: &Grid, x: i32, z: i32, mut layer: i32) -> Option<i32> {
        let empty = |s: &State| s.air || self.fluids.contains(&s.block);
        let top = grid.motion_blocking(x, z);
        let mut open = empty(grid.state([x, top, z]));
        for y in (1..=top).rev() {
            let below = grid.state([x, y - 1, z]);
            let lower_open = empty(below);
            if open && !lower_open && below.block != self.bedrock {
                if layer == 0 {
                    return Some(y);
                }
                layer -= 1;
            }
            open = lower_open;
        }
        None
    }

    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        cx: i32,
        cz: i32,
        biomes: &[bool],
        kind: &Feature,
    ) -> bool {
        let mut candidates = Vec::new();
        for layer in 0.. {
            let mut found = false;
            for _ in 0..self.attempts {
                let x = (cx << 4) + random.next_bounded(16);
                let z = (cz << 4) + random.next_bounded(16);
                if let Some(y) = self.floor(grid, x, z, layer) {
                    found = true;
                    candidates.push([x, y, z]);
                }
            }
            if !found {
                break;
            }
        }
        let mut success = false;
        for [x, y, z] in candidates {
            if !biomes[grid.biome([x, y, z])] {
                continue;
            }
            success |= match kind {
                Feature::Patch(patch) => {
                    self.nylium.contains(&grid.state([x, y - 1, z]).block)
                        && patch.place(grid, random, [x, y, z])
                }
                Feature::Nether(feature) => feature.place(grid, random, [x, y, z]),
                _ => unreachable!("unsupported layered feature"),
            };
        }
        success
    }
}
