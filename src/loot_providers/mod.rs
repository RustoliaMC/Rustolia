//! Context-dependent loot values and their data pack codecs.

mod codec;
pub mod context;
pub mod floats;
pub mod ints;
pub mod nbt;
pub mod number;
mod path;
pub mod score;
pub mod validation;

pub use context::{Evaluation, EvaluationError, ProviderContext, ProviderRegistry};
pub use floats::{ContextFloatProvider, ResolvableFloat};
pub use ints::{ContextIntProvider, ResolvableInt};
pub use number::{DecodeContext, Holder, HolderSet, NumberProvider};

#[cfg(test)]
mod tests;
