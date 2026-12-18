//! Standalone entity AI, with world queries and effects supplied by the caller.
#![forbid(unsafe_code)]

pub mod attributes;
pub mod control;
pub mod goal;
pub mod memory;
pub mod sensing;
pub mod util;
pub mod world;

/// Gossip package metadata.
pub mod gossip {}
/// Path navigation package metadata.
pub mod navigation {}
/// Targeting package metadata.
pub mod targeting {}
/// Village package metadata.
pub mod village {
    /// Point-of-interest package metadata.
    pub mod poi {}
}

#[cfg(test)]
mod tests;
