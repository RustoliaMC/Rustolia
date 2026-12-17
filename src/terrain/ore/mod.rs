//! Biome features and structure placement on an already carved chunk grid.
//! Java seeds each placed feature by its index among *all* features in
//! that step. Preserve those indices when filtering to supported kinds.

mod aquatic;
pub use aquatic::VANILLA_AQUATIC;
mod caverns;
pub use caverns::{VANILLA_CAVERNS, VANILLA_MONSTER_ROOMS};
mod common;
mod compile;
pub use common::{
    DecoratedVolume, DecorationReport, GeneratedBlockTick, SpringTick, TerrainDecorator,
    VANILLA_DECORATIONS,
};
use common::{Disk, Predicate, Spring};
mod end;
pub use end::{GeneratedCrystal, GeneratedGateway, VANILLA_END_FEATURES};
pub(crate) use end::{SPIKE_CENTERS, island_cells, spike_blocks};
mod command;
mod feature;
pub(crate) use feature::OreShape;
mod flat;
mod frost;
pub(in crate::terrain) mod liquids;
pub use frost::VANILLA_FROST;
mod nether;
pub(super) mod sculk;
pub use nether::{VANILLA_NETHER_FEATURES, VANILLA_NETHER_PATCHES};
mod surface;
mod template_feature;
mod vegetation;
pub(in crate::terrain) use vegetation::CampFeature;
pub(crate) use vegetation::Flowers;
pub use vegetation::{GeneratedNest, VANILLA_STALKS, VANILLA_VEGETATION, VANILLA_WOODLANDS};
use vegetation::{Patch, PlantMap, PlantState};
#[cfg(test)]
mod tests;

use super::{BiomePreset, RandomSource, SurfaceChunk, XoroshiroRandomSource, read::invalid};
use crate::climate::BiomeZoom;
use crate::random::WorldgenRandom;
use crate::region::ChunkPos;
use crate::terrain::structure::TemplateBlockEntity;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;

pub const VANILLA_ORES: &str = "target/registry/ores.bin";
const BIOMES: &str = "minecraft:worldgen/biome";
type Random = WorldgenRandom<XoroshiroRandomSource>;

mod structures;
use structures::StructurePass;

// Feature templates need the state registry even when the world disables
// structure starts. Isolated ore-only replays do not require either input.
struct DecorationContext<'a, 'r> {
    registry: &'r crate::registry::RegistrySnapshot,
    terrain: &'r crate::terrain::TerrainSampler,
    structures: Option<&'a mut StructurePass<'r>>,
}

/// An immutable cache entry before decoration, or an owned decorated result.
#[derive(Clone)]
pub struct CarvedVolume {
    pub cells: SurfaceChunk,
    pub biomes: Vec<[u32; 64]>,
}

impl CarvedVolume {
    fn copy_into(&self, output: &mut Self) {
        output.cells.states.clone_from(&self.cells.states);
        output.cells.updates.clone_from(&self.cells.updates);
        output.biomes.clone_from(&self.biomes);
    }

    pub fn as_decoration_chunk(&mut self) -> DecorationChunk<'_> {
        DecorationChunk {
            cells: &mut self.cells,
            biomes: &self.biomes,
        }
    }
}

/// Each section contains 4×4×4 biome IDs in Y, Z, X order from the bottom.
pub struct DecorationChunk<'a> {
    pub cells: &'a mut SurfaceChunk,
    pub biomes: &'a [[u32; 64]],
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecorationStats {
    /// Each invocation of a biome-eligible placed feature, before modifiers.
    pub active: usize,
    /// FeaturePlacer's return value, accumulated across those invocations.
    pub successful: usize,
    /// Number of setBlockState calls, including writes into other chunks.
    pub blocks: usize,
    pub neighbor_blocks: usize,
    /// WorldgenRandom's draw counter, including the population seed draws.
    pub random_draws: u64,
}

// The feature profiles are cumulative, in snapshot version order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Profile {
    Ores,
    Mixed,
    Vegetation,
    Woodlands,
    Frost,
    Caverns,
    Aquatic,
    Stalks,
    NetherPatches,
    NetherFeatures,
    EndFeatures,
    MonsterRooms,
    Superflat,
}

struct State {
    plant: PlantState,
    block: u32,
    motion: bool,
    air: bool,
    legacy_solid: bool,
    solid_render: bool,
    water: bool,
    motion_blocking: bool,
}

