//! Canvas data conversion primitives for Minecraft Java 26.3.
//!
//! The registration API accepts schema rules supplied by the caller. The
//! version-specific Minecraft schema modules are outside this module's scope.

#![forbid(unsafe_code)]

pub mod adapter;
pub mod benchmark;
pub mod component;
pub mod converters;
pub mod engine;
pub mod hooks;
pub mod registry;
pub mod types;
pub mod versions;
pub mod walkers;

pub use engine::{Conversion, Error, MCDataConverter, Result};
pub use registry::{DataKind, MCTypeRegistry};

#[cfg(test)]
mod tests;
