#![forbid(unsafe_code)]
//! Standalone CraftBukkit projections for Canvas 0cb80d2c and Paper 1f0289c0.
//! Server-facing operations accept host handles or callbacks.

pub mod advancement;
pub mod attribute;
pub mod ban;
pub mod bootstrap;
pub mod boss;
pub mod command;
pub mod configuration;
pub mod conversations;
pub mod damage;
pub mod enchantments;
pub mod event;
pub mod map;
pub mod metadata;
pub mod packs;
pub mod persistence;
pub mod potion;
pub mod profile;
pub mod root;
pub mod spawner;
pub mod strip_ansi;
pub mod structure;
pub mod tag;

use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidKey;

impl Key {
    pub fn new(namespace: &str, path: &str) -> Result<Self, InvalidKey> {
        fn plain(byte: u8) -> bool {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        }
        if namespace.is_empty()
            || path.is_empty()
            || !namespace.bytes().all(plain)
            || !path.bytes().all(|b| plain(b) || b == b'/')
        {
            return Err(InvalidKey);
        }
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parts(&self) -> (&str, &str) {
        self.0.split_once(':').expect("validated namespaced key")
    }
}

impl FromStr for Key {
    type Err = InvalidKey;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        Self::new(namespace, path)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub type Uuid = u128;

#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub world: Option<Uuid>,
    pub position: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStack {
    pub item: Key,
    pub count: u32,
    pub components: persistence::Compound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockState {
    pub material: Key,
    pub properties: std::collections::BTreeMap<String, String>,
    pub legacy_data: u8,
}

#[derive(Debug)]
pub struct Holder<T> {
    pub key: Key,
    pub value: std::sync::Arc<T>,
}

impl<T> Clone for Holder<T> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            value: self.value.clone(),
        }
    }
}
