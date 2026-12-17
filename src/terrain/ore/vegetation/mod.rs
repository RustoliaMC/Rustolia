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
    no_leaves: bool,
}

pub(super) enum PlantMap {
    World,
    WorldWg,
    Motion,
    WithoutLeaves,
}

impl PlantMap {
    pub(super) fn top(&self, grid: &Grid, x: i32, z: i32) -> Option<[i32; 3]> {
        let (chunk, column) = grid.column(x, z);
        let d = grid.decorator;
        // Only explicit WORLD_SURFACE_WG modifiers read the frozen map.
        // Legacy callers supply no maps and keep their live scan.
        if matches!(self, Self::WorldWg)
            && let Some(map) = grid.generation_floors.get(chunk)
        {
            let y = i32::from(map.surface[column]);
            return (y > d.min_y).then_some([x, y, z]);
        }
        let start = column * d.height;
        let states = &grid.chunks[chunk].cells.states[start..start + d.height];
        let y = states.iter().rposition(|&id| {
            let state = &d.states[id as usize];
            match self {
                Self::World | Self::WorldWg => !state.air,
                Self::Motion => state.motion_blocking,
                Self::WithoutLeaves => state.plant.no_leaves,
            }
        })?;
        Some([x, d.min_y + y as i32 + 1, z])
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
                // SimpleBlockFeature writes mushroom patches with flags 2.
                // WorldGenRegion records postProcessSelf in placement order.
                // Fresh CrabGen windows carry the terrain generation maps.
                if matches!(plant.support, Support::Mushroom)
                    && !grid.generation_floors.is_empty()
                    && grid.index(pos).is_some()
                {
                    grid.post_processing.push(pos);
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::ore::tests::{decorator, volume};

    #[test]
    fn generation_surface_ignores_subsequent_writes_and_excludes_empty_columns() {
        let mut sample = decorator();
        sample.states[2].water = true;
        sample.states[2].motion = false;
        let position = [12, 14, 13];
        let column = 13 * 16 + 12;
        let mut terrain = volume();
        for row in terrain.cells.states.chunks_exact_mut(16) {
            row[6..].fill(0);
        }
        let mut maps = vec![Arc::new(GenerationHeights::flat(6)); 9];
        let center = Arc::make_mut(&mut maps[4]);
        // Generation water above the ocean floor. Absolute Y is first free.
        center.surface[column] = 9;
        center.surface[column + 1] = 0;
        center.ocean[column + 1] = 0;

        for bound in [false, true] {
            let mut volumes = vec![terrain.clone(); 9];
            volumes[4].cells.states[column * 16 + 6..column * 16 + 9].fill(2);
            volumes[4].cells.states[(column + 1) * 16..(column + 2) * 16].fill(0);
            let mut chunks = volumes
                .iter_mut()
                .map(CarvedVolume::as_decoration_chunk)
                .collect::<Vec<_>>();
            let floors = if bound { maps.as_slice() } else { &[] };
            let mut grid = Grid::new(
                &sample,
                ChunkPos::new(-1, -1),
                3,
                &mut chunks,
                None,
                None,
                floors,
            );
            grid.center = 4;
            // A prior feature has already written into these two columns.
            grid.set(position, 1);
            grid.set([13, 14, 13], 1);
            let top = |map: PlantMap, x| map.top(&grid, x, 13).map(|p| p[1]);
            assert_eq!(top(PlantMap::World, 12), Some(15));
            assert_eq!(top(PlantMap::WorldWg, 12), Some(if bound { 9 } else { 15 }));
            assert_eq!(top(PlantMap::WorldWg, 13), (!bound).then_some(15));
            assert_eq!(grid.ocean_floor_wg(12, 13), if bound { 6 } else { 15 });
            assert_eq!(grid.ocean_floor(12, 13), 15);
        }
    }

    #[test]
    fn fresh_patch_mushrooms_enqueue_only_successful_writes() {
        let pos = [-4, 7, -2];
        let slot = ((pos[2] & 15) * 256 + (pos[0] & 15) * 16 + pos[1]) as usize;
        let run = |fresh: bool, support, survives| {
            let mut sample = decorator();
            sample.states[0].plant.air_tag = true;
            sample.states[1].plant.mushrooms = survives;
            let feature = &mut sample.features[0];
            feature.count = Count::Fixed(1);
            feature.placement = Placement::Fixed(pos);
            feature.kind = Feature::Patch(Box::new(Patch {
                village: None,
                near_water: false,
                eyeblossom: false,
                tries: 2,
                spread: [0; 3],
                filter: Filter::Air,
                provider: Provider::Fixed(Plant {
                    state: 2,
                    upper: None,
                    support,
                }),
            }));
            let mut terrain = volume();
            terrain.cells.states[slot] = 0;
            let cached = Arc::new(terrain);
            let floor = fresh.then(|| Arc::new(GenerationHeights::flat(16)));
            let (result, _) = sample
                .replay_window(
                    -1,
                    -1,
                    |_, _| Ok((cached.clone(), floor.clone())),
                    None,
                    &mut Vec::new(),
                )
                .unwrap();
            assert_eq!(cached.cells.states[slot], 0);
            (result.volume.cells.states[slot], result.post_processing)
        };
        assert_eq!(run(true, Support::Mushroom, true), (2, vec![pos]));
        assert_eq!(run(true, Support::Mushroom, false), (0, vec![]));
        assert_eq!(run(true, Support::Any, true), (2, vec![]));
        assert_eq!(run(false, Support::Mushroom, true), (2, vec![]));
    }
}