pub struct OreDecorator {
    seed: i64,
    zoom: BiomeZoom,
    crabgen_zoom: crabgen_engine::BiomeZoom,
    min_y: i32,
    noise_height: usize,
    height: usize,
    states: Vec<State>,
    biome_count: usize,
    features: Vec<Placed>,
}

struct Placed {
    step: i32,
    index: i32,
    biomes: Vec<bool>,
    count: Count,
    placement: Placement,
    kind: Feature,
}

enum Feature {
    Flat(flat::Layer),
    SculkVein(Arc<sculk::Sculk>),
    SculkPatch(Arc<sculk::Sculk>),
    End(Box<end::End>),
    Nether(Box<nether::features::Nether>),
    Deposit(nether::Deposit),
    Ore(Ore),
    Disk(Disk),
    Spring(Spring),
    Surface(Box<surface::Surface>),
    Fossil(Box<template_feature::Fossil>),
    Patch(Box<Patch>),
    Flowers(vegetation::ForestFlowers),
    Lush(Box<vegetation::lush::Planting>),
    Threshold(Box<caverns::Threshold>),
    SulfurPool(Box<caverns::sulfur::Pool>),
    Speleothem(Box<caverns::Speleothem>),
    Tree(Arc<vegetation::Tree>),
    Vines(Arc<vegetation::Tree>, u32),
    Woodland(Box<vegetation::Woodland>),
    Frost(frost::Frost),
    Lake(caverns::Lake),
    MonsterRoom(caverns::MonsterRoom),
    Geode(Box<caverns::Geode>),
    Aquatic(Box<aquatic::Aquatic>),
    Stalk(Box<vegetation::stalks::Stalk>),
}

struct Ore {
    size: i32,
    scattered: bool,
    discard: f32,
    targets: Vec<(Rule, u32)>,
}

enum Count {
    EndIslands,
    Fixed(i32),
    Uniform(i32, i32),
    BiasedToBottom(i32),
    Rare(i32),
    Noise(i32, i32),
    NoiseBased {
        ratio: i32,
        factor: f64,
        offset: f64,
    },
    Extra(i32, i32),
}

impl Count {
    fn sample(&self, random: &mut Random, x: i32, z: i32) -> i32 {
        match *self {
            Self::EndIslands => {
                if random.next_float() < 1.0 / 14.0 {
                    1 + i32::from(random.next_bounded(4) == 3)
                } else {
                    0
                }
            }
            Self::Fixed(n) => n,
            Self::Extra(base, weight) => {
                base + i32::from(random.next_bounded(weight) == weight - 1)
            }
            Self::NoiseBased {
                ratio,
                factor,
                offset,
            } => vegetation::noise_based_count(x, z, ratio, factor, offset),
            Self::Noise(low, high) => vegetation::noise_count(x, z, low, high),
            Self::BiasedToBottom(bound) => {
                let n = random.next_bounded(bound);
                random.next_bounded(n + 1)
            }
            Self::Uniform(low, high) => low + random.next_bounded(high - low + 1),
            Self::Rare(n) => i32::from(random.next_float() < 1. / n as f32),
        }
    }
}

enum Placement {
    Fixed([i32; 3]),
    EndSurface {
        gateway: bool,
    },
    UndergroundLake,
    ChunkOrigin,
    InSquare,
    Tree(i32),
    Range(Height),
    OriginRange(Height),
    EveryLayer(nether::Layers),
    Patch {
        map: PlantMap,
        rare: Option<i32>,
    },
    VeryBiased {
        low: i32,
        high: i32,
        inner: i32,
    },
    Heightmap {
        motion: bool,
        dy: i32,
        filter: Predicate,
    },
}

