use super::{
    Key, RegistryError, RegistryKey, Result, Tag, TagKey, TagStore, TypedKey, check_registry,
};
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Registry storage in registration order.
pub struct Registry<T> {
    key: RegistryKey<T>,
    entries: Vec<(TypedKey<T>, T)>,
    index: BTreeMap<Key, usize>,
    copy_sources: BTreeMap<Key, T>,
    frozen: bool,
    composed: bool,
}

impl<T> Registry<T> {
    pub fn new(key: RegistryKey<T>) -> Self {
        Self {
            key,
            entries: Vec::new(),
            index: BTreeMap::new(),
            copy_sources: BTreeMap::new(),
            frozen: false,
            composed: false,
        }
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        &self.key
    }

    pub fn get(&self, key: &Key) -> Option<&T> {
        self.index.get(key).map(|&index| &self.entries[index].1)
    }

    pub fn get_typed(&self, key: &TypedKey<T>) -> Result<Option<&T>> {
        check_registry(self.key.key(), key.registry_key().key())?;
        Ok(self.get(key.key()))
    }

    /// Returns the address of an actual member of this registry.
    pub fn key_of(&self, value: &T) -> Option<&TypedKey<T>> {
        self.entries
            .iter()
            .find_map(|(key, member)| std::ptr::eq(value, member).then_some(key))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&TypedKey<T>, &T)> {
        self.entries.iter().map(|(key, value)| (key, value))
    }

    pub fn is_composed(&self) -> bool {
        self.composed
    }

    pub(super) fn mark_composed(&mut self) {
        self.composed = true;
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    pub fn get_tag(&self, tags: &TagStore, key: &TagKey<T>) -> Result<Tag<T>> {
        check_registry(self.key.key(), key.registry_key().key())?;
        tags.get(key)
    }

    pub fn register(&mut self, key: TypedKey<T>, value: T) -> Result<()> {
        self.validate_write(&key)?;
        self.index.insert(key.key().clone(), self.entries.len());
        self.entries.push((key, value));
        Ok(())
    }

    /// Makes an unloaded data-pack entry available to builder factories.
    pub fn stage_copy_source(&mut self, key: TypedKey<T>, value: T) -> Result<()> {
        self.validate_write(&key)?;
        if self.copy_sources.contains_key(key.key()) {
            return Err(RegistryError::DuplicateEntry(key.key().clone()));
        }
        self.copy_sources.insert(key.key().clone(), value);
        Ok(())
    }

    pub fn freeze(&mut self, tags: &mut TagStore) -> Result<()> {
        self.ensure_open()?;
        tags.freeze(self)?;
        self.copy_sources.clear();
        self.frozen = true;
        Ok(())
    }

    pub(super) fn ensure_open(&self) -> Result<()> {
        if self.frozen {
            Err(RegistryError::Frozen(self.key.key().clone()))
        } else {
            Ok(())
        }
    }

    pub(super) fn validate_write(&self, key: &TypedKey<T>) -> Result<()> {
        self.ensure_open()?;
        check_registry(self.key.key(), key.registry_key().key())?;
        if self.index.contains_key(key.key()) {
            return Err(RegistryError::DuplicateEntry(key.key().clone()));
        }
        Ok(())
    }

    pub(super) fn copy_source(&self, key: &TypedKey<T>) -> Result<&T> {
        check_registry(self.key.key(), key.registry_key().key())?;
        self.get(key.key())
            .or_else(|| self.copy_sources.get(key.key()))
            .ok_or_else(|| RegistryError::MissingEntry(key.key().clone()))
    }

    pub(super) fn rollback(&mut self, len: usize) {
        for (key, _) in self.entries.drain(len..) {
            self.index.remove(key.key());
        }
    }
}

/// Owned, type-checked registry access. Declared registries may be unavailable
/// until the host publishes their storage.
#[derive(Default)]
pub struct RegistryAccess {
    registries: BTreeMap<Key, Option<Box<dyn Any + Send + Sync>>>,
}

static SERVER_ACCESS: OnceLock<RegistryAccess> = OnceLock::new();

impl RegistryAccess {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn install_server_access(access: Self) -> Result<()> {
        SERVER_ACCESS
            .set(access)
            .map_err(|_| RegistryError::AccessAlreadyInstalled)
    }

    pub fn server_access() -> Result<&'static Self> {
        SERVER_ACCESS.get().ok_or(RegistryError::AccessNotInstalled)
    }

    pub fn declare<T>(&mut self, key: &RegistryKey<T>) -> Result<()> {
        use std::collections::btree_map::Entry;
        match self.registries.entry(key.key().clone()) {
            Entry::Vacant(slot) => {
                slot.insert(None);
                Ok(())
            }
            Entry::Occupied(_) => Err(RegistryError::DuplicateRegistry(key.key().clone())),
        }
    }

    pub fn publish<T: Send + Sync + 'static>(&mut self, registry: Registry<T>) -> Result<()> {
        let key = registry.registry_key().key().clone();
        let slot = self.registries.entry(key.clone()).or_default();
        if slot.is_some() {
            return Err(RegistryError::DuplicateRegistry(key));
        }
        *slot = Some(Box::new(registry));
        Ok(())
    }

    pub fn get_registry<T: 'static>(&self, key: &RegistryKey<T>) -> Result<&Registry<T>> {
        self.registries
            .get(key.key())
            .ok_or_else(|| RegistryError::UnknownRegistry(key.key().clone()))?
            .as_ref()
            .ok_or_else(|| RegistryError::UnavailableRegistry(key.key().clone()))?
            .downcast_ref()
            .ok_or_else(|| RegistryError::RegistryTypeMismatch(key.key().clone()))
    }

    /// Legacy lookup by value type, for hosts with a single registry of that type.
    pub fn get_registry_by_type<T: 'static>(&self) -> Option<&Registry<T>> {
        let mut matches = self
            .registries
            .values()
            .filter_map(|entry| entry.as_ref()?.downcast_ref());
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }
}

/// Legacy late lookup tied to a particular registry instance.
pub struct Reference<'a, T> {
    registry: &'a Registry<T>,
    key: TypedKey<T>,
}

impl<'a, T> Reference<'a, T> {
    pub fn new(registry: &'a Registry<T>, key: TypedKey<T>) -> Result<Self> {
        check_registry(registry.registry_key().key(), key.registry_key().key())?;
        Ok(Self { registry, key })
    }

    pub fn key(&self) -> &TypedKey<T> {
        &self.key
    }

    pub fn value_or_none(&self) -> Option<&'a T> {
        self.registry.get(self.key.key())
    }

    pub fn value(&self) -> Result<&'a T> {
        self.value_or_none()
            .ok_or_else(|| RegistryError::MissingEntry(self.key.key().clone()))
    }
}
