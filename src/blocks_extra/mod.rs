//! Standalone block behavior, geometry, and world-facing contracts for Canvas 26.3.
//!
//! Source coverage for `net.minecraft.world.level.block`.
//!
//! - [`transform`] covers Mirror and Rotation.
//! - [`collections`] covers ColorCollection and WeatheringCopperCollection.
//! - [`geometry`] covers AirBlock, BarrierBlock, CrossCollisionBlock,
//!   DirectionalBlock, FaceAttachedHorizontalDirectionalBlock,
//!   HalfTransparentBlock, HorizontalDirectionalBlock, PipeBlock, RenderShape,
//!   RodBlock, RotatedPillarBlock, SegmentableBlock, SlabBlock, StairBlock,
//!   SupportType, TransparentBlock, and WaterloggedTransparentBlock.
//! - [`level_event`] covers LevelEvent.
//! - [`rail`] covers RailState.
//! - [`mechanics`] covers DragonEggBlock, HoneyBlock, ScaffoldingBlock,
//!   SlimeBlock, SpongeBlock, and WetSpongeBlock.
//! - [`interactive`] covers ChainBlock, CopperChestBlock, CopperGolemStatueBlock,
//!   CraftingTableBlock, DropExperienceBlock, EndRodBlock, HeavyCoreBlock,
//!   LanternBlock, LightBlock, LightningRodBlock, PoweredBlock, RedStoneOreBlock,
//!   TrappedChestBlock, WeatheringCopperChainBlock, and WeatheringLightningRodBlock.
//! - [`natural`] covers AmethystBlock, AmethystClusterBlock, BonemealableBlock,
//!   BonemealableFeaturePlacerBlock, BonemealSource, BuddingAmethystBlock,
//!   CactusFlowerBlock, CryingObsidianBlock, FallingParticlesLeavesBlock, FlowerBlock,
//!   HangingMossBlock, HayBlock, InfestedBlock, InfestedRotatedPillarBlock, MudBlock,
//!   PumpkinBlock, SnifferEggBlock, TintedParticleLeavesBlock,
//!   UntintedParticleLeavesBlock, and VegetationBlock.
//! - [`decoration`] covers AbstractBannerBlock, BeaconBeamBlock, GlazedTerracottaBlock,
//!   PiglinWallSkullBlock, PlainSignBlock, PlayerHeadBlock, PlayerWallHeadBlock,
//!   SignBlock, StainedGlassBlock, StainedGlassPaneBlock, TintedGlassBlock,
//!   WitherWallSkullBlock, and WoolCarpetBlock.
//! - [`contracts`] covers BaseEntityBlock, EntityBlock, GameMasterBlock, JigsawBlock,
//!   Portal, SpawnerBlock, StructureBlock, StructureVoidBlock, TestBlock,
//!   TestInstanceBlock, TrialSpawnerBlock, and the entity interfaces BlockEntityTicker,
//!   BoundingBoxRenderable, and TickingBlockEntity. The nullability contracts from
//!   the block, entity, entity.trialspawner, entity.vault, and grower package
//!   annotations are expressed using Rust references and `Option`.
#![forbid(unsafe_code)]

pub mod collections;
pub mod contracts;
pub mod decoration;
pub mod geometry;
pub mod interactive;
pub mod level_event;
pub mod mechanics;
pub mod natural;
pub mod rail;
pub mod transform;
pub mod water;

pub use crate::phys::{Axis, BlockPos, Direction};

pub(crate) const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Return the adjacent position, or `None` at the coordinate boundary.
pub fn relative(pos: BlockPos, direction: Direction) -> Option<BlockPos> {
    offset(pos, direction.step())
}

pub fn offset([x, y, z]: BlockPos, [dx, dy, dz]: BlockPos) -> Option<BlockPos> {
    Some([x.checked_add(dx)?, y.checked_add(dy)?, z.checked_add(dz)?])
}
