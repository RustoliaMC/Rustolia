use super::{CraftItemFactory, CraftMetaItem, InventoryError, InventoryResult, MetaKind};
use std::collections::BTreeMap;

/// A modern material key. The built-in table describes the pinned item registry.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Material(String);

include!("material_table.rs");

impl Material {
    pub fn new(key: impl AsRef<str>) -> InventoryResult<Self> {
        let key = key.as_ref();
        let (namespace, path) = key.split_once(':').unwrap_or(("minecraft", key));
        let valid =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte);
        if namespace.is_empty()
            || path.is_empty()
            || !namespace.bytes().all(valid)
            || !path.bytes().all(|byte| valid(byte) || byte == b'/')
        {
            return Err(InventoryError::InvalidMaterial);
        }
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub fn air() -> Self {
        Self("minecraft:air".into())
    }

    pub fn key(&self) -> &str {
        &self.0
    }

    pub fn is_air(&self) -> bool {
        matches!(
            self.key(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }

    pub fn is_item(&self) -> bool {
        self.definition().is_some()
    }

    pub fn default_max_stack_size(&self) -> u32 {
        self.definition().map_or(64, |(_, maximum)| maximum)
    }

    pub(super) fn definition(&self) -> Option<(MetaKind, u32)> {
        let key = self.key().strip_prefix("minecraft:")?;
        let index = MATERIALS.binary_search_by_key(&key, |entry| entry.0).ok()?;
        let (_, kind, maximum) = MATERIALS[index];
        Some((kind, maximum))
    }
}

/// Owned component data. Float bits preserve exact payloads and avoid lossy conversions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComponentValue {
    Bool(bool),
    Int(i64),
    Float(u64),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<Self>),
    Map(BTreeMap<String, Self>),
    Stack(Box<CraftItemStack>),
}

impl ComponentValue {
    pub fn float(value: f64) -> Self {
        Self::Float(value.to_bits())
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(bits) => Some(f64::from_bits(*bits)),
            _ => None,
        }
    }
}

impl From<String> for ComponentValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for ComponentValue {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

impl From<i32> for ComponentValue {
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<bool> for ComponentValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComponentChange {
    Set(ComponentValue),
    Remove,
}

pub type ComponentPatch = BTreeMap<String, ComponentChange>;

pub(super) fn component_key(key: &str) -> String {
    if key.contains(':') {
        key.into()
    } else {
        format!("minecraft:{key}")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftItemStack {
    material: Material,
    amount: u32,
    patch: ComponentPatch,
}

impl Default for CraftItemStack {
    fn default() -> Self {
        Self {
            material: Material::air(),
            amount: 0,
            patch: ComponentPatch::new(),
        }
    }
}

impl CraftItemStack {
    pub fn new(material: Material, amount: i32) -> Self {
        if material.is_air() || !material.is_item() || amount <= 0 {
            return Self::default();
        }
        Self {
            material,
            amount: amount as u32,
            patch: ComponentPatch::new(),
        }
    }

    pub fn from_patch(material: Material, amount: i32, patch: ComponentPatch) -> Self {
        let mut stack = Self::new(material, amount);
        if !stack.is_empty() {
            stack.patch = patch
                .into_iter()
                .map(|(key, change)| (component_key(&key), change))
                .collect();
        }
        stack
    }

    pub fn material(&self) -> &Material {
        &self.material
    }

    pub fn amount(&self) -> u32 {
        self.amount
    }

    pub fn set_amount(&mut self, amount: i32) {
        if amount <= 0 || self.is_empty() {
            *self = Self::default();
        } else {
            self.amount = amount as u32;
        }
    }

    pub fn set_material(&mut self, material: Material) {
        if self.material == material {
            return;
        }
        let meta = self.item_meta();
        *self = Self::new(material, self.amount.max(1) as i32);
        if let Some(converted) =
            meta.and_then(|meta| CraftItemFactory.as_meta_for(&meta, self.material()))
        {
            self.patch = converted.into_patch();
        }
    }

    pub fn patch(&self) -> &ComponentPatch {
        &self.patch
    }

    pub fn component(&self, key: &str) -> Option<&ComponentValue> {
        match self.patch.get(&component_key(key)) {
            Some(ComponentChange::Set(value)) => Some(value),
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.amount == 0
    }

    pub fn is_similar(&self, other: &Self) -> bool {
        self.material == other.material && self.patch == other.patch
    }

    pub fn max_stack_size(&self) -> u32 {
        match self.component("max_stack_size") {
            Some(ComponentValue::Int(value)) if (1..=99).contains(value) => *value as u32,
            _ => self.material.default_max_stack_size(),
        }
    }

    pub fn item_meta(&self) -> Option<CraftMetaItem> {
        CraftItemFactory.snapshot(self)
    }

    pub fn has_item_meta(&self) -> bool {
        !self.patch.is_empty()
    }

    pub fn set_item_meta(&mut self, meta: Option<&CraftMetaItem>) -> InventoryResult<()> {
        if self.is_empty() {
            return Err(InventoryError::InapplicableMeta);
        }
        if let Some(meta) = meta.filter(|meta| !meta.is_empty()) {
            if !CraftItemFactory.is_applicable(Some(meta), &self.material) {
                return Err(InventoryError::InapplicableMeta);
            }
            if let Some(converted) = CraftItemFactory.as_meta_for(meta, &self.material)
                && !converted.is_empty()
            {
                self.patch = converted.into_patch();
            }
        } else {
            self.patch.clear();
        }
        Ok(())
    }

    pub(super) fn with_amount(&self, amount: u32) -> Self {
        let mut stack = self.clone();
        stack.set_amount(amount as i32);
        stack
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftItemType(pub Material);

impl CraftItemType {
    pub fn create_stack(&self, amount: i32) -> CraftItemStack {
        CraftItemStack::new(self.0.clone(), amount)
    }

    pub fn meta_kind(&self) -> Option<MetaKind> {
        self.0
            .definition()
            .and_then(|(kind, _)| (!self.0.is_air()).then_some(kind))
    }
}
