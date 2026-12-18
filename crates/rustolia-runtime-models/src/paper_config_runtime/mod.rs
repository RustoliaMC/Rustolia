//! Standalone configuration runtime for Canvas 0cb80d2c (Minecraft 26.3,
//! Paper 1f0289c0).
//!
//! Paper's configuration packages map to the loader, field schema, value
//! types, serializers and migrations in this module. The spigot module contains
//! the input limiter and the region-threaded restart and reload commands.
//! Hosts provide active registry replacements, server state and command queues
//! through the configuration and Spigot APIs.
#![forbid(unsafe_code)]

pub mod configuration;
pub mod constraints;
mod defaults;
pub mod mapping;
mod migration_paths;
pub mod migrations;
mod packet_ids;
mod registry_keys;
mod schema;
pub mod serializers;
pub mod spigot;
pub mod tree;
pub mod types;

pub use configuration::{
    GlobalConfiguration, PaperConfigurations, PaperServerConfiguration, WorldConfiguration,
};
pub use tree::{ConfigError, Node, Result};

pub const VERSION_FIELD: &str = "_version";
pub const LEGACY_VERSION_FIELD: &str = "config-version";
pub const FINAL_LEGACY_VERSION: i32 = 27;

#[cfg(test)]
mod tests;
