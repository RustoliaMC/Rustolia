//! Level geometry, access contracts, world configuration, and generation utilities.
//!
//! World storage and engine callbacks are supplied by the caller.

#![forbid(unsafe_code)]

mod access;
pub mod biome;
pub mod blockscan;
mod collision;
mod coordinates;
pub mod dimension;
pub mod gamerules;
pub mod material;
mod settings;
mod spawning;
mod structures;
pub mod validation;

pub use access::*;
pub use collision::*;
pub use coordinates::*;
pub use settings::*;
pub use spawning::*;
pub use structures::*;

#[cfg(test)]
mod tests;
