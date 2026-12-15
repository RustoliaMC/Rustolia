//! Standalone Minecraft 26.3 combat entity and vehicle mechanics.
//!
//! World queries and gameplay event dispatch are supplied by the caller.
//! Rust references and options express the Java packages' nullability defaults.
#![forbid(unsafe_code)]

pub mod boss;
pub mod monster;
pub mod projectile;
pub mod vehicle;

mod math;
pub use math::{BlockPos, Vec3};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

#[cfg(test)]
mod tests;