impl Placement {
    fn sample(&self, x: i32, z: i32, grid: &mut Grid, random: &mut Random) -> Option<[i32; 3]> {
        let y = match *self {
            Self::Fixed(p) => return (p[0] >> 4 == x >> 4 && p[2] >> 4 == z >> 4).then_some(p),
            Self::EndSurface { gateway } => {
                let surface = grid.motion_blocking(x, z);
                if surface <= grid.decorator.min_y {
                    return None;
                }
                if gateway {
                    surface + 3 + random.next_bounded(7)
                } else {
                    surface
                }
            }
            Self::UndergroundLake => {
                let start = random.next_bounded(grid.generation_min + grid.decorator.height as i32);
                let found = (start - 32..=start).rev().find(|&y| {
                    y - 5 >= grid.decorator.min_y && !grid.state([x, y, z]).plant.air_tag
                })?;
                if found > grid.ocean_floor_wg(x, z) - 5 {
                    return None;
                }
                found
            }
            Self::ChunkOrigin | Self::InSquare => grid.decorator.min_y,
            Self::Range(ref height) | Self::OriginRange(ref height) => height.sample(random),
            Self::EveryLayer(_) => unreachable!("layered features own their placement loop"),
            Self::Tree(depth) => {
                let floor = grid.ocean_floor(x, z);
                let [_, surface, _] = PlantMap::World.top(grid, x, z)?;
                if floor <= grid.decorator.min_y || surface - floor > depth {
                    return None;
                }
                floor
            }
            Self::Patch { ref map, .. } => return map.top(grid, x, z),
            Self::VeryBiased { low, high, inner } => {
                if high - low < inner {
                    return Some([x, low, z]);
                }
                // Mth.nextInt draws nothing when the interval is a singleton.
                let mut draw = |a: i32, b: i32| {
                    if a >= b {
                        a
                    } else {
                        a + random.next_bounded(b - a + 1)
                    }
                };
                let upper = draw(low + inner, high);
                let biased = draw(low, upper - 1);
                draw(low, biased - 1 + inner)
            }
            Self::Heightmap {
                motion,
                dy,
                ref filter,
            } => {
                let top = if motion {
                    grid.motion_blocking(x, z)
                } else {
                    grid.ocean_floor_wg(x, z)
                };
                if top <= grid.decorator.min_y || !filter.matches(grid, [x, top + dy, z]) {
                    return None;
                }
                top + dy
            }
        };
        Some([x, y, z])
    }
}

struct Height {
    low: i32,
    high: i32,
    plateau: Option<i32>,
}

impl Height {
    fn sample(&self, random: &mut Random) -> i32 {
        let range = self.high - self.low;
        if range < 0 {
            return self.low;
        }
        if let Some(plateau) = self.plateau.filter(|&p| p < range) {
            let start = (range - plateau) / 2;
            self.low + random.next_bounded(range - start + 1) + random.next_bounded(start + 1)
        } else {
            self.low + random.next_bounded(range + 1)
        }
    }
}

enum Rule {
    Blocks(Vec<u32>),
    Height(i32, i32),
    Not(Box<Rule>),
    All(Vec<Rule>),
    Any(Vec<Rule>),
}

impl Rule {
    fn matches(&self, block: u32, y: i32) -> bool {
        match self {
            Self::Blocks(ids) => ids.contains(&block),
            Self::Height(low, high) => (*low..=*high).contains(&y),
            Self::Not(rule) => !rule.matches(block, y),
            Self::All(rules) => rules.iter().all(|r| r.matches(block, y)),
            Self::Any(rules) => rules.iter().any(|r| r.matches(block, y)),
        }
    }
}

type FeatureTarget = (DecoratedVolume, Vec<GeneratedNest>);
type CarvedLoader<'a, I> = dyn FnMut(i32, i32) -> io::Result<I> + 'a;

/// Absolute first-free heights, X fastest. Fresh 26.3 proto chunks retain
/// both world-generation maps while decoration updates the four live maps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GenerationHeights {
    pub(crate) ocean: [i16; 256],
    pub(crate) surface: [i16; 256],
}

#[cfg(test)]
impl GenerationHeights {
    pub(crate) fn flat(height: i16) -> Self {
        Self {
            ocean: [height; 256],
            surface: [height; 256],
        }
    }
}

type GenerationFloor = Arc<GenerationHeights>;
type TerrainInput = (Arc<CarvedVolume>, Option<GenerationFloor>);

impl TerrainDecorator {
    /// Fresh CrabGen inputs retain the OCEAN_FLOOR_WG and WORLD_SURFACE_WG
    /// heights from the end of terrain generation, X fastest. Cache the pair
    /// together so eviction or an overlapping request cannot split the input.
    pub(crate) fn decorate_crabgen_rect(
        &self,
        nw: ChunkPos,
        size: [usize; 2],
        load: impl FnMut(i32, i32) -> io::Result<(Arc<CarvedVolume>, GenerationFloor)>,
        registry: &crate::registry::RegistrySnapshot,
        terrain: &crate::terrain::TerrainSampler,
    ) -> io::Result<Vec<FeatureTarget>> {
        OreDecorator::replay_rect(nw, size, load, |target, load, scratch| {
            self.0.replay_window(
                target.x,
                target.z,
                |x, z| load(x, z).map(|(volume, floor)| (volume, Some(floor))),
                Some(DecorationContext {
                    registry,
                    terrain,
                    structures: None,
                }),
                scratch,
            )
        })
    }

