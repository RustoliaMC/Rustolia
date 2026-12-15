//! Core structure generation and placement registration.

use super::{
    features::holder_set_codec,
    pieces::{PiecesContainer, StructurePiece, StructurePiecesBuilder},
    settings::Decoration,
};
use crate::{
    components::predicates::HolderSet,
    phys::BlockPos,
    random::{LegacyRandomSource, WorldgenRandom},
    region::ChunkPos,
    worldgen_placement::Heightmap,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub use super::registries::{BuiltinStructureSets, BuiltinStructures};

pub mod placement {
    //! Registered placement codecs.
    pub use super::super::registries::StructurePlacements;
}

#[path = "stronghold_layout.rs"]
mod stronghold_layout;

#[expect(
    clippy::module_inception,
    reason = "Matches the nested Java structure package and existing Rust paths"
)]
pub mod structures {
    //! Structure generators.
    pub use super::StrongholdStructure;
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainAdjustment {
    #[default]
    None,
    Bury,
    BeardThin,
    BeardBox,
    Encapsulate,
}

impl TerrainAdjustment {
    fn is_none(&self) -> bool {
        *self == Self::None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StructureSettings {
    #[serde(with = "holder_set_codec")]
    pub biomes: HolderSet,
    pub spawn_overrides: BTreeMap<String, Value>,
    pub step: Decoration,
    #[serde(default, skip_serializing_if = "TerrainAdjustment::is_none")]
    pub terrain_adaptation: TerrainAdjustment,
}

pub type StructureRandom = WorldgenRandom<LegacyRandomSource>;

pub struct SinglePieceStructure<C> {
    pub constructor: C,
    pub width: i32,
    pub depth: i32,
    pub settings: StructureSettings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationStub {
    pub position: BlockPos,
    pub pieces: PiecesContainer,
}

impl<C: Fn(&mut StructureRandom, i32, i32) -> StructurePiece> SinglePieceStructure<C> {
    pub fn find_generation_point(
        &self,
        chunk: ChunkPos,
        sea_level: i32,
        could_have_valid_biome: impl FnOnce() -> bool,
        mut first_occupied: impl FnMut(Heightmap, i32, i32) -> i32,
    ) -> Option<BlockPos> {
        if !could_have_valid_biome() {
            return None;
        }
        let (x, z) = (chunk.x << 4, chunk.z << 4);
        let surface = Heightmap::WorldSurfaceWg;
        let heights = [
            first_occupied(surface, x, z),
            first_occupied(surface, x, z + self.depth),
            first_occupied(surface, x + self.width, z),
            first_occupied(surface, x + self.width, z + self.depth),
        ];
        if heights.into_iter().min()? < sea_level {
            return None;
        }
        Some([x + 8, first_occupied(surface, x + 8, z + 8), z + 8])
    }

    pub fn generate_piece(
        &self,
        chunk: ChunkPos,
        random: &mut StructureRandom,
        builder: &mut StructurePiecesBuilder,
    ) {
        builder.add_piece((self.constructor)(random, chunk.x << 4, chunk.z << 4));
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StrongholdStructure {
    pub settings: StructureSettings,
}

impl StrongholdStructure {
    pub const TYPE: &'static str = "minecraft:stronghold";

    pub fn find_generation_point(&self, chunk: ChunkPos) -> BlockPos {
        [chunk.x << 4, 0, chunk.z << 4]
    }

    pub fn generate(
        &self,
        seed: i64,
        chunk: ChunkPos,
        sea_level: i32,
        min_y: i32,
    ) -> GenerationStub {
        GenerationStub {
            position: self.find_generation_point(chunk),
            pieces: stronghold_layout::build(seed, chunk, sea_level, min_y),
        }
    }
}
