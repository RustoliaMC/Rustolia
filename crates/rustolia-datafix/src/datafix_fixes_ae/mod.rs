#![forbid(unsafe_code)]
//! Standalone NBT data fixes from Canvas 26.3 (0cb80d2c).
//!
//! Each invocation targets one schema node. Callers select a fix by source name and
//! apply it to the corresponding node, in data-version order.

mod attributes;
mod blocks;
mod chunks;
mod dynamic;
mod entities;
mod misc;
mod registry;
mod state;
mod tables;

pub use dynamic::{Dynamic, MapTag};
pub use misc::{uuid_from_words, uuid_words};
pub use registry::{DataFix, FIXES, Fix, FixError, FixOptions, Node, Registry, UuidSource};
pub use state::{legacy_block_name, legacy_block_state, upgrade_block_state};

#[cfg(test)]
mod tests;
