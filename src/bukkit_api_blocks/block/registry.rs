use std::{borrow::Cow, collections::BTreeMap, fmt, str::FromStr};

use super::super::material::Material;
use super::{BlockData, WorldId};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NamespacedKey(Cow<'static, str>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidKey;

impl fmt::Display for InvalidKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid namespaced key")
    }
}
impl std::error::Error for InvalidKey {}

impl NamespacedKey {
    pub(super) const fn minecraft(value: &'static str) -> Self {
        Self(Cow::Borrowed(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub(super) fn legacy_enum_name(&self) -> Cow<'_, str> {
        if self.namespace() == "minecraft" {
            Cow::Owned(self.value().to_ascii_uppercase())
        } else {
            Cow::Borrowed(self.as_str())
        }
    }
    pub fn namespace(&self) -> &str {
        self.0
            .split_once(':')
            .map_or("minecraft", |(namespace, _)| namespace)
    }
    pub fn value(&self) -> &str {
        self.0.split_once(':').map_or(&self.0, |(_, value)| value)
    }
}

impl fmt::Display for NamespacedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for NamespacedKey {
    type Err = InvalidKey;
    fn from_str(input: &str) -> Result<Self, InvalidKey> {
        let (namespace, value) = input.split_once(':').unwrap_or(("minecraft", input));
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        let allowed =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte);
        if namespace.len() + 1 + value.len() > i16::MAX as usize
            || value.is_empty()
            || !namespace.bytes().all(allowed)
            || !value.bytes().all(|byte| allowed(byte) || byte == b'/')
        {
            return Err(InvalidKey);
        }
        Ok(Self(Cow::Owned(format!("{namespace}:{value}"))))
    }
}

pub trait Keyed {
    fn key(&self) -> &NamespacedKey;
}

/// A host may install datapack entries alongside the built-in keys.
#[derive(Clone, Debug)]
pub struct Registry<T> {
    indices: BTreeMap<NamespacedKey, usize>,
    entries: Vec<T>,
}
impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self {
            indices: BTreeMap::new(),
            entries: Vec::new(),
        }
    }
}
impl<T: Keyed> Registry<T> {
    pub fn insert(&mut self, value: T) -> Option<T> {
        use std::collections::btree_map::Entry;
        match self.indices.entry(value.key().clone()) {
            Entry::Occupied(entry) => {
                Some(std::mem::replace(&mut self.entries[*entry.get()], value))
            }
            Entry::Vacant(entry) => {
                entry.insert(self.entries.len());
                self.entries.push(value);
                None
            }
        }
    }
    pub fn get(&self, key: &NamespacedKey) -> Option<&T> {
        self.entries.get(self.ordinal(key)?)
    }
    pub fn ordinal(&self, key: &NamespacedKey) -> Option<usize> {
        self.indices.get(key).copied()
    }

    /// Iterate in registration order.
    pub fn values(&self) -> impl ExactSizeIterator<Item = &T> {
        self.entries.iter()
    }
}
impl<T: Keyed> FromIterator<T> for Registry<T> {
    fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
        let mut registry = Self::default();
        for value in values {
            registry.insert(value);
        }
        registry
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Biome(NamespacedKey);
impl Keyed for Biome {
    fn key(&self) -> &NamespacedKey {
        &self.0
    }
}
impl Biome {
    pub fn new(key: NamespacedKey) -> Self {
        Self(key)
    }
    pub fn name(&self) -> Cow<'_, str> {
        self.0.legacy_enum_name()
    }
    pub fn registry_key(&self) -> Option<&NamespacedKey> {
        (self != &Self::CUSTOM).then_some(&self.0)
    }
    pub fn translation_key(&self) -> String {
        format!("biome.minecraft.{}", self.0.value())
    }
    pub fn value_of(name: &str, registry: &Registry<Self>) -> Option<Self> {
        if name == "CUSTOM" {
            return Some(Self::CUSTOM);
        }
        registry
            .get(&name.to_ascii_lowercase().parse().ok()?)
            .cloned()
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BlockType(NamespacedKey);
impl Keyed for BlockType {
    fn key(&self) -> &NamespacedKey {
        &self.0
    }
}
impl BlockType {
    pub fn new(key: NamespacedKey) -> Self {
        Self(key)
    }
}

/// Registry-backed properties and block-data factories for a specific block type.
pub trait BlockTypeDefinition: Keyed {
    fn item_type(&self) -> Option<&NamespacedKey>;
    fn has_item_type(&self) -> bool {
        self.item_type().is_some()
    }
    fn create_block_data(&self) -> BlockData;
    fn create_block_data_states(&self) -> Vec<BlockData>;
    fn parse_block_data(&self, properties: &str) -> Result<BlockData, BlockDataError>;
    fn is_solid(&self) -> bool;
    fn is_flammable(&self) -> bool;
    fn is_burnable(&self) -> bool;
    fn is_occluding(&self) -> bool;
    fn has_gravity(&self) -> bool;
    fn is_interactable(&self) -> bool;
    fn hardness(&self) -> f32;
    fn blast_resistance(&self) -> f32;
    fn slipperiness(&self) -> f32;
    fn is_air(&self) -> bool;
    fn is_enabled_by_feature(&self, world: WorldId) -> bool;
    fn required_features(&self) -> &std::collections::BTreeSet<NamespacedKey>;
    fn as_material(&self) -> Option<Material>;
    fn translation_key(&self) -> &str;
    fn has_collision(&self) -> bool;
    fn instrument(&self) -> &NamespacedKey;
}

/// A block type whose block-data subtype is known to the host at compile time.
pub trait TypedBlockType<D>: BlockTypeDefinition {
    fn create_typed_block_data(&self) -> D;
    fn create_typed_block_data_states(&self) -> Vec<D>;
    fn parse_typed_block_data(&self, properties: &str) -> Result<D, BlockDataError>;
    fn configure_block_data(&self, configure: impl FnOnce(&mut D)) -> D {
        let mut data = self.create_typed_block_data();
        configure(&mut data);
        data
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockDataError(pub String);
impl fmt::Display for BlockDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for BlockDataError {}

include!("registry_catalog.rs");
