//! Bukkit block contracts and legacy material-data codecs for Paper 26.3.
//!
//! World-backed traits are implemented by the host. Legacy codecs are standalone
//! values and retain all eight bits when read or written as raw data.
#![forbid(unsafe_code)]

pub mod block;
pub mod material;

pub use block::{Block, BlockFace, BlockState, BlockSupport, BlockType};

#[cfg(test)]
mod tests;
