use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NamespacedKey {
    namespace: String,
    value: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InvalidKey {
    Namespace,
    Value,
    TooLong,
}

impl fmt::Display for InvalidKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Namespace => "invalid key namespace",
            Self::Value => "invalid key value",
            Self::TooLong => "namespaced key exceeds 32767 characters",
        })
    }
}

impl std::error::Error for InvalidKey {}

impl NamespacedKey {
    pub const MINECRAFT: &str = "minecraft";
    pub const BUKKIT: &str = "bukkit";

    pub fn new(namespace: impl Into<String>, value: impl Into<String>) -> Result<Self, InvalidKey> {
        let namespace = namespace.into();
        let value = value.into();
        let valid =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte);
        if !namespace.bytes().all(valid) {
            return Err(InvalidKey::Namespace);
        }
        if !value.bytes().all(|byte| valid(byte) || byte == b'/') {
            return Err(InvalidKey::Value);
        }
        if namespace.len().saturating_add(value.len()) >= i16::MAX as usize {
            return Err(InvalidKey::TooLong);
        }
        Ok(Self { namespace, value })
    }

    pub fn minecraft(value: impl Into<String>) -> Result<Self, InvalidKey> {
        Self::new(Self::MINECRAFT, value)
    }

    pub fn plugin(namespace: &str, value: &str) -> Result<Self, InvalidKey> {
        Self::new(namespace, value.to_lowercase())
    }

    pub fn from_string(text: &str, default_namespace: Option<&str>) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let default_namespace = default_namespace.unwrap_or(Self::MINECRAFT);
        let (namespace, value) = text.split_once(':').unwrap_or((default_namespace, text));
        Self::new(
            if namespace.is_empty() {
                default_namespace
            } else {
                namespace
            },
            value,
        )
        .ok()
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl fmt::Display for NamespacedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.value)
    }
}

impl FromStr for NamespacedKey {
    type Err = InvalidKey;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.is_empty() {
            return Err(InvalidKey::Value);
        }
        let (namespace, value) = text.split_once(':').unwrap_or((Self::MINECRAFT, text));
        Self::new(
            if namespace.is_empty() {
                Self::MINECRAFT
            } else {
                namespace
            },
            value,
        )
    }
}

pub trait Keyed {
    fn key(&self) -> NamespacedKey;
}
