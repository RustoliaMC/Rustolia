//! Canvas 26.3 Minecraft data conversions, V2100 through V3459.

#![forbid(unsafe_code)]

mod chunk;
mod entities;
mod ir;
mod names;
pub(crate) mod registry;
mod rules;
pub mod rustolia;
pub(crate) mod walkers;
mod worldgen;

pub use ir::{MapTag, Tag};
pub use registry::{ConversionError, DataTypeId, VERSIONS, Version, VersionRegistry};

#[cfg(test)]
mod tests;
