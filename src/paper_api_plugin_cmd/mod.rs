//! Paper 26.3 plugin, command and item data component API contracts.
//!
//! Server operations enter through explicit host traits. This module can also be
//! compiled directly as a library or test crate.

#![forbid(unsafe_code)]

pub mod command;
pub mod datacomponent;
pub mod plugin;

use std::fmt;

/// A Minecraft resource location.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Key(String);

impl Key {
    pub fn parse(value: &str) -> Result<Self, InvalidKey> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        let base =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte);
        if namespace.is_empty()
            || path.is_empty()
            || !namespace.bytes().all(base)
            || !path.bytes().all(|byte| base(byte) || byte == b'/')
        {
            return Err(InvalidKey(value.into()));
        }
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn minecraft(path: &str) -> Self {
        Self(format!("minecraft:{path}"))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidKey(pub String);

impl fmt::Display for InvalidKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid resource location {:?}", self.0)
    }
}

impl std::error::Error for InvalidKey {}

/// A recursively styled text value. The host can supply its native color, font,
/// translation and interaction representation through the style adapter.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Component {
    pub text: String,
    pub style: std::collections::BTreeMap<String, String>,
    pub children: Vec<Self>,
}

impl From<&str> for Component {
    fn from(text: &str) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub world: Key,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

#[cfg(test)]
mod tests;
