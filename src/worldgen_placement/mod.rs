//! Height providers, block predicates, and feature placement for Canvas 0cb80d2c.

mod anchor;
pub mod block_predicates;
mod codec;
mod context;
pub mod height_providers;
mod placed_feature;
pub mod placement;

pub use anchor::{GenerationHeight, VerticalAnchor};
pub use block_predicates::{BlockPredicate, BlockPredicateType};
pub use codec::PlacementValueCodec;
pub use context::{
    BlockSample, Heightmap, PlacementContext, PlacementGenerator, PlacementWorld, PredicateWorld,
};
pub use height_providers::{HeightProvider, HeightProviderType};
pub use placed_feature::{
    FeatureExecutor, FeatureHolder, FeaturePlacer, PlacedFeature, PlacedFeatureHolder,
    PlacedFeatureSet,
};
pub use placement::{CaveSurface, PlacementModifier, PlacementModifierTypes};

#[cfg(test)]
mod tests;
