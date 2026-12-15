#![forbid(unsafe_code)]

//! Standalone Paper registry and command bridge for Minecraft 26.3.
//! The host supplies game-world operations through opaque handles.

pub mod arguments;
pub mod builtins;
pub mod catalog;
pub mod commands;
pub mod conversions;
pub mod data;
pub mod registry;
pub mod sets;
pub mod source;

#[cfg(test)]
mod tests;
