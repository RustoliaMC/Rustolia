//! Brain behavior scheduling, declarative triggers, and mob behaviors from Canvas 26.3.
//!
//! Hosts provide world queries and apply commands through [World]. Each mob
//! owns its memory and its own instances of stateful behaviors. Each tick,
//! advance memory expiry, try to start stopped controls, then tick the running
//! controls in activity order. Register the brain profile's memory keys before
//! its first update.
#![forbid(unsafe_code)]

pub mod animal;
pub mod combat;
pub mod declarative;
pub mod engine;
pub mod long_jump;
pub mod movement;
pub mod spear;
pub mod trackers;
pub mod utility;
pub mod villager;
pub mod warden;
pub mod world;

pub use declarative::*;
pub use engine::*;
pub use trackers::*;
pub use world::*;

#[cfg(test)]
mod tests;
