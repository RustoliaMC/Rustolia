//! Set tags and the pre- and post-flattening lifecycle views.

use super::{Key, Keyed};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagError {
    Locked(Key),
    UnexpectedSize { expected: usize, actual: usize },
    MissingTag(Key),
    MissingValue(Key),
    OutsideLifecycle,
}

type Predicate<T> = Box<dyn Fn(&T) -> bool + Send + Sync + 'static>;
pub struct BaseTag<T> {
    key: Key,
    tagged: BTreeSet<T>,
    global_predicates: Vec<Predicate<T>>,
    locked: bool,
}

impl<T> Keyed for BaseTag<T> {
    fn key(&self) -> &Key {
        &self.key
    }
}

impl<T: Ord> BaseTag<T> {
    pub fn new(key: Key, values: impl IntoIterator<Item = T>) -> Self {
        Self {
            key,
            tagged: values.into_iter().collect(),
            global_predicates: Vec::new(),
            locked: false,
        }
    }
    pub fn with_global_predicates(mut self, predicates: Vec<Predicate<T>>) -> Self {
        self.global_predicates = predicates;
        self
    }
    pub fn lock(&mut self) -> &mut Self {
        self.locked = true;
        self
    }
    pub fn is_locked(&self) -> bool {
        self.locked
    }
    pub fn values(&self) -> &BTreeSet<T> {
        &self.tagged
    }
    pub fn is_tagged(&self, item: &T) -> bool {
        self.tagged.contains(item)
    }
    fn permits(&self, item: &T) -> bool {
        self.global_predicates.is_empty()
            || self
                .global_predicates
                .iter()
                .any(|predicate| predicate(item))
    }
    fn check_lock(&self) -> Result<(), TagError> {
        if self.locked {
            Err(TagError::Locked(self.key.clone()))
        } else {
            Ok(())
        }
    }
    pub fn add(&mut self, values: impl IntoIterator<Item = T>) -> Result<&mut Self, TagError> {
        self.check_lock()?;
        self.tagged.extend(values);
        Ok(self)
    }
    pub fn remove<'a>(
        &mut self,
        values: impl IntoIterator<Item = &'a T>,
    ) -> Result<&mut Self, TagError>
    where
        T: 'a,
    {
        self.check_lock()?;
        for value in values {
            self.tagged.remove(value);
        }
        Ok(self)
    }
    pub fn add_tags<'a>(
        &mut self,
        tags: impl IntoIterator<Item = &'a Self>,
    ) -> Result<&mut Self, TagError>
    where
        T: Clone + 'a,
    {
        self.add(
            tags.into_iter()
                .flat_map(|tag| tag.values().iter().cloned()),
        )
    }
    pub fn remove_tags<'a>(
        &mut self,
        tags: impl IntoIterator<Item = &'a Self>,
    ) -> Result<&mut Self, TagError>
    where
        T: 'a,
    {
        self.remove(tags.into_iter().flat_map(|tag| tag.values().iter()))
    }
    pub fn add_matching(
        &mut self,
        possible: impl IntoIterator<Item = T>,
        predicate: impl Fn(&T) -> bool,
    ) -> Result<&mut Self, TagError> {
        self.check_lock()?;
        let matched: Vec<_> = possible
            .into_iter()
            .filter(|item| self.permits(item) && predicate(item))
            .collect();
        self.add(matched)
    }
    pub fn remove_matching<'a>(
        &mut self,
        possible: impl IntoIterator<Item = &'a T>,
        predicate: impl Fn(&T) -> bool,
    ) -> Result<&mut Self, TagError>
    where
        T: 'a,
    {
        self.check_lock()?;
        let matched: Vec<_> = possible
            .into_iter()
            .filter(|item| self.permits(item) && predicate(item))
            .collect();
        self.remove(matched)
    }
    pub fn ensure_size(&self, expected: usize) -> Result<&Self, TagError> {
        let actual = self.tagged.iter().filter(|item| self.permits(item)).count();
        if actual == expected {
            Ok(self)
        } else {
            Err(TagError::UnexpectedSize { expected, actual })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameMatch<'a> {
    Contains(&'a str),
    StartsWith(&'a str),
    EndsWith(&'a str),
}

impl NameMatch<'_> {
    pub fn matches(self, name: &str) -> bool {
        match self {
            Self::Contains(pattern) => name.contains(pattern),
            Self::StartsWith(pattern) => name.starts_with(pattern),
            Self::EndsWith(pattern) => name.ends_with(pattern),
        }
    }
}

pub type EntitySetTag = BaseTag<Key>;
impl EntitySetTag {
    pub fn add_names(
        &mut self,
        entity_types: impl IntoIterator<Item = Key>,
        filter: NameMatch<'_>,
    ) -> Result<&mut Self, TagError> {
        self.add_matching(entity_types, |key| {
            filter.matches(&key.value().to_ascii_uppercase())
        })
    }
    pub fn remove_names<'a>(
        &mut self,
        entity_types: impl IntoIterator<Item = &'a Key>,
        filter: NameMatch<'_>,
    ) -> Result<&mut Self, TagError> {
        self.remove_matching(entity_types, |key| {
            filter.matches(&key.value().to_ascii_uppercase())
        })
    }
}

pub struct EntityTags;
impl EntityTags {
    pub fn by_name(
        name: &str,
        entity_types: impl IntoIterator<Item = Key>,
        undead: impl IntoIterator<Item = Key>,
        aquatic: impl IntoIterator<Item = Key>,
    ) -> Option<EntitySetTag> {
        let key = Key::parse(&format!("paper:{name}_settag")).ok()?;
        let mut tag = EntitySetTag::new(key, []);
        match name {
            "undeads" => {
                tag.add(undead).ok()?;
            }
            "water_based" => {
                tag.add(aquatic).ok()?;
            }
            "horses" => {
                tag.add_names(entity_types, NameMatch::Contains("HORSE"))
                    .ok()?
                    .ensure_size(3)
                    .ok()?;
            }
            "minecarts" => {
                tag.add_names(entity_types, NameMatch::Contains("MINECART"))
                    .ok()?
                    .ensure_size(7)
                    .ok()?;
            }
            "splitting_mobs" => {
                tag.add(
                    ["slime", "magma_cube", "sulfur_cube"]
                        .into_iter()
                        .filter_map(|id| Key::minecraft(id).ok()),
                )
                .ok()?;
            }
            _ => return None,
        }
        tag.lock();
        Some(tag)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TagEntry {
    key: Key,
    is_tag: bool,
    required: bool,
}
impl TagEntry {
    pub fn value_entry(key: Key, required: bool) -> Self {
        Self {
            key,
            is_tag: false,
            required,
        }
    }
    pub fn tag(key: Key, required: bool) -> Self {
        Self {
            key,
            is_tag: true,
            required,
        }
    }
    pub fn is_tag(&self) -> bool {
        self.is_tag
    }
    pub fn is_required(&self) -> bool {
        self.required
    }
}
impl Keyed for TagEntry {
    fn key(&self) -> &Key {
        &self.key
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcedTagEntry {
    pub entry: TagEntry,
    pub source: String,
}

pub struct PreFlattenTagRegistrar {
    registry_key: Key,
    tags: BTreeMap<Key, Vec<SourcedTagEntry>>,
    owner: Option<String>,
}
impl PreFlattenTagRegistrar {
    pub fn new(registry_key: Key, tags: BTreeMap<Key, Vec<SourcedTagEntry>>) -> Self {
        Self {
            registry_key,
            tags,
            owner: None,
        }
    }
    pub fn registry_key(&self) -> &Key {
        &self.registry_key
    }
    pub fn set_owner(&mut self, owner: Option<String>) {
        self.owner = owner;
    }
    pub fn all_tags(&self) -> BTreeMap<Key, Vec<TagEntry>> {
        self.tags
            .iter()
            .map(|(key, values)| {
                (
                    key.clone(),
                    values.iter().map(|value| value.entry.clone()).collect(),
                )
            })
            .collect()
    }
    pub fn has_tag(&self, tag: &Key) -> bool {
        self.tags.contains_key(tag)
    }
    pub fn get_tag(&self, tag: &Key) -> Result<Vec<TagEntry>, TagError> {
        self.tags
            .get(tag)
            .map(|values| values.iter().map(|value| value.entry.clone()).collect())
            .ok_or_else(|| TagError::MissingTag(tag.clone()))
    }
    fn attribute(
        &self,
        entries: impl IntoIterator<Item = TagEntry>,
    ) -> Result<Vec<SourcedTagEntry>, TagError> {
        entries
            .into_iter()
            .map(|entry| {
                let source = self.owner.clone().ok_or(TagError::OutsideLifecycle)?;
                Ok(SourcedTagEntry { entry, source })
            })
            .collect()
    }
    pub fn add_to_tag(
        &mut self,
        tag: Key,
        entries: impl IntoIterator<Item = TagEntry>,
    ) -> Result<(), TagError> {
        let entries = self.attribute(entries)?;
        self.tags.entry(tag).or_default().extend(entries);
        Ok(())
    }
    pub fn set_tag(
        &mut self,
        tag: Key,
        entries: impl IntoIterator<Item = TagEntry>,
    ) -> Result<(), TagError> {
        let entries = self.attribute(entries)?;
        self.tags.insert(tag, entries);
        Ok(())
    }
    pub fn into_sourced_tags(self) -> BTreeMap<Key, Vec<SourcedTagEntry>> {
        self.tags
    }
}

pub struct PostFlattenTagRegistrar {
    registry_key: Key,
    tags: BTreeMap<Key, Vec<Key>>,
    registry: BTreeSet<Key>,
}
impl PostFlattenTagRegistrar {
    pub fn new(registry_key: Key, tags: BTreeMap<Key, Vec<Key>>, registry: BTreeSet<Key>) -> Self {
        Self {
            registry_key,
            tags,
            registry,
        }
    }
    pub fn registry_key(&self) -> &Key {
        &self.registry_key
    }
    pub fn all_tags(&self) -> &BTreeMap<Key, Vec<Key>> {
        &self.tags
    }
    pub fn has_tag(&self, tag: &Key) -> bool {
        self.tags.contains_key(tag)
    }
    pub fn get_tag(&self, tag: &Key) -> Result<&[Key], TagError> {
        self.tags
            .get(tag)
            .map(Vec::as_slice)
            .ok_or_else(|| TagError::MissingTag(tag.clone()))
    }
    fn validate(&self, values: impl IntoIterator<Item = Key>) -> Result<Vec<Key>, TagError> {
        values
            .into_iter()
            .map(|key| {
                if self.registry.contains(&key) {
                    Ok(key)
                } else {
                    Err(TagError::MissingValue(key))
                }
            })
            .collect()
    }
    pub fn add_to_tag(
        &mut self,
        tag: Key,
        values: impl IntoIterator<Item = Key>,
    ) -> Result<(), TagError> {
        let values = self.validate(values)?;
        self.tags.entry(tag).or_default().extend(values);
        Ok(())
    }
    pub fn set_tag(
        &mut self,
        tag: Key,
        values: impl IntoIterator<Item = Key>,
    ) -> Result<(), TagError> {
        let values = self.validate(values)?;
        self.tags.insert(tag, values);
        Ok(())
    }
}
