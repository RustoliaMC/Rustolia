//! Overworld grass, flowers and simple patch features. Java's biome filter
//! applies to the patch origin before random offsets into other chunks.
mod compile;
pub(super) mod lush;
mod nest;
mod provider;
pub(crate) use provider::Flowers;
mod roots;
pub(super) mod stalks;
mod tree;
mod village;
pub const VANILLA_STALKS: &str = "target/registry/stalks.bin";
pub use nest::GeneratedNest;
pub const VANILLA_WOODLANDS: &str = "target/registry/woodlands.bin";
use super::*;
use crate::noise::{Noise, SimplexNoise};
use crate::random::LegacyRandomSource;
use provider::{Plant, Provider, Support};
use std::sync::LazyLock;
pub(in crate::terrain) use tree::CampFeature;
pub(super) use tree::{Tree, Woodland};

pub const VANILLA_VEGETATION: &str = "target/registry/vegetation.bin";

static BIOME_NOISE: LazyLock<SimplexNoise> = LazyLock::new(|| {
    SimplexNoise::with_discarded_offset(
        &mut WorldgenRandom::new(LegacyRandomSource::new(2345)),
        true,
    )
});

#[derive(Default)]
pub(super) struct PlantState {
    vegetation: bool,
    nether_support: u8,
    dry: bool,
    mushrooms: bool,
    lily: bool,
    pub(super) sturdy: bool,
    faces: u8,
    center_down: bool,
    pub(super) air_tag: bool,
    pub(super) replaceable: bool,
    fluid: bool,
    pub(super) source: super::liquids::Source,
    pub(super) water: bool,
    pub(super) no_leaves: bool,
}

#[derive(Clone, Copy)]
pub(super) enum PlantMap {
    World,
    Motion,
    WithoutLeaves,
}

impl PlantMap {
    pub(super) fn top(self, grid: &Grid, x: i32, z: i32) -> Option<[i32; 3]> {
        let (chunk, column) = grid.column(x, z);
        let d = grid.decorator;
        let cached = &grid.plant_tops[chunk][column];
        let mut heights = cached.get();
        let kind = self as usize;
        if heights[kind] < 0 {
            let start = column * d.height;
            heights[kind] = grid.chunks[chunk]
                .rposition(start..start + d.height, |id| {
                    let state = &d.states[id as usize];
                    match self {
                        Self::World => !state.air,
                        Self::Motion => state.motion_blocking,
                        Self::WithoutLeaves => state.plant.no_leaves,
                    }
                })
                .map_or(0, |y| y as i16 + 1);
            cached.set(heights);
        }
        let height = heights[kind];
        (height != 0).then_some([x, d.min_y + i32::from(height), z])
    }
}

/// The count modifier on the two forest flower placements comes *after* the
/// heightmap. Each successful draw chooses its own patch, at the same origin.
pub(super) struct ForestFlowers {
    minimum: i32,
    choices: Vec<Patch>,
}

impl ForestFlowers {
    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        pos: [i32; 3],
        biomes: &[bool],
    ) -> bool {
        let count = (self.minimum + random.next_bounded(5)).max(0);
        if count == 0 || !biomes[grid.biome(pos)] {
            return false;
        }
        let mut placed = false;
        for _ in 0..count {
            let patch = &self.choices[random.next_bounded(self.choices.len() as i32) as usize];
            placed |= patch.place(grid, random, pos);
        }
        placed
    }
}

enum Filter {
    Origin,
    Air,
    Above(u32),
    Except(u32),
    Melon(u32),
}

pub(super) struct Patch {
    village: Option<&'static str>,
    near_water: bool,
    eyeblossom: bool,
    tries: i32,
    spread: [i32; 3],
    filter: Filter,
    provider: Provider,
}

impl Patch {
    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: [i32; 3]) -> bool {
        if self.near_water
            && (!grid.state([x, y, z]).plant.air_tag
                || !grid.state([x, y - 1, z]).plant.vegetation
                || ![[1, 0], [-1, 0], [0, 1], [0, -1]]
                    .iter()
                    .any(|&[dx, dz]| grid.state([x + dx, y - 1, z + dz]).plant.water))
        {
            return false;
        }
        let mut placed = false;
        for _ in 0..self.tries {
            // A direct simple block has no offset modifier or offset RNG draws.
            let [dx, dy, dz] = if matches!(self.filter, Filter::Origin) {
                [0; 3]
            } else {
                self.spread
                    .map(|r| random.next_bounded(r + 1) - random.next_bounded(r + 1))
            };
            let pos = [x + dx, y + dy, z + dz];
            let block = grid.state(pos);
            let below = grid.state([pos[0], pos[1] - 1, pos[2]]);
            let valid = match self.filter {
                Filter::Origin => true,
                Filter::Air => block.plant.air_tag,
                Filter::Above(id) => block.plant.air_tag && below.block == id,
                Filter::Except(id) => block.plant.air_tag && below.block != id,
                Filter::Melon(id) => {
                    block.plant.replaceable && !block.plant.fluid && below.block == id
                }
            };
            if !valid {
                continue;
            }
            let plant = self.provider.sample(pos, random);
            if !plant.survives(below) {
                continue;
            }
            if let Some(upper) = plant.upper {
                let above = [pos[0], pos[1] + 1, pos[2]];
                let state = grid.state(above);
                if !state.air && (state.plant.fluid || !state.plant.replaceable) {
                    continue;
                }
                grid.set(pos, plant.state);
                grid.set(above, upper);
            } else {
                grid.set(pos, plant.state);
            }
            if self.eyeblossom {
                grid.block_ticks.push(GeneratedBlockTick {
                    pos,
                    id: "minecraft:closed_eyeblossom".to_owned(),
                    delay: 1,
                    priority: 0,
                });
            }
            placed = true;
        }
        placed
    }
}

impl Plant {
    fn survives(&self, below: &State) -> bool {
        match self.support {
            Support::Vegetation => below.plant.vegetation,
            Support::Dry => below.plant.dry,
            Support::Lily => below.plant.lily,
            Support::Mushroom => below.plant.mushrooms,
            Support::Sturdy => below.plant.sturdy,
            Support::Nether(mask) => below.plant.nether_support & mask != 0,
            Support::Any => true,
        }
    }
}

pub(super) fn noise_count(x: i32, z: i32, low: i32, high: i32) -> i32 {
    let noise = BIOME_NOISE.get_2d(f64::from(x) / 200., f64::from(z) / 200.);
    if f64::from(noise) < -0.8 { low } else { high }
}

pub(super) fn noise_based_count(x: i32, z: i32, ratio: i32, factor: f64, offset: f64) -> i32 {
    let noise = BIOME_NOISE.get_2d(f64::from(x) / factor, f64::from(z) / factor);
    ((f64::from(noise) + offset) * f64::from(ratio)).ceil() as i32
}
