use super::{
    ComponentValueCodec, DataComponentGetter, DataComponentHolder, DataComponentMap, identifier,
    invalid,
};
use crate::nbt::{Compound, Tag};
use serde_json::Value;
use std::{collections::BTreeSet, io, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removed;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchEntry {
    Set(Tag),
    Remove(Removed),
}

impl PatchEntry {
    pub fn value(&self) -> Option<&Tag> {
        match self {
            Self::Set(value) => Some(value),
            Self::Remove(_) => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DataComponentPatch(Arc<Vec<(String, PatchEntry)>>);

impl PartialEq for DataComponentPatch {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, entry)| match (entry, other.entry(key)) {
                    (PatchEntry::Set(value), Some(PatchEntry::Set(other))) => {
                        super::types::same_value(key, Some(value), Some(other))
                    }
                    (PatchEntry::Remove(_), Some(PatchEntry::Remove(_))) => true,
                    _ => false,
                })
    }
}
impl Eq for DataComponentPatch {}

impl DataComponentPatch {
    pub fn from_nbt(fields: &Compound, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let mut patch = Self::default();
        for (key, value) in fields.iter() {
            let key = String::from_utf16(key.as_utf16()).map_err(invalid)?;
            patch.decode_entry(&key, codecs, matches!(value, Tag::Compound(_)), |key| {
                codecs.decode_persistent(key, value)
            })?;
        }
        Ok(patch)
    }

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = value
            .as_object()
            .ok_or_else(|| invalid("expected component patch"))?;
        let mut patch = Self::default();
        for (key, value) in fields {
            patch.decode_entry(key, codecs, value.is_object(), |key| {
                codecs.decode_json(key, value)
            })?;
        }
        Ok(patch)
    }

    fn decode_entry(
        &mut self,
        key: &str,
        codecs: &impl ComponentValueCodec,
        removal_value_is_map: bool,
        decode: impl FnOnce(&str) -> io::Result<Tag>,
    ) -> io::Result<()> {
        let removed = key.strip_prefix('!');
        let id = identifier(removed.unwrap_or(key))?;
        codecs.require_persistent(&id)?;
        if removed.is_some() {
            if !removal_value_is_map {
                return Err(invalid(format!(
                    "expected a map for component removal {id}"
                )));
            }
            self.remove(&id);
        } else {
            self.set(&id, decode(&id)?);
        }
        Ok(())
    }

    pub fn to_nbt(&self, codecs: &impl ComponentValueCodec) -> io::Result<Compound> {
        let mut fields = Compound::new();
        for (key, entry) in self.iter() {
            if codecs
                .component_type(key)
                .is_some_and(|ty| ty.is_transient())
            {
                continue;
            }
            codecs.require_persistent(key)?;
            match entry {
                PatchEntry::Set(value) => fields.insert(key, codecs.encode_persistent(key, value)?),
                PatchEntry::Remove(_) => {
                    fields.insert(format!("!{key}"), Tag::Compound(Compound::new()))
                }
            };
        }
        Ok(fields)
    }

    pub fn entry(&self, key: &str) -> Option<&PatchEntry> {
        self.iter()
            .find_map(|(id, entry)| (id == key).then_some(entry))
    }

    pub fn get<'a>(&'a self, prototype: &'a dyn DataComponentGetter, key: &str) -> Option<&'a Tag> {
        self.entry(key)
            .map_or_else(|| prototype.get(key), PatchEntry::value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &PatchEntry)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set(&mut self, key: &str, value: Tag) -> Option<PatchEntry> {
        self.insert(key, PatchEntry::Set(value))
    }

    pub fn remove(&mut self, key: &str) -> Option<PatchEntry> {
        self.insert(key, PatchEntry::Remove(Removed))
    }

    fn insert(&mut self, key: &str, entry: PatchEntry) -> Option<PatchEntry> {
        let entries = Arc::make_mut(&mut self.0);
        if let Some((_, previous)) = entries.iter_mut().find(|(id, _)| id == key) {
            return Some(std::mem::replace(previous, entry));
        }
        entries.push((key.to_owned(), entry));
        None
    }

    pub fn clear(&mut self, key: &str) -> Option<PatchEntry> {
        let index = self.0.iter().position(|(id, _)| id == key)?;
        Some(Arc::make_mut(&mut self.0).remove(index).1)
    }

    pub fn forget(&self, mut test: impl FnMut(&str) -> bool) -> Self {
        Self(Arc::new(
            self.0
                .iter()
                .filter(|(key, _)| !test(key))
                .cloned()
                .collect(),
        ))
    }

    pub fn split(&self) -> SplitResult {
        let mut added = DataComponentMap::builder();
        let mut removed = BTreeSet::new();
        for (key, entry) in self.iter() {
            match entry {
                PatchEntry::Set(value) => {
                    added.set(key, Some(value.clone()));
                }
                PatchEntry::Remove(_) => {
                    removed.insert(key.to_owned());
                }
            }
        }
        SplitResult {
            added: added.build().expect("no validators"),
            removed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitResult {
    pub added: DataComponentMap,
    pub removed: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatchedDataComponentMap {
    prototype: DataComponentMap,
    patch: DataComponentPatch,
}

impl DataComponentGetter for PatchedDataComponentMap {
    fn get(&self, key: &str) -> Option<&Tag> {
        self.patch.get(&self.prototype, key)
    }
}

impl DataComponentHolder for PatchedDataComponentMap {
    fn components(&self) -> impl Iterator<Item = (&str, &Tag)> {
        self.iter()
    }
}

impl PatchedDataComponentMap {
    pub fn new(prototype: DataComponentMap) -> Self {
        Self {
            prototype,
            patch: DataComponentPatch::default(),
        }
    }

    pub fn from_patch(prototype: DataComponentMap, patch: DataComponentPatch) -> Self {
        let mut result = Self::new(prototype);
        if patch.iter().all(|(key, entry)| {
            !super::types::same_value(key, entry.value(), result.prototype.get(key))
        }) {
            result.patch = patch;
        } else {
            result.apply_patch(&patch);
        }
        result
    }

    pub fn has_non_default(&self, key: &str) -> bool {
        self.patch.entry(key).is_some()
    }

    pub fn set(&mut self, key: &str, value: Option<Tag>) -> Option<Tag> {
        let default = self.prototype.get(key);
        let previous = if super::types::same_value(key, value.as_ref(), default) {
            self.patch.clear(key)
        } else if let Some(value) = value {
            self.patch.set(key, value)
        } else {
            self.patch.remove(key)
        };
        // Canvas set falls back to the prototype even for a previous removal.
        previous
            .as_ref()
            .and_then(PatchEntry::value)
            .or(default)
            .cloned()
    }

    pub fn remove(&mut self, key: &str) -> Option<Tag> {
        let default = self.prototype.get(key);
        let previous = if default.is_some() {
            self.patch.remove(key)
        } else {
            self.patch.clear(key)
        };
        previous
            .as_ref()
            .map_or(default, PatchEntry::value)
            .cloned()
    }

    pub fn apply_patch(&mut self, patch: &DataComponentPatch) {
        for (key, entry) in patch.iter() {
            self.set(key, entry.value().cloned());
        }
    }

    pub fn restore_patch(&mut self, patch: &DataComponentPatch) {
        self.patch = patch.clone();
    }

    pub fn clear_patch(&mut self) {
        self.patch = DataComponentPatch::default();
    }

    pub fn set_all(&mut self, components: &impl DataComponentHolder) {
        for (key, value) in components.components() {
            self.set(key, Some(value.clone()));
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.prototype
            .keys()
            .filter(|key| self.get(key).is_some())
            .chain(self.patch.iter().filter_map(|(key, entry)| {
                (entry.value().is_some() && !self.prototype.has(key)).then_some(key)
            }))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Tag)> {
        self.patch
            .iter()
            .filter_map(|(key, entry)| Some((key, entry.value()?)))
            .chain(
                self.prototype
                    .iter()
                    .filter(|(key, _)| self.patch.entry(key).is_none()),
            )
    }

    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    pub fn as_patch(&self) -> DataComponentPatch {
        self.patch.clone()
    }

    pub fn to_immutable_map(&self) -> DataComponentMap {
        if self.patch.is_empty() {
            self.prototype.clone()
        } else {
            DataComponentMap::snapshot(self)
        }
    }
}
