//! Standalone Paper registry contracts for Canvas 0cb80d2c and Paper 1f0289c0.
//!
//! Hosts supply registry values and data-pack tags during bootstrap. The API
//! keeps typed identifiers, registry storage, and anonymous entries separate.
#![forbid(unsafe_code)]

mod access;
pub mod data;
pub mod event;
mod identity;
pub mod keys;
pub mod set;
pub mod tag;

pub use access::{Reference, Registry, RegistryAccess};
pub use data::{RegistryBuilder, RegistryBuilderFactory, RegistryHolder};
pub use identity::{Key, RegistryKey, TypedKey, registries, types};
pub use set::{RegistryKeySet, RegistrySet, RegistryValueSet, RegistryValueSetBuilder};
pub use tag::{Tag, TagKey, TagStore};

use std::fmt;

pub type Result<T> = std::result::Result<T, RegistryError>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistryError {
    InvalidKey(String),
    UnknownRegistry(Key),
    UnavailableRegistry(Key),
    DuplicateRegistry(Key),
    RegistryTypeMismatch(Key),
    WrongRegistry { expected: Key, actual: Key },
    AccessAlreadyInstalled,
    AccessNotInstalled,
    Frozen(Key),
    DuplicateEntry(Key),
    MissingEntry(Key),
    UnregisteredValue(Key),
    MissingTag(Key),
    TagAlreadyBound(Key),
    BuilderAlreadyCreated,
    BuilderNotCreated,
    MissingField(&'static str),
    InvalidField(&'static str),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RegistryError {}

fn check_registry(expected: &Key, actual: &Key) -> Result<()> {
    if actual == expected {
        Ok(())
    } else {
        Err(RegistryError::WrongRegistry {
            expected: expected.clone(),
            actual: actual.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
