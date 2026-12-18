//! Canvas data conversion and the Minecraft Java 26.3 save-upgrade pipeline.

#![forbid(unsafe_code)]

pub mod adapter;
pub mod benchmark;
pub mod component;
pub mod converters;
pub mod engine;
pub mod hooks;
pub mod pipeline;
pub mod registry;
pub mod types;
pub mod versions;
pub mod walkers;

pub use engine::{Conversion, Error, MCDataConverter, Result};
pub use pipeline::SaveUpgradePipeline;
pub use registry::{DataKind, MCTypeRegistry};

#[cfg(test)]
mod tests;
