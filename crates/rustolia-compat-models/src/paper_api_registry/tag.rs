//! Registry tag addresses and shared bindings for data-pack tags.

use super::{Key, Registry, RegistryError, RegistryKey, Result, TypedKey, check_registry};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{Arc, OnceLock},
};

pub struct TagKey<T>(TypedKey<T>);

impl<T> TagKey<T> {
    pub const fn new(registry: RegistryKey<T>, key: Key) -> Self {
        Self(TypedKey::new(registry, key))
    }

    pub fn key(&self) -> &Key {
        self.0.key()
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        self.0.registry_key()
    }
}

impl<T> Clone for TagKey<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> PartialEq for TagKey<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T> Eq for TagKey<T> {}

impl<T> std::hash::Hash for TagKey<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl<T> fmt::Debug for TagKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TagKey").field(&self.0).finish()
    }
}

impl<T> fmt::Display for TagKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{} (in {})", self.key(), self.registry_key())
    }
}

type Binding = Arc<OnceLock<Vec<Key>>>;

/// A named set. A handle obtained during bootstrap observes its later binding.
pub struct Tag<T> {
    key: TagKey<T>,
    binding: Binding,
}

impl<T> Tag<T> {
    pub fn tag_key(&self) -> &TagKey<T> {
        &self.key
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        self.key.registry_key()
    }

    pub fn values(&self) -> Result<impl ExactSizeIterator<Item = TypedKey<T>> + '_> {
        let values = self
            .binding
            .get()
            .ok_or_else(|| RegistryError::MissingTag(self.key.key().clone()))?;
        Ok(values
            .iter()
            .map(|key| self.key.registry_key().typed_key(key.clone())))
    }

    pub fn contains(&self, key: &TypedKey<T>) -> Result<bool> {
        Ok(self.values()?.any(|member| &member == key))
    }

    pub fn size(&self) -> Result<usize> {
        Ok(self.values()?.len())
    }

    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.size()? == 0)
    }

    pub fn resolve<'a>(&self, registry: &'a Registry<T>) -> Result<Vec<&'a T>> {
        check_registry(self.key.registry_key().key(), registry.registry_key().key())?;
        self.values()?
            .map(|key| {
                registry
                    .get(key.key())
                    .ok_or_else(|| RegistryError::MissingEntry(key.key().clone()))
            })
            .collect()
    }
}

impl<T> Clone for Tag<T> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            binding: self.binding.clone(),
        }
    }
}

impl<T> fmt::Debug for Tag<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tag").field(&self.key).finish()
    }
}

impl<T> PartialEq for Tag<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && Arc::ptr_eq(&self.binding, &other.binding)
    }
}

impl<T> Eq for Tag<T> {}

/// Tag bindings scoped to a registry bootstrap. Events may require tags in
/// other registries, so the host shares a store across those registries.
#[derive(Default)]
pub struct TagStore {
    bindings: BTreeMap<(Key, Key), Binding>,
    frozen: BTreeSet<Key>,
}

impl TagStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_create<T>(&mut self, key: TagKey<T>) -> Result<Tag<T>> {
        if self.frozen.contains(key.registry_key().key()) {
            return self.get(&key);
        }
        let binding = self
            .bindings
            .entry((key.registry_key().key().clone(), key.key().clone()))
            .or_default()
            .clone();
        Ok(Tag { key, binding })
    }

    pub fn get<T>(&self, key: &TagKey<T>) -> Result<Tag<T>> {
        let binding = self
            .bindings
            .get(&(key.registry_key().key().clone(), key.key().clone()))
            .filter(|binding| binding.get().is_some())
            .ok_or_else(|| RegistryError::MissingTag(key.key().clone()))?;
        Ok(Tag {
            key: key.clone(),
            binding: binding.clone(),
        })
    }

    pub fn bind<T>(
        &mut self,
        key: TagKey<T>,
        values: impl IntoIterator<Item = TypedKey<T>>,
    ) -> Result<Tag<T>> {
        if self.frozen.contains(key.registry_key().key()) {
            return Err(RegistryError::Frozen(key.registry_key().key().clone()));
        }
        let values = values
            .into_iter()
            .map(|member| {
                check_registry(key.registry_key().key(), member.registry_key().key())?;
                Ok(member.key().clone())
            })
            .collect::<Result<Vec<_>>>()?;
        let tag = self.get_or_create(key)?;
        tag.binding
            .set(values)
            .map_err(|_| RegistryError::TagAlreadyBound(tag.key.key().clone()))?;
        Ok(tag)
    }

    pub fn validate<T>(&self, registry: &Registry<T>) -> Result<()> {
        for ((owner, tag), binding) in &self.bindings {
            if owner != registry.registry_key().key() {
                continue;
            }
            let members = binding
                .get()
                .ok_or_else(|| RegistryError::MissingTag(tag.clone()))?;
            for member in members {
                if registry.get(member).is_none() {
                    return Err(RegistryError::MissingEntry(member.clone()));
                }
            }
        }
        Ok(())
    }

    pub(super) fn freeze<T>(&mut self, registry: &Registry<T>) -> Result<()> {
        self.validate(registry)?;
        self.frozen.insert(registry.registry_key().key().clone());
        Ok(())
    }

    pub(super) fn checkpoint(&self) -> Self {
        Self {
            bindings: self.bindings.clone(),
            frozen: self.frozen.clone(),
        }
    }
}
