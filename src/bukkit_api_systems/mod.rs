//! Standalone Bukkit system APIs from Canvas `0cb80d2c` and Paper `1f0289c0`.
//! Hosts supply server services through traits. Configuration file I/O uses
//! the workspace's Serde and YAML dependencies.
#![forbid(unsafe_code)]

pub mod command;
pub mod configuration;
pub mod conversations;
pub mod generator;
pub mod scoreboard;

#[cfg(test)]
mod tests;
