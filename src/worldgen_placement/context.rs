use super::anchor::GenerationHeight;
use super::codec::{invalid, string};
use super::placed_feature::PlacedFeature;
use crate::phys::{BlockPos, Direction};
use crate::registry::BlockState;
use serde_json::Value;
use std::io;

/// The state and fluid at a position. IDs use their full namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockSample<'a> {
    pub block: &'a str,
    pub fluid: &'a str,
    pub air: bool,
    pub solid: bool,
    pub replaceable: bool,
}

pub trait PredicateWorld {
    fn bounds(&self) -> GenerationHeight;
    /// The effective generator bounds for height predicates in a generation level.
    fn predicate_height(&self) -> GenerationHeight {
        self.bounds()
    }

    fn block_at(&self, pos: BlockPos) -> BlockSample<'_>;
    fn biome_at(&self, pos: BlockPos) -> &str;
    fn in_tag(&self, registry: &str, tag: &str, id: &str) -> bool;
    fn has_sturdy_face(&self, pos: BlockPos, face: Direction) -> bool;
    fn would_survive(&self, state: &BlockState, pos: BlockPos) -> bool;
    /// Equivalent to testing a full block shape at this position against entities.
    fn is_unobstructed(&self, pos: BlockPos) -> bool;

    fn inside_build_height(&self, y: i32) -> bool {
        let bounds = self.bounds();
        y >= bounds.min_y && y < bounds.min_y.wrapping_add(bounds.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heightmap {
    WorldSurfaceWg,
    WorldSurface,
    OceanFloorWg,
    OceanFloor,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

impl Heightmap {
    pub const fn name(self) -> &'static str {
        match self {
            Self::WorldSurfaceWg => "WORLD_SURFACE_WG",
            Self::WorldSurface => "WORLD_SURFACE",
            Self::OceanFloorWg => "OCEAN_FLOOR_WG",
            Self::OceanFloor => "OCEAN_FLOOR",
            Self::MotionBlocking => "MOTION_BLOCKING",
            Self::MotionBlockingNoLeaves => "MOTION_BLOCKING_NO_LEAVES",
        }
    }

    pub(super) fn from_json(value: &Value) -> io::Result<Self> {
        match string(value)? {
            "WORLD_SURFACE_WG" => Ok(Self::WorldSurfaceWg),
            "WORLD_SURFACE" => Ok(Self::WorldSurface),
            "OCEAN_FLOOR_WG" => Ok(Self::OceanFloorWg),
            "OCEAN_FLOOR" => Ok(Self::OceanFloor),
            "MOTION_BLOCKING" => Ok(Self::MotionBlocking),
            "MOTION_BLOCKING_NO_LEAVES" => Ok(Self::MotionBlockingNoLeaves),
            name => Err(invalid(format!("unknown heightmap {name}"))),
        }
    }
}

pub trait PlacementWorld: PredicateWorld {
    /// The first available Y above the highest state selected by the heightmap.
    fn heightmap(&self, heightmap: Heightmap, x: i32, z: i32) -> i32;
}

pub trait PlacementGenerator {
    fn generation_bounds(&self) -> GenerationHeight;
    fn biome_has_feature(&self, biome: &str, feature: &PlacedFeature) -> bool;
}

pub struct PlacementContext<'a> {
    pub world: &'a dyn PlacementWorld,
    pub generator: &'a dyn PlacementGenerator,
    pub top_feature: Option<&'a PlacedFeature>,
    pub(super) generation_height: GenerationHeight,
}

impl<'a> PlacementContext<'a> {
    pub fn new(
        world: &'a dyn PlacementWorld,
        generator: &'a dyn PlacementGenerator,
        top_feature: Option<&'a PlacedFeature>,
    ) -> Self {
        let world_height = world.bounds();
        let generator_height = generator.generation_bounds();
        Self {
            world,
            generator,
            top_feature,
            generation_height: GenerationHeight {
                min_y: world_height.min_y.max(generator_height.min_y),
                height: world_height.height.min(generator_height.height),
                sea_level: generator_height.sea_level,
            },
        }
    }

    pub const fn generation_height(&self) -> GenerationHeight {
        self.generation_height
    }
}
