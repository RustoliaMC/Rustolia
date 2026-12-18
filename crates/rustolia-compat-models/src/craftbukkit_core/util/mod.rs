mod adapters;
mod chat;
mod collections;
mod serialization;

pub use super::legacy::CraftMagicNumbers;
pub use super::legacy::{Commodore, CraftLegacy};
pub use adapters::*;
pub use chat::*;
pub use collections::*;
pub use serialization::*;

use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CraftNamespacedKey {
    namespace: String,
    key: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyError {
    Namespace,
    Path,
    Length,
}

impl CraftNamespacedKey {
    pub fn new(namespace: &str, key: &str) -> Result<Self, KeyError> {
        if namespace.is_empty() || !namespace.bytes().all(valid_key_char) {
            return Err(KeyError::Namespace);
        }
        if !key.bytes().all(|byte| valid_key_char(byte) || byte == b'/') {
            return Err(KeyError::Path);
        }
        if namespace.len().saturating_add(key.len()) >= i16::MAX as usize {
            return Err(KeyError::Length);
        }
        Ok(Self {
            namespace: namespace.into(),
            key: key.into(),
        })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn to_resource_key(&self, registry: Self) -> ResourceKey {
        ResourceKey {
            registry,
            identifier: self.clone(),
        }
    }
}

fn valid_key_char(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-.".contains(&byte)
}

impl FromStr for CraftNamespacedKey {
    type Err = KeyError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (namespace, key) = value.split_once(':').unwrap_or(("minecraft", value));
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        if namespace == ".." {
            return Err(KeyError::Namespace);
        }
        // Identifier validates the conservative maximum UTF-8 byte count before conversion.
        if namespace.len().saturating_add(key.len()).saturating_add(1) > 21_845 {
            return Err(KeyError::Length);
        }
        Self::new(namespace, key)
    }
}

impl fmt::Display for CraftNamespacedKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.namespace, self.key)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceKey {
    pub registry: CraftNamespacedKey,
    pub identifier: CraftNamespacedKey,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_parsing_has_distinct_namespace_and_path_rules() {
        assert_eq!(
            ":world/farm"
                .parse::<CraftNamespacedKey>()
                .unwrap()
                .to_string(),
            "minecraft:world/farm"
        );
        assert_eq!(
            "test:a:b".parse::<CraftNamespacedKey>(),
            Err(KeyError::Path)
        );
        assert_eq!(
            "Test:path".parse::<CraftNamespacedKey>(),
            Err(KeyError::Namespace)
        );
        assert_eq!("test:".parse::<CraftNamespacedKey>().unwrap().key(), "");
        assert_eq!(
            "..:a".parse::<CraftNamespacedKey>(),
            Err(KeyError::Namespace)
        );
        assert!(
            format!("a:{}", "x".repeat(21_843))
                .parse::<CraftNamespacedKey>()
                .is_ok()
        );
        assert_eq!(
            format!("a:{}", "x".repeat(21_844)).parse::<CraftNamespacedKey>(),
            Err(KeyError::Length)
        );
        assert_eq!(
            CraftNamespacedKey::new("a", &"x".repeat(32766)),
            Err(KeyError::Length)
        );
    }
}