    pub(crate) fn decorate_feature_rect(
        &self,
        nw: ChunkPos,
        size: [usize; 2],
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        context: Option<(
            &crate::registry::RegistrySnapshot,
            &crate::terrain::TerrainSampler,
        )>,
    ) -> io::Result<Vec<FeatureTarget>> {
        OreDecorator::replay_rect(nw, size, load, |target, load, scratch| {
            self.0.replay_target(
                target.x,
                target.z,
                load,
                context.map(|(registry, terrain)| DecorationContext {
                    registry,
                    terrain,
                    structures: None,
                }),
                scratch,
            )
        })
    }
}

impl OreDecorator {
    /// Replay the nine overlapping sources that can write this target. The
    /// caller can share immutable, pre-decoration volumes across workers.
    /// Each source needs its own one-chunk halo for probes and writes, so the
    /// load callback visits a 5×5 square or just the center in the End.
    pub fn decorate_target(
        &self,
        cx: i32,
        cz: i32,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
    ) -> io::Result<CarvedVolume> {
        Ok(self.run_target(cx, cz, load)?.volume)
    }

    fn run_target(
        &self,
        cx: i32,
        cz: i32,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
    ) -> io::Result<DecoratedVolume> {
        Ok(self.run_woodland_target(cx, cz, load, None)?.0)
    }

    fn run_woodland_target(
        &self,
        cx: i32,
        cz: i32,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        context: Option<DecorationContext<'_, '_>>,
    ) -> io::Result<FeatureTarget> {
        self.replay_target(cx, cz, load, context, &mut Vec::new())
    }

