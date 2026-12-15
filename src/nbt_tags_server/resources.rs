//! Resource identifiers, typed keys, and key-dependent values.

use std::{borrow::Cow, fmt, marker::PhantomData};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Identifier(Cow<'static, str>);

impl Identifier {
    pub(crate) const fn vanilla(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }

    pub fn parse(id: &str) -> Option<Self> {
        let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        fn common(byte: u8) -> bool {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
        }
        (namespace != ".."
            && namespace.len().saturating_add(path.len()).saturating_add(1) <= 21_845
            && namespace.bytes().all(common)
            && path.bytes().all(|b| common(b) || b == b'/'))
        .then(|| Self(Cow::Owned(format!("{namespace}:{path}"))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ResourceKey<T> {
    pub registry: Identifier,
    pub location: Identifier,
    marker: PhantomData<fn() -> T>,
}

impl<T> ResourceKey<T> {
    pub const fn new(registry: Identifier, location: Identifier) -> Self {
        Self {
            registry,
            location,
            marker: PhantomData,
        }
    }
}

pub trait DependantName<T, V> {
    fn get(&self, id: &ResourceKey<T>) -> V;
}

impl<T, V, F: Fn(&ResourceKey<T>) -> V> DependantName<T, V> for F {
    fn get(&self, id: &ResourceKey<T>) -> V {
        self(id)
    }
}

pub fn fixed<T, V: Clone>(value: V) -> impl DependantName<T, V> {
    move |_: &ResourceKey<T>| value.clone()
}
