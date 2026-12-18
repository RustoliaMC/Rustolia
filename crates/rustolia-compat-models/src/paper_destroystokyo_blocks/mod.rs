//! Standalone Paper services and CraftBukkit block projections for Minecraft 26.3.
//!
//! The server supplies world, navigation, service and presentation adapters.
//! Block handles identify live state owned by the world. Captured data is edited
//! independently and applied through the world's exclusive mutation interface.
#![forbid(unsafe_code)]

pub mod block;
pub mod container;
pub mod entity;
pub mod loot;
pub mod network;
pub mod profile;
pub mod proxy;
pub mod server;
pub mod sign;
pub mod spawner;
pub mod tiles;
pub mod version;

pub type Uuid = [u8; 16];
pub type BlockPos = [i32; 3];

#[cfg(test)]
mod tests;
