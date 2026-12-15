#![forbid(unsafe_code)]

//! Paper runtime policies for Canvas 26.3, with owned packet and runtime data.

pub mod advancement;
pub mod antixray;
pub mod block;
pub mod bridge;
pub mod build_info;
pub mod connection;
pub mod console;
pub mod datapack;
pub mod dialog;
pub mod entity;
pub mod inventory;
pub mod logging;
pub mod network;
pub mod persistence;
pub mod potion;
pub mod profile;
mod profile_texture;
pub mod raytracing;
pub mod sanitizer;
pub mod tag;
pub mod util;
pub mod util_support;
pub mod world;

#[cfg(test)]
mod tests;

/// Resource identifier shared by registry, packet, and persistent data adapters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidKey;

impl Key {
    pub fn parse(value: &str) -> Result<Self, InvalidKey> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        fn common(c: u8) -> bool {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'.' | b'-')
        }
        if namespace.is_empty()
            || path.is_empty()
            || !namespace.bytes().all(common)
            || !path.bytes().all(|c| common(c) || c == b'/')
        {
            return Err(InvalidKey);
        }
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parts(&self) -> (&str, &str) {
        self.0.split_once(':').expect("validated key")
    }
}
