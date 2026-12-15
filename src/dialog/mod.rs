//! Minecraft 26.3 dialog definitions and their data codecs.
//!
//! The standard JSON and NBT codecs preserve registry identifiers. Use the
//! `*_with` variants with a registry snapshot to check referenced entries and tags.

#[macro_use]
mod codec;
pub mod action;
pub mod body;
pub mod input;
pub mod registry;
mod types;
mod variable_chars;

pub use registry::{DialogTypes, Dialogs};
pub use types::*;

#[cfg(test)]
mod tests;