    // Earlier sources can change the blocks probed by later sources. Each
    // target therefore starts with its own pristine 5x5 window and replays
    // its own nine sources. Share the immutable input tile and recycle the
    // other 24 mutable chunk buffers as each target is extracted.
    fn replay_rect<T, I: Clone>(
        nw: ChunkPos,
        [width, depth]: [usize; 2],
        mut load: impl FnMut(i32, i32) -> io::Result<I>,
        mut replay: impl FnMut(
            ChunkPos,
            &mut CarvedLoader<'_, I>,
            &mut Vec<CarvedVolume>,
        ) -> io::Result<T>,
    ) -> io::Result<Vec<T>> {
        let mut inputs = HashMap::new();
        let mut load = |x, z| {
            let slot = match inputs.entry(ChunkPos::new(x, z)) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => entry.insert(load(x, z)?),
            };
            Ok(slot.clone())
        };
        let mut scratch = Vec::with_capacity(25);
        let mut results = Vec::with_capacity(width * depth);
        for z in nw.z..nw.z + depth as i32 {
            for x in nw.x..nw.x + width as i32 {
                results.push(replay(ChunkPos::new(x, z), &mut load, &mut scratch)?);
            }
        }
        Ok(results)
    }

    fn replay_target(
        &self,
        cx: i32,
        cz: i32,
        mut load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        context: Option<DecorationContext<'_, '_>>,
        volumes: &mut Vec<CarvedVolume>,
    ) -> io::Result<FeatureTarget> {
        self.replay_window(
            cx,
            cz,
            |x, z| load(x, z).map(|volume| (volume, None)),
            context,
            volumes,
        )
    }

    fn replay_window(
        &self,
        cx: i32,
        cz: i32,
        mut load: impl FnMut(i32, i32) -> io::Result<TerrainInput>,
        mut context: Option<DecorationContext<'_, '_>>,
        volumes: &mut Vec<CarvedVolume>,
    ) -> io::Result<FeatureTarget> {
        if cx.unsigned_abs() > crate::terrain::MAX_DECORATED_CHUNK
            || cz.unsigned_abs() > crate::terrain::MAX_DECORATED_CHUNK
        {
            return Err(invalid("ore decoration target outside world bounds"));
        }
        if self.features.is_empty() && context.as_ref().is_none_or(|c| c.structures.is_none()) {
            let volume = Arc::unwrap_or_clone(load(cx, cz)?.0);
            self.validate(&volume.cells, &volume.biomes)?;
            return Ok((
                DecoratedVolume::target(volume, DecorationReport::default(), cx, cz),
                vec![],
            ));
        }
        volumes.reserve(25 - volumes.len());
        let mut floors = Vec::new();
        for (row, z) in (cz - 2..=cz + 2).enumerate() {
            for (column, x) in (cx - 2..=cx + 2).enumerate() {
                let (input, floor) = load(x, z)?;
                floors.extend(floor);
                if let Some(volume) = volumes.get_mut(row * 5 + column) {
                    input.copy_into(volume);
                } else {
                    volumes.push(Arc::unwrap_or_clone(input));
                }
            }
        }
        if let Some(pass) = context.as_mut().and_then(|c| c.structures.as_deref_mut()) {
            pass.prepare_templates(volumes, &floors, &mut load)?;
        }
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let mut report =
            self.run_grid_with_floors(cx - 2, cz - 2, 5, &mut chunks, context, &floors)?;
        let mut nests = std::mem::take(&mut report.nests);
        nests.retain(|nest| nest.pos[0] >> 4 == cx && nest.pos[2] >> 4 == cz);
        Ok((
            DecoratedVolume::target(volumes.swap_remove(12), report, cx, cz),
            nests,
        ))
    }

    fn expand(&self, cells: &mut SurfaceChunk) {
        cells.states.resize(256 * self.height, 0); // state zero is validated air
        cells.updates.resize(cells.states.len(), false);
        for column in (0..256).rev() {
            let from = column * self.noise_height;
            let to = column * self.height;
            let tail = to + self.noise_height..to + self.height;
            cells.states.copy_within(from..from + self.noise_height, to);
            cells
                .updates
                .copy_within(from..from + self.noise_height, to);
            cells.states[tail.clone()].fill(0);
            cells.updates[tail].fill(false);
        }
    }

    fn validate(&self, cells: &SurfaceChunk, biomes: &[[u32; 64]]) -> io::Result<()> {
        if !(self.height / 16..=24).contains(&biomes.len())
            || (cells.states.len() != 256 * self.height
                && cells.states.len() != 256 * self.noise_height)
            || cells.updates.len() != cells.states.len()
            || biomes
                .iter()
                .flatten()
                .any(|&b| b as usize >= self.biome_count)
            || cells
                .states
                .iter()
                .any(|&s| s as usize >= self.states.len())
        {
            return Err(invalid("invalid ore chunk grid contents"));
        }
        Ok(())
    }

    /// Place a single source chunk. Its nine target chunks are in Z-major,
    /// X-minor order from northwest through southeast, with the source at 4.
    pub fn decorate(
        &self,
        cx: i32,
        cz: i32,
        chunks: &mut [DecorationChunk<'_>; 9],
    ) -> io::Result<DecorationStats> {
        self.decorate_grid(cx.saturating_sub(1), cz.saturating_sub(1), 3, chunks)
    }

    /// Run the interior sources once each, west to east, then north to
    /// south. Coordinates identify the northwest corner including the halo.
    /// Ore writes can cross a chunk boundary. Retain the mutated neighbors
    /// until all sources that can affect a desired chunk have run.
    pub fn decorate_grid(
        &self,
        nw_x: i32,
        nw_z: i32,
        width: usize,
        chunks: &mut [DecorationChunk<'_>],
    ) -> io::Result<DecorationStats> {
        Ok(self.run_grid(nw_x, nw_z, width, chunks, None)?.stats)
    }

    fn run_grid(
        &self,
        nw_x: i32,
        nw_z: i32,
        width: usize,
        chunks: &mut [DecorationChunk<'_>],
        context: Option<DecorationContext<'_, '_>>,
    ) -> io::Result<DecorationReport> {
        self.run_grid_with_floors(nw_x, nw_z, width, chunks, context, &[])
    }

    fn run_grid_with_floors(
        &self,
        nw_x: i32,
        nw_z: i32,
        width: usize,
        chunks: &mut [DecorationChunk<'_>],
        context: Option<DecorationContext<'_, '_>>,
        floors: &[GenerationFloor],
    ) -> io::Result<DecorationReport> {
        if !floors.is_empty()
            && (floors.len() != chunks.len()
                || floors.iter().any(|map| {
                    map.ocean.iter().chain(&map.surface).any(|&y| {
                        !(self.min_y..=self.min_y + self.height as i32).contains(&i32::from(y))
                    })
                }))
        {
            return Err(invalid("inconsistent terrain generation floors"));
        }
        if width < 3 || !chunks.len().is_multiple_of(width) || chunks.len() / width < 3 {
            return Err(invalid(
                "ore decoration requires a rectangular grid with a border",
            ));
        }
        let depth = chunks.len() / width;
        for (origin, len) in [(nw_x, width), (nw_z, depth)] {
            if origin.unsigned_abs() > crate::terrain::MAX_CARVED_CHUNK
                || len > (crate::terrain::MAX_CARVED_CHUNK as i32 + 1 - origin) as usize
            {
                return Err(invalid("ore decoration grid outside world bounds"));
            }
        }
        // Validate the entire grid before any writes, even for an empty preset.
        let sections = chunks[0].biomes.len();
        for chunk in chunks.iter() {
            self.validate(chunk.cells, chunk.biomes)?;
            if chunk.biomes.len() != sections {
                return Err(invalid("inconsistent ore biome section count"));
            }
        }
        // Nether roof mushrooms and tall End plants can exceed the noise
        // depth. Expand once before any source runs in overlapping windows.
        if self.noise_height != self.height {
            for chunk in chunks.iter_mut() {
                if chunk.cells.states.len() == 256 * self.noise_height {
                    self.expand(chunk.cells);
                }
            }
        }
        let registry = context.as_ref().map(|c| c.registry);
        let terrain = context.as_ref().map(|c| c.terrain);
        let mut structures = context.and_then(|c| c.structures);
        let mut grid = Grid::new(
            self,
            ChunkPos::new(nw_x, nw_z),
            width,
            chunks,
            registry,
            terrain,
            floors,
        );
        if let Some(pass) = structures.as_deref_mut() {
            pass.prepare(&mut grid)?;
        }
        for z in 1..depth - 1 {
            for x in 1..width - 1 {
                grid.center = z * width + x;
                grid.source(
                    nw_x + x as i32,
                    nw_z + z as i32,
                    structures.as_deref_mut(),
                    #[cfg(test)]
                    None,
                )?;
            }
        }
        Ok(grid.report())
    }
}

pub(in crate::terrain) struct Grid<'a, 'b> {
    decorator: &'a OreDecorator,
    generation_min: i32,
    sea_level: i32,
    registry: Option<&'a crate::registry::RegistrySnapshot>,
    width: usize,
    nw_x: i32,
    nw_z: i32,
    chunks: &'a mut [DecorationChunk<'b>],
    stats: DecorationStats,
    nests: Vec<GeneratedNest>,
    gateways: Vec<GeneratedGateway>,
    room_entities: Vec<TemplateBlockEntity>,
    crystals: Vec<GeneratedCrystal>,
    fluid_ticks: Vec<SpringTick>,
    block_ticks: Vec<GeneratedBlockTick>,
    post_processing: Vec<[i32; 3]>,
    center: usize,
    // Level.getRandom() uses its own source-region stream, independent
    // of the decoration seed reset between features.
    region_random: Option<XoroshiroRandomSource>,
    // Only active inside a village feature pool element. The grid still
    // owns all writes reaching neighboring source and destination chunks.
    village_writes: Option<Vec<([i32; 3], u32)>>,
    // X-fast like chunks. Existing non-CrabGen loaders supply no snapshots.
    generation_floors: &'a [GenerationFloor],
    floor: [[i16; 256]; 9],
}

impl<'a, 'b> Grid<'a, 'b> {
    fn new(
        decorator: &'a OreDecorator,
        nw: ChunkPos,
        width: usize,
        chunks: &'a mut [DecorationChunk<'b>],
        registry: Option<&'a crate::registry::RegistrySnapshot>,
        terrain: Option<&crate::terrain::TerrainSampler>,
        floors: &'a [GenerationFloor],
    ) -> Self {
        Self {
            decorator,
            generation_min: terrain.map_or(decorator.min_y, |t| {
                t.generator_min_y().max(decorator.min_y)
            }),
            sea_level: terrain.map_or(63, |t| t.settings().sea_level),
            registry,
            width,
            nw_x: nw.x,
            nw_z: nw.z,
            chunks,
            stats: DecorationStats::default(),
            fluid_ticks: vec![],
            block_ticks: vec![],
            nests: vec![],
            gateways: vec![],
            room_entities: vec![],
            crystals: vec![],
            post_processing: vec![],
            center: 0,
            region_random: None,
            village_writes: None,
            generation_floors: floors,
            floor: [[i16::MIN; 256]; 9],
        }
    }
}

impl Grid<'_, '_> {
    fn report(self) -> DecorationReport {
        DecorationReport {
            stats: self.stats,
            nests: self.nests,
            gateways: self.gateways,
            room_entities: self.room_entities,
            crystals: self.crystals,
            fluid_ticks: self.fluid_ticks,
            block_ticks: self.block_ticks,
            post_processing: self.post_processing,
        }
    }

    fn source(
        &mut self,
        cx: i32,
        cz: i32,
        mut structures: Option<&mut StructurePass<'_>>,
        #[cfg(test)] mut history: Option<&mut tests::History>,
    ) -> io::Result<()> {
        let d = self.decorator;
        let mut eligible = vec![false; d.biome_count];
        for z in cz - 1..=cz + 1 {
            for x in cx - 1..=cx + 1 {
                for &id in self.chunks[self.chunk(x, z)].biomes.iter().flatten() {
                    eligible[id as usize] = true;
                }
            }
        }
        self.floor.fill([i16::MIN; 256]);
        self.region_random = None;
        let mut random = Random::new(XoroshiroRandomSource::new(0));
        let seed = random.set_decoration_seed(d.seed, cx << 4, cz << 4);
        let source = ChunkPos::new(cx, cz);
        let mut cursor = 0;
        for feature in &d.features {
            if let Some(pass) = structures.as_deref_mut() {
                pass.before(&mut cursor, feature.step, source, self)?;
            }
            if !feature.biomes.iter().zip(&eligible).any(|(&a, &b)| a && b) {
                continue;
            }
            #[cfg(test)]
            if history
                .as_ref()
                .is_some_and(|h| h.only_slot && !h.observes(feature))
            {
                continue;
            }
            #[cfg(test)]
            let start = random.count();
            self.stats.active += 1;
            random.set_feature_seed(seed, feature.index, feature.step);
            if let Placement::EveryLayer(layers) = &feature.placement {
                let success =
                    layers.place(self, &mut random, cx, cz, &feature.biomes, &feature.kind);
                self.stats.successful += usize::from(success);
                continue;
            }
            let mut success = false;
            // The compiled vanilla modifier sequence is count/rarity,
            // in-square, height, biome. Each attempt finishes the entire
            // sequence and placement before the next X/Z pair is drawn.
            for _ in 0..feature.count.sample(&mut random, cx << 4, cz << 4) {
                if let Placement::Patch {
                    rare: Some(chance), ..
                } = feature.placement
                    && random.next_float() >= 1. / chance as f32
                {
                    continue;
                }
                let (x, z) = if matches!(
                    feature.placement,
                    Placement::ChunkOrigin | Placement::OriginRange(_) | Placement::Fixed(_)
                ) {
                    (cx << 4, cz << 4)
                } else {
                    (
                        (cx << 4) + random.next_bounded(16),
                        (cz << 4) + random.next_bounded(16),
                    )
                };
                let position = feature.placement.sample(x, z, self, &mut random);
                #[cfg(test)]
                if let Some(log) = history.as_deref_mut().filter(|h| h.observes(feature)) {
                    log.attempt(self, source, [x, z], position, random.count() - start);
                }
                if let Some(pos) = position
                    // Some modifiers run between the heightmap and biome filter.
                    && (matches!(feature.kind, Feature::Aquatic(_) | Feature::Flowers(_) | Feature::Lush(_) | Feature::Threshold(_) | Feature::Speleothem(_) | Feature::SulfurPool(_))
                        || feature.biomes[self.biome(pos)])
                {
                    success |= self.invoke(feature, &mut random, pos, &feature.biomes)?;
                }
            }
            #[cfg(test)]
            if let Some(log) = history.as_deref_mut().filter(|h| h.observes(feature)) {
                log.draws.push((source, random.count() - start));
            }
            self.stats.successful += usize::from(success);
        }
        if let Some(pass) = structures {
            pass.before(&mut cursor, i32::MAX, source, self)?;
        }
        self.stats.random_draws += random.count() as u64;
        Ok(())
    }

    fn invoke(
        &mut self,
        feature: &Placed,
        random: &mut Random,
        pos: [i32; 3],
        biomes: &[bool],
    ) -> io::Result<bool> {
        Ok(match &feature.kind {
            Feature::Flat(layer) => layer.place(self, pos),
            Feature::SculkVein(sculk) => sculk.vein(self, random, pos)?,
            Feature::SculkPatch(sculk) => sculk.patch(self, random, pos)?,
            Feature::MonsterRoom(room) => room.place(self, random, pos),
            Feature::End(dep) => dep.place(self, random, pos),
            Feature::Nether(dep) => dep.place(self, random, pos),
            Feature::Deposit(dep) => dep.place(self, random, pos),
            Feature::Ore(ore) => ore.place(self, random, pos),
            Feature::Disk(disk) => disk.place(self, random, pos),
            Feature::Spring(spring) => spring.place(self, pos),
            Feature::Surface(feature) => feature.place(self, random, pos)?,
            Feature::Fossil(fossil) => fossil.place(self, random, pos)?,
            Feature::Speleothem(spikes) => spikes.place(self, random, pos, biomes),
            Feature::SulfurPool(pool) => pool.place(self, random, pos, biomes),
            Feature::Threshold(deposit) => deposit.place(self, random, pos, biomes),
            Feature::Aquatic(plant) => plant.place(self, random, pos, biomes),
            Feature::Stalk(stalk) => stalk.place(self, random, pos),
            Feature::Patch(patch) => patch.place(self, random, pos),
            Feature::Lush(planting) => planting.place(self, random, pos, biomes)?,
            Feature::Flowers(flowers) => flowers.place(self, random, pos, biomes),
            Feature::Lake(lake) => lake.place(self, random, pos),
            Feature::Geode(geode) => geode.place(self, random, pos),
            Feature::Frost(frost) => frost.place(self, random, pos),
            Feature::Tree(tree) => tree.place(self, random, pos),
            Feature::Vines(tree, up) => tree.vine(self, pos, *up),
            Feature::Woodland(group) => group.place(self, random, pos),
        })
    }

    fn chunk(&self, cx: i32, cz: i32) -> usize {
        // A flattened out-of-range X can alias the next row in a compact
        // window. Check both axes during bound source replay tests.
        #[cfg(test)]
        if !self.generation_floors.is_empty() {
            assert!(
                ((cx - self.nw_x) as usize) < self.width
                    && ((cz - self.nw_z) as usize) < self.chunks.len() / self.width,
                "outside feature window at {cx}, {cz}"
            );
        }
        (cz - self.nw_z) as usize * self.width + (cx - self.nw_x) as usize
    }

    fn biome(&self, pos: [i32; 3]) -> usize {
        // Only bound 26.3 replay supplies paired terrain and generation floors.
        // Use the direct BiomeManager sum order for its placement filters.
        let [x, y, z] = if self.generation_floors.is_empty() {
            self.decorator.zoom.quart(pos)
        } else {
            self.decorator.crabgen_zoom.source(pos)
        };
        let data = self.chunks[self.chunk(x >> 2, z >> 2)].biomes;
        let y = (y - (self.decorator.min_y >> 2)).clamp(0, data.len() as i32 * 4 - 1) as usize;
        data[y >> 2][(y & 3) * 16 + (z & 3) as usize * 4 + (x & 3) as usize] as usize
    }

    fn column(&self, x: i32, z: i32) -> (usize, usize) {
        let chunk = self.chunk(x >> 4, z >> 4);
        let column = (z & 15) as usize * 16 + (x & 15) as usize;
        (chunk, column)
    }

    fn index(&self, [x, y, z]: [i32; 3]) -> Option<(usize, usize)> {
        let dy = (y - self.decorator.min_y) as usize;
        if dy >= self.decorator.height {
            return None;
        }
        let (chunk, column) = self.column(x, z);
        Some((chunk, column * self.decorator.height + dy))
    }

    fn air(&self, pos: [i32; 3]) -> bool {
        self.index(pos).is_none_or(|(chunk, cell)| {
            let id = self.chunks[chunk].cells.states[cell];
            self.decorator.states[id as usize].air
        })
    }

    fn slot(&self, chunk: usize) -> usize {
        let relative = chunk + self.width + 1 - self.center;
        relative / self.width * 3 + relative % self.width
    }

    // Icebergs placed before ores can raise the live floor. Reading it for
    // an ore's early exit changes every later attempt in the feature stream.
    fn ocean_floor_wg(&mut self, x: i32, z: i32) -> i32 {
        if self.generation_floors.is_empty() {
            return self.ocean_floor(x, z);
        }
        let (chunk, column) = self.column(x, z);
        i32::from(self.generation_floors[chunk].ocean[column])
    }

    // Live OCEAN_FLOOR. Writes invalidate the affected column in this cache.
    fn ocean_floor(&mut self, x: i32, z: i32) -> i32 {
        let (chunk, column) = self.column(x, z);
        let slot = self.slot(chunk);
        let entry = &mut self.floor[slot][column];
        if *entry == i16::MIN {
            let d = self.decorator;
            let start = column * d.height;
            let states = &self.chunks[chunk].cells.states[start..start + d.height];
            let first = states
                .iter()
                .rposition(|&id| d.states[id as usize].motion)
                .map_or(0, |y| y as i32 + 1);
            *entry = (d.min_y + first) as i16;
        }
        i32::from(*entry)
    }
}
