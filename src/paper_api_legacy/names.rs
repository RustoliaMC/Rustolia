//! Bukkit resource keys and the earlier hash-prefixed Paper tag names.

use std::{borrow::Cow, fmt, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    Namespace,
    Value,
    Length,
}

pub trait Namespaced {
    fn namespace(&self) -> &str;
    fn key(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamespacedKey {
    namespace: Cow<'static, str>,
    key: Cow<'static, str>,
}

const fn valid(value: &str, allow_slash: bool) -> bool {
    if value.is_empty() {
        return false;
    }
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if !matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.')
            && !(allow_slash && byte == b'/')
        {
            return false;
        }
        index += 1;
    }
    true
}

const fn validate(namespace: &str, key: &str, limit: usize) -> Result<(), KeyError> {
    if !valid(namespace, false) {
        return Err(KeyError::Namespace);
    }
    if !valid(key, true) {
        return Err(KeyError::Value);
    }
    if namespace.len().saturating_add(key.len()).saturating_add(1) > limit {
        return Err(KeyError::Length);
    }
    Ok(())
}

impl NamespacedKey {
    pub fn new(namespace: &str, key: &str) -> Result<Self, KeyError> {
        validate(namespace, key, i16::MAX as usize)?;
        Ok(Self {
            namespace: Cow::Owned(namespace.to_owned()),
            key: Cow::Owned(key.to_owned()),
        })
    }

    pub(crate) const fn literal(namespace: &'static str, key: &'static str) -> Self {
        assert!(validate(namespace, key, i16::MAX as usize).is_ok());
        Self {
            namespace: Cow::Borrowed(namespace),
            key: Cow::Borrowed(key),
        }
    }
}

impl Namespaced for NamespacedKey {
    fn namespace(&self) -> &str {
        &self.namespace
    }
    fn key(&self) -> &str {
        &self.key
    }
}

impl FromStr for NamespacedKey {
    type Err = KeyError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (namespace, key) = value.split_once(':').unwrap_or(("minecraft", value));
        Self::new(
            if namespace.is_empty() {
                "minecraft"
            } else {
                namespace
            },
            key,
        )
    }
}

impl fmt::Display for NamespacedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NamespacedTag(NamespacedKey);

impl NamespacedTag {
    pub const MINECRAFT: &str = "minecraft";
    pub const BUKKIT: &str = "bukkit";

    pub fn new(namespace: &str, key: &str) -> Result<Self, KeyError> {
        // The legacy length includes both the colon and the leading hash.
        validate(namespace, key, 254)?;
        NamespacedKey::new(namespace, key).map(Self)
    }

    pub fn minecraft(key: &str) -> Result<Self, KeyError> {
        Self::new(Self::MINECRAFT, key)
    }

    pub fn for_plugin(plugin: &str, key: &str) -> Result<Self, KeyError> {
        Self::new(&plugin.to_lowercase(), &key.to_lowercase())
    }

    pub fn from_random_id(bytes: super::Uuid) -> Self {
        Self(NamespacedKey {
            namespace: Cow::Borrowed(Self::BUKKIT),
            key: Cow::Owned(uuid_string(bytes)),
        })
    }
}

pub(crate) fn uuid_string(bytes: super::Uuid) -> String {
    use std::fmt::Write;
    let mut key = String::with_capacity(36);
    for (index, byte) in bytes.into_iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            key.push('-');
        }
        let _ = write!(key, "{byte:02x}");
    }
    key
}

impl Namespaced for NamespacedTag {
    fn namespace(&self) -> &str {
        self.0.namespace()
    }
    fn key(&self) -> &str {
        self.0.key()
    }
}

impl fmt::Display for NamespacedTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}
