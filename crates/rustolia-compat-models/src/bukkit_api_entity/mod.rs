//! Bukkit entity contracts from Canvas `0cb80d2c` and Paper `1f0289c0` (MC 26.3).
//!
//! Entity and service implementations live in the host. Implement [`EntityBackend`]
//! to resolve generational handles and execute operations. Bind an [`ObjectRef`]
//! to call the corresponding interface's typed methods. The interface graph is
//! also available at runtime through [`Capability`].
//! The host supplies server behavior, including default methods that depend on
//! server objects. Pure enum, key and capability queries are local.
//!
//! The [`sources`] iterator identifies the 115 unmapped sources and the related
//! interfaces and enums used by their signatures and inheritance.

#![forbid(unsafe_code)]

mod capability;
mod entity_type;
pub mod foreign;
mod handle;
mod interfaces;
pub mod memory;
pub mod values;

pub use capability::Capability;
pub use entity_type::EntityType;
pub use handle::*;
pub use interfaces::*;
pub use memory::{MemoryKey, MemoryKind, MemoryType};
pub use values::*;

pub const CANVAS_REVISION: &str = "0cb80d2c";
pub const PAPER_REVISION: &str = "1f0289c0fb4ee09305f07053638e58b2a015975c";
pub const MINECRAFT_VERSION: &str = "26.3";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    /// Path relative to the Java entity package.
    pub path: &'static str,
    pub unmapped: bool,
}

/// Both inventory states are included to preserve inherited API contracts.
pub fn sources() -> impl Iterator<Item = Source> {
    include_str!("sources.tsv").lines().filter_map(|line| {
        let (path, state) = line.split_once('\t')?;
        Some(Source {
            path,
            unmapped: state == "unmapped",
        })
    })
}

#[cfg(test)]
mod tests;
