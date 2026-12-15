//! Standalone legacy Paper API contracts for Canvas 26.3.
//!
//! Adapters supply live worlds, profile services, event listeners and Spark.
//! Values and selectors can also be used independently of the server.
//!
//! The Paper source inventory comprises 49 DestroyStokyo sources outside the
//! event package, 14 Aikar timings sources, five Aikar utility sources and four
//! Spigot sources. Package annotations are represented by module contracts,
//! Rust references, and explicit optional values. The generated vanilla goals
//! and material tag recipes use the Minecraft 26.3 catalogs.
#![forbid(unsafe_code)]

pub mod aikar_util;
pub mod client;
pub mod entity;
pub mod exceptions;
pub mod goals;
pub mod materials;
pub mod names;
pub mod particle;
pub mod profile;
pub mod services;
pub mod spigot;
pub mod timings;
pub mod vanilla_goals;

pub type Uuid = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location<W> {
    pub world: W,
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl<W> Location<W> {
    pub const fn new(world: W, position: [f64; 3]) -> Self {
        Self {
            world,
            position,
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

#[cfg(test)]
mod tests;
