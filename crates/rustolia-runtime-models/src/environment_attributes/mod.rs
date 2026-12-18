//! Environment attributes, layered sampling, and data-driven modifiers.

mod ambient;
mod codec;
mod lerp;
mod map;
pub mod modifier;
pub mod registry;
mod sampler;
mod system;
mod types;
pub mod weather;

pub use ambient::*;
pub use codec::CodecError;
pub use lerp::{LerpFunction, argb_from_packed, pack_argb, rgb_from_packed};
pub use map::{Entry, EnvironmentAttributeMap, EnvironmentAttributeMapBuilder};
pub use registry::EnvironmentAttributes;
pub use sampler::{EnvironmentAttributeProbe, GaussianSampler, SpatialAttributeInterpolator};
pub use system::{
    BiomeAccess, EmptyAttributeReader, EnvironmentAttributeLayer, EnvironmentAttributeReader,
    EnvironmentAttributeSystem, EnvironmentAttributeSystemBuilder, TimeBasedLayer, ValueSampler,
};
pub use types::{
    AttributeRange, AttributeType, AttributeTypes, AttributeValue, BedRule, BedRuleKind,
    EnvironmentAttribute, MoonPhase, TriState,
};

pub type Position = [f64; 3];
pub type BlockPosition = [i32; 3];
