//! Vanilla terrain density routing in newly generated terrain. A compiled
//! preset is shared across seeds. Samplers own their seeded octave stacks,
//! and each bulk call reuses its lattice and node cache within one worker.

mod aquifer;
mod blended;
pub(crate) mod fungus;
mod graph;
pub(crate) mod mushroom;
mod ore;
pub(crate) mod place;
pub(crate) use ore::{Flowers, GenerationHeights, OreShape};
pub(crate) use ore::{SPIKE_CENTERS, island_cells, spike_blocks};
mod read;
pub mod structure;
pub use ore::{
    CarvedVolume, DecoratedVolume, DecorationChunk, DecorationReport, DecorationStats,
    GeneratedBlockTick, GeneratedCrystal, GeneratedGateway, GeneratedNest, OreDecorator,
    SpringTick, TerrainDecorator, VANILLA_AQUATIC, VANILLA_CAVERNS, VANILLA_DECORATIONS,
    VANILLA_END_FEATURES, VANILLA_FROST, VANILLA_MONSTER_ROOMS, VANILLA_NETHER_FEATURES,
    VANILLA_NETHER_PATCHES, VANILLA_ORES, VANILLA_STALKS, VANILLA_VEGETATION, VANILLA_WOODLANDS,
};
mod surface;
pub(crate) mod trees;
pub(crate) mod trig;
mod volume;
mod weather;
pub use surface::{CarvingRange, SurfaceChunk, SurfaceSampler};
pub(crate) use weather::warm_enough_to_rain;

use crate::climate::BiomePreset;
use crate::noise::NoiseStack;
use crate::random::{
    LegacyRandomSource, PositionalRandomFactory, RandomSource, XoroshiroRandomSource,
};
pub use aquifer::{BaseBlock, BaseCell};
use blended::Blended;
use graph::{Evaluator, Program};
use std::sync::Arc;

// A border view can reach two chunks beyond the playable edge. Replaying
// the target's neighboring sources requires another two chunks of inputs.
const MAX_DECORATED_CHUNK: u32 = 1_875_002;
// A ruin cluster touching one of the nine feature sources can need
// terrain five chunks from the target, including an exposed neighbor face.
const MAX_CARVED_CHUNK: u32 = MAX_DECORATED_CHUNK + 5;

pub const VANILLA_TERRAIN: &str = "target/registry/terrain.bin";

/// Vanilla multi-noise presets and the End.
pub struct Terrain {
    programs: [Arc<Program>; 5],
    source: Arc<serde_json::Value>,
}

/// Dimensions of the noise generation step. Nether generation fills only
/// the bottom 128 blocks even when the dimension has a higher build limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainSettings {
    pub min_y: i32,
    pub height: usize,
    pub sea_level: i32,
}

pub struct TerrainSampler {
    flat_column: Option<Vec<BaseCell>>,
    program: Arc<Program>,
    source: Arc<serde_json::Value>,
    preset: BiomePreset,
    seed: i64,
    noises: Vec<NoiseStack>,
    islands: Option<Box<crate::noise::EndIslands>>,
    blended: Vec<Blended>,
    aquifer_random: crate::random::XoroshiroPositionalRandomFactory,
}

fn lerp(t: f32, low: f32, high: f32) -> f32 {
    low + t * (high - low)
}

impl Terrain {
    pub fn sampler(&self, preset: BiomePreset, seed: i64) -> TerrainSampler {
        let program = Arc::clone(
            &self.programs[match preset {
                BiomePreset::Nether => 0,
                BiomePreset::Overworld => 1,
                BiomePreset::LargeBiomes => 2,
                BiomePreset::Amplified => 3,
                BiomePreset::End => 4,
            }],
        );
        let legacy = matches!(preset, BiomePreset::Nether | BiomePreset::End);
        let old = LegacyRandomSource::new(seed).fork_positional();
        let modern = XoroshiroRandomSource::new(seed).fork_positional();
        let noises = program
            .noises
            .iter()
            .map(|(name, params)| {
                if legacy {
                    params.create(&mut old.from_hash_of(name))
                } else {
                    params.create(&mut modern.from_hash_of(name))
                }
            })
            .collect();
        let blended = program
            .blended
            .iter()
            .map(|config| {
                if legacy {
                    Blended::new(&mut LegacyRandomSource::new(seed), *config)
                } else {
                    Blended::new(&mut modern.from_hash_of("minecraft:terrain"), *config)
                }
            })
            .collect();
        TerrainSampler {
            flat_column: None,
            program,
            source: Arc::clone(&self.source),
            preset,
            seed,
            noises,
            blended,
            islands: (preset == BiomePreset::End)
                .then(|| Box::new(crate::noise::EndIslands::new(seed))),
            aquifer_random: modern.from_hash_of("minecraft:aquifer").fork_positional(),
        }
    }
}

impl TerrainSampler {
    pub fn preset(&self) -> BiomePreset {
        self.preset
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    pub fn has_material_rules(&self) -> bool {
        self.source["rules"].is_object()
            && self.source["conditions"].is_object()
            && self.source["temperatures"].is_object()
    }

    pub fn settings(&self) -> TerrainSettings {
        let mut settings = self.program.settings;
        if self.flat_column.is_some() {
            settings.sea_level = -63;
        }
        settings
    }

    pub(crate) fn generator_min_y(&self) -> i32 {
        if self.flat_column.is_some() {
            0
        } else {
            self.program.settings.min_y
        }
    }

    /// Scalar Java sampleValue, with trilinear interpolation in X, Y, Z
    /// order. For actual chunk blocks use density_chunk or density_column.
    pub fn density(&self, block: [i32; 3]) -> f32 {
        Evaluator::new(self).sample(self.program.density, block)
    }

    pub fn chunk_surface_level(&self, x: i32, z: i32) -> f32 {
        Evaluator::new(self).sample(self.program.surface, [x, 0, z])
    }

    /// Full-height column using the volume interpolation order of chunk
    /// generation. Index 0 represents settings().min_y.
    pub fn density_column(&self, x: i32, z: i32) -> Vec<f32> {
        self.volume(x, z, 1)
    }

    /// Contiguous Y, then X, then Z, as in DensityVolume. Density > 0
    /// selects the preset's default solid before material replacement.
    pub fn density_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<f32> {
        self.volume(chunk_x << 4, chunk_z << 4, 16)
    }
}
