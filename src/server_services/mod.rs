//! Server startup, resource and player services, and dedicated server protocols.
#![forbid(unsafe_code)]

pub mod chase;
pub mod core;
pub mod eula;
pub mod functions;
pub mod notifications;
pub mod permissions;
pub mod players;
pub mod query_gs4;
pub mod rcon;
pub mod watchdog;
pub mod world;

pub use core::ServerInterface;

/// Boss event package nullability is expressed through Rust types.
pub mod bossevents {}

/// Waypoint package nullability is expressed through Rust types.
pub mod waypoints {}

#[cfg(test)]
mod tests;
