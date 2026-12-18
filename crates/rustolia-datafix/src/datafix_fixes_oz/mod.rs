//! Standalone NBT transforms for the O–Z Canvas data-fix sources.
//!
//! The caller supplies the schema node at the fix's version boundary and visits
//! nested nodes as needed. This registry is indexed by source name, not version.
#![forbid(unsafe_code)]

mod blocks;
mod dynamic;
mod entities;
mod options;
mod particle;
mod registry;
mod saved;
mod snbt;
mod stats;
mod tables;
mod text;
mod worldgen;

pub use dynamic::{Dynamic, MapTag};
pub use registry::{
    BlockEntityRemoved, DataFix, EntityRenamer, FIXES, Fix, FixError, FixOptions, NameRenamer,
    Node, SchemaRoundTrip, SourceKind, find_fix, references,
};

#[cfg(test)]
mod tests;
