use super::{RegistryError, Result, TagKey};
use std::{borrow::Cow, fmt, marker::PhantomData, str::FromStr};

/// An Adventure-style namespaced identifier. The default namespace is Minecraft.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Key {
    namespace: Cow<'static, str>,
    value: Cow<'static, str>,
}

impl Key {
    pub fn new(namespace: &str, value: &str) -> Result<Self> {
        fn common(c: u8) -> bool {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.')
        }

        if namespace == ".."
            || !namespace.bytes().all(common)
            || !value.bytes().all(|c| common(c) || c == b'/')
        {
            return Err(RegistryError::InvalidKey(format!("{namespace}:{value}")));
        }
        Ok(Self {
            namespace: Cow::Owned(namespace.to_owned()),
            value: Cow::Owned(value.to_owned()),
        })
    }

    // Only used for checked-in constants generated from the upstream catalog.
    pub(super) const fn literal(namespace: &'static str, value: &'static str) -> Self {
        Self {
            namespace: Cow::Borrowed(namespace),
            value: Cow::Borrowed(value),
        }
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

impl FromStr for Key {
    type Err = RegistryError;

    fn from_str(input: &str) -> Result<Self> {
        let (namespace, value) = match input.split_once(':') {
            Some(("", value)) => ("minecraft", value),
            Some(parts) => parts,
            None => ("minecraft", input),
        };
        Self::new(namespace, value).map_err(|_| RegistryError::InvalidKey(input.to_owned()))
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.value
            .cmp(&other.value)
            .then_with(|| self.namespace.cmp(&other.namespace))
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace(), self.value())
    }
}

pub struct RegistryKey<T> {
    key: Key,
    marker: PhantomData<fn() -> T>,
}

impl<T> RegistryKey<T> {
    pub const fn new(key: Key) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn typed_key(&self, key: Key) -> TypedKey<T> {
        TypedKey::new(self.clone(), key)
    }

    pub fn parse_key(&self, key: &str) -> Result<TypedKey<T>> {
        Ok(self.typed_key(key.parse()?))
    }

    pub fn tag_key(&self, key: Key) -> TagKey<T> {
        TagKey::new(self.clone(), key)
    }

    pub fn parse_tag(&self, key: &str) -> Result<TagKey<T>> {
        Ok(self.tag_key(key.parse()?))
    }
}

impl<T> Clone for RegistryKey<T> {
    fn clone(&self) -> Self {
        Self::new(self.key.clone())
    }
}

impl<T> PartialEq for RegistryKey<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<T> Eq for RegistryKey<T> {}

impl<T> std::hash::Hash for RegistryKey<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}

impl<T> fmt::Debug for RegistryKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RegistryKey").field(self.key()).finish()
    }
}

impl<T> fmt::Display for RegistryKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.key(), f)
    }
}

/// An entry address, including the identity of its registry.
pub struct TypedKey<T> {
    registry: RegistryKey<T>,
    key: Key,
}

impl<T> TypedKey<T> {
    pub const fn new(registry: RegistryKey<T>, key: Key) -> Self {
        Self { registry, key }
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        &self.registry
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn namespace(&self) -> &str {
        self.key.namespace()
    }

    pub fn value(&self) -> &str {
        self.key.value()
    }

    pub fn as_string(&self) -> String {
        self.key.to_string()
    }
}

impl<T> Clone for TypedKey<T> {
    fn clone(&self) -> Self {
        Self::new(self.registry.clone(), self.key.clone())
    }
}

impl<T> PartialEq for TypedKey<T> {
    fn eq(&self, other: &Self) -> bool {
        self.registry == other.registry && self.key == other.key
    }
}

impl<T> Eq for TypedKey<T> {}

impl<T> std::hash::Hash for TypedKey<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.registry.hash(state);
        self.key.hash(state);
    }
}

impl<T> fmt::Debug for TypedKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypedKey")
            .field("registry", &self.registry)
            .field("key", &self.key)
            .finish()
    }
}

impl<T> fmt::Display for TypedKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.key(), f)
    }
}

include!("registry_keys.rs");
