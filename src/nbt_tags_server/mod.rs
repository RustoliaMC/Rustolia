//! NBT visitors, tag definitions, and server-side command and lifecycle models
//! for Minecraft Java 26.3 (protocol 777).
#![forbid(unsafe_code)]

pub mod nbt;
pub mod resources;
pub mod server;
pub mod tags;

#[cfg(test)]
mod tests;
