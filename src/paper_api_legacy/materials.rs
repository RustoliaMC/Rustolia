//! Legacy material set tags and the complete Paper 26.3 tag catalog.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::names::{NamespacedKey, uuid_string};

#[path = "material_recipes.rs"]
mod recipes;
pub use recipes::MaterialTags;

/// Bukkit enum name, for example `OAK_PLANKS` or `LEGACY_LOG`.
pub type Material = String;

type Predicate = Arc<dyn Fn(&str) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct MaterialSetTag {
    key: NamespacedKey,
    values: BTreeSet<Material>,
    predicates: Vec<Predicate>,
    locked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagError {
    Locked,
    MissingMaterial(String),
    MissingVanillaTag {
        registry: TagRegistry,
        key: NamespacedKey,
    },
    Size {
        expected: usize,
        actual: usize,
    },
}

impl MaterialSetTag {
    pub fn new(key: NamespacedKey, values: impl IntoIterator<Item = Material>) -> Self {
        Self::with_predicates(
            key,
            values,
            vec![Arc::new(|name| !name.starts_with("LEGACY_"))],
        )
    }

    pub fn anonymous(id: super::Uuid, values: impl IntoIterator<Item = Material>) -> Self {
        let key =
            NamespacedKey::new("bukkit", &uuid_string(id)).expect("UUID strings are valid keys");
        Self::new(key, values)
    }

    pub fn from_filter<'a>(
        key: NamespacedKey,
        universe: impl IntoIterator<Item = &'a str>,
        filter: impl Fn(&str) -> bool,
    ) -> Self {
        Self::new(
            key,
            universe
                .into_iter()
                .filter(|name| filter(name))
                .map(str::to_owned),
        )
    }

    pub fn with_predicates(
        key: NamespacedKey,
        values: impl IntoIterator<Item = Material>,
        predicates: Vec<Predicate>,
    ) -> Self {
        Self {
            key,
            values: values.into_iter().collect(),
            predicates,
            locked: false,
        }
    }

    pub fn key(&self) -> &NamespacedKey {
        &self.key
    }
    pub fn values(&self) -> &BTreeSet<Material> {
        &self.values
    }
    pub fn is_tagged(&self, value: &str) -> bool {
        self.values.contains(value)
    }
    pub fn is_locked(&self) -> bool {
        self.locked
    }
    pub fn lock(&mut self) -> &mut Self {
        self.locked = true;
        self
    }

    fn check_lock(&self) -> Result<(), TagError> {
        if self.locked {
            Err(TagError::Locked)
        } else {
            Ok(())
        }
    }

    fn allowed(&self, name: &str) -> bool {
        self.predicates.is_empty() || self.predicates.iter().any(|predicate| predicate(name))
    }

    pub fn add(
        &mut self,
        values: impl IntoIterator<Item = Material>,
    ) -> Result<&mut Self, TagError> {
        self.check_lock()?;
        self.values.extend(values);
        Ok(self)
    }

    pub fn not<'a>(
        &mut self,
        values: impl IntoIterator<Item = &'a str>,
    ) -> Result<&mut Self, TagError> {
        self.check_lock()?;
        for value in values {
            self.values.remove(value);
        }
        Ok(self)
    }

    pub fn add_tag(&mut self, other: &Self) -> Result<&mut Self, TagError> {
        self.add(other.values.iter().cloned())
    }

    pub fn not_tag(&mut self, other: &Self) -> Result<&mut Self, TagError> {
        self.not(other.values.iter().map(String::as_str))
    }

    pub fn add_matching<'a>(
        &mut self,
        universe: impl IntoIterator<Item = &'a str>,
        filter: impl Fn(&str) -> bool,
    ) -> Result<&mut Self, TagError> {
        self.check_lock()?;
        for name in universe {
            if self.allowed(name) && filter(name) {
                self.values.insert(name.to_owned());
            }
        }
        Ok(self)
    }

    pub fn not_matching(&mut self, filter: impl Fn(&str) -> bool) -> Result<&mut Self, TagError> {
        self.check_lock()?;
        let predicates = &self.predicates;
        self.values.retain(|name| {
            !(filter(name)
                && (predicates.is_empty() || predicates.iter().any(|predicate| predicate(name))))
        });
        Ok(self)
    }

    pub fn contains<'a>(
        &mut self,
        universe: impl IntoIterator<Item = &'a str>,
        text: &str,
    ) -> Result<&mut Self, TagError> {
        self.add_matching(universe, |name| name.contains(text))
    }
    pub fn starts_with<'a>(
        &mut self,
        universe: impl IntoIterator<Item = &'a str>,
        text: &str,
    ) -> Result<&mut Self, TagError> {
        self.add_matching(universe, |name| name.starts_with(text))
    }
    pub fn ends_with<'a>(
        &mut self,
        universe: impl IntoIterator<Item = &'a str>,
        text: &str,
    ) -> Result<&mut Self, TagError> {
        self.add_matching(universe, |name| name.ends_with(text))
    }
    pub fn not_contains(&mut self, text: &str) -> Result<&mut Self, TagError> {
        self.not_matching(|name| name.contains(text))
    }
    pub fn not_starts_with(&mut self, text: &str) -> Result<&mut Self, TagError> {
        self.not_matching(|name| name.starts_with(text))
    }
    pub fn not_ends_with(&mut self, text: &str) -> Result<&mut Self, TagError> {
        self.not_matching(|name| name.ends_with(text))
    }

    pub fn ensure_size(&self, expected: usize) -> Result<(), TagError> {
        let actual = self.values.iter().filter(|name| self.allowed(name)).count();
        if actual == expected {
            Ok(())
        } else {
            Err(TagError::Size { expected, actual })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TagRegistry {
    Block,
    Item,
}

pub trait MaterialRegistry {
    fn materials(&self) -> &BTreeSet<Material>;
    fn resolve_tag(
        &self,
        registry: TagRegistry,
        key: &NamespacedKey,
    ) -> Option<&BTreeSet<Material>>;
}

#[derive(Clone, Copy)]
enum Operation {
    Add(&'static [&'static str]),
    Remove(&'static [&'static str]),
    Vanilla(TagRegistry, &'static str),
    Legacy(MaterialTags),
    Match(fn(&str) -> bool),
    Exclude(fn(&str) -> bool),
    Size(usize),
}

impl MaterialTags {
    pub fn resolve(self, registry: &impl MaterialRegistry) -> Result<MaterialSetTag, TagError> {
        let (key, operations) = self.recipe();
        let mut result = MaterialSetTag::new(key, []);
        for operation in operations {
            match *operation {
                Operation::Add(names) => {
                    for &name in names {
                        if !registry.materials().contains(name) {
                            return Err(TagError::MissingMaterial(name.to_owned()));
                        }
                    }
                    result.add(names.iter().map(|name| (*name).to_owned()))?;
                }
                Operation::Remove(names) => {
                    result.not(names.iter().copied())?;
                }
                Operation::Vanilla(kind, path) => {
                    let key = NamespacedKey::literal("minecraft", path);
                    let values =
                        registry
                            .resolve_tag(kind, &key)
                            .ok_or(TagError::MissingVanillaTag {
                                registry: kind,
                                key,
                            })?;
                    result.add(values.iter().cloned())?;
                }
                Operation::Legacy(tag) => {
                    result.add_tag(&tag.resolve(registry)?)?;
                }
                Operation::Match(filter) => {
                    result.add_matching(registry.materials().iter().map(String::as_str), filter)?;
                }
                Operation::Exclude(filter) => {
                    result.not_matching(filter)?;
                }
                Operation::Size(count) => {
                    result.ensure_size(count)?;
                }
            }
        }
        result.lock();
        Ok(result)
    }
}
