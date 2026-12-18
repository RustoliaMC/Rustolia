//! Canvas 26.3 data-fix utilities, migration schedule, and modern schema descriptors.
//!
//! The registry describes the structure of versioned data. An executable
//! migration engine can implement [DataFixer] to use the versioned codec helpers.

#![forbid(unsafe_code)]

mod data_fix_types;
mod extra_data_fix_utils;
pub mod legacy_component_data_fix_utils;
mod packed_bit_storage;
mod pipeline;
mod schema;

pub use data_fix_types::{
    DATA_VERSION, DataFixTypes, DataFixer, TYPES_FOR_LEVEL_LIST, VersionedCodec,
};
pub use extra_data_fix_utils::*;
pub use packed_bit_storage::{PackedBitStorage, PackedBitStorageError};
pub use pipeline::*;
pub use schema::*;

#[cfg(test)]
mod tests;
