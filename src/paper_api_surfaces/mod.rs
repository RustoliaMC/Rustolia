#![forbid(unsafe_code)]

//! Standalone Paper API values and host interfaces for Canvas 26.3.
//! Engine-owned state enters through typed adapters, including ownership updates
//! and ticks for the regionized schedulers.

pub mod advancement;
pub mod annotation;
pub mod ban;
pub mod block;
pub mod brigadier;
pub mod build_info;
pub mod chat;
pub mod configuration;
pub mod connection;
pub mod datapack;
pub mod dialog;
pub mod enchantments;
pub mod entity;
pub mod internal;
pub mod inventory;
pub mod item;
pub mod math;
pub mod persistence;
pub mod potion;
pub mod raytracing;
mod scheduler;
pub mod scoreboard;
pub mod tag;
pub mod text;
pub mod threadedregions;
pub mod util;
pub mod world;

pub use build_info::ServerBuildInfo;
pub use internal::InternalApiBridge;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    namespace: String,
    value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidKey;

impl Key {
    pub fn parse(input: &str) -> Result<Self, InvalidKey> {
        let (namespace, value) = input.split_once(':').unwrap_or(("minecraft", input));
        fn valid(byte: u8) -> bool {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
        }
        if namespace.is_empty()
            || value.is_empty()
            || !namespace.bytes().all(valid)
            || !value.bytes().all(|byte| valid(byte) || byte == b'/')
        {
            return Err(InvalidKey);
        }
        Ok(Self {
            namespace: namespace.into(),
            value: value.into(),
        })
    }

    pub fn minecraft(value: &str) -> Result<Self, InvalidKey> {
        Self::parse(value).and_then(|key| {
            if key.namespace == "minecraft" {
                Ok(key)
            } else {
                Err(InvalidKey)
            }
        })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl fmt::Display for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.namespace, self.value)
    }
}

pub trait Keyed {
    fn key(&self) -> &Key;
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TriState {
    True,
    False,
    #[default]
    NotSet,
}

impl From<Option<bool>> for TriState {
    fn from(value: Option<bool>) -> Self {
        match value {
            Some(true) => Self::True,
            Some(false) => Self::False,
            None => Self::NotSet,
        }
    }
}

impl From<TriState> for Option<bool> {
    fn from(value: TriState) -> Self {
        match value {
            TriState::True => Some(true),
            TriState::False => Some(false),
            TriState::NotSet => None,
        }
    }
}

/// An absolute world position.
#[derive(Debug, Clone, PartialEq)]
pub struct Location<W = Key> {
    pub world: W,
    pub position: math::FinePosition,
    pub rotation: math::Rotation,
}

#[cfg(test)]
mod tests;
