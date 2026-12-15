//! Standalone Canvas data conversions from DataVersion 3564 through 5016.
//!
//! Use [VersionRegistry::update] for complete data versions or
//! [VersionRegistry::update_steps] for subversion boundaries. File-level
//! callers can map their root types to [DataTypeId] and their tags to [NbtValue].
//! The Canvas 26.3 release uses DataVersion 5023.
#![forbid(unsafe_code)]

#[macro_use]
mod nbt;
use nbt::*;
pub use nbt::{MapTag, NbtValue};

#[macro_use]
mod registry;
pub use registry::Context;
pub use registry::{
    BlockEntityRemoval, DataTypeId, RegistrationKind, Version, VersionRegistration, VersionRegistry,
};

mod components;
mod early;
mod latest;
mod legacy_item;
mod modern;
mod parse;
mod release;
mod text;
mod traversal;

#[cfg(test)]
mod tests;
