use super::Key;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagEntry {
    pub id: Key,
    pub tag: bool,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcedEntry {
    pub entry: TagEntry,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    OwnerUnset,
    MissingTag(Key),
    MissingValue(Key),
}

pub struct PaperPreFlattenTagRegistrar<'a> {
    pub registry: &'a Key,
    pub tags: &'a mut BTreeMap<Key, Vec<SourcedEntry>>,
    pub owner: Option<String>,
}

impl PaperPreFlattenTagRegistrar<'_> {
    pub fn get(&self, key: &Key) -> Result<impl Iterator<Item = &TagEntry>, Error> {
        Ok(self
            .tags
            .get(key)
            .ok_or_else(|| Error::MissingTag(key.clone()))?
            .iter()
            .map(|value| &value.entry))
    }

    pub fn set(&mut self, key: Key, entries: Vec<TagEntry>) -> Result<(), Error> {
        let entries = self.source(entries)?;
        self.tags.insert(key, entries);
        Ok(())
    }

    pub fn add(&mut self, key: Key, entries: Vec<TagEntry>) -> Result<(), Error> {
        let entries = self.source(entries)?;
        self.tags.entry(key).or_default().extend(entries);
        Ok(())
    }

    fn source(&self, entries: Vec<TagEntry>) -> Result<Vec<SourcedEntry>, Error> {
        entries
            .into_iter()
            .map(|entry| {
                Ok(SourcedEntry {
                    entry,
                    source: self.owner.clone().ok_or(Error::OwnerUnset)?,
                })
            })
            .collect()
    }
}

pub struct PaperPostFlattenTagRegistrar<'a, V, R, K> {
    pub tags: &'a mut BTreeMap<Key, Vec<V>>,
    pub registry: &'a Key,
    pub from_id: R,
    pub to_id: K,
}

impl<V, R: Fn(&Key) -> Option<V>, K: Fn(&V) -> Key> PaperPostFlattenTagRegistrar<'_, V, R, K> {
    pub fn get(&self, key: &Key) -> Result<impl Iterator<Item = Key>, Error> {
        Ok(self
            .tags
            .get(key)
            .ok_or_else(|| Error::MissingTag(key.clone()))?
            .iter()
            .map(&self.to_id))
    }

    pub fn set(&mut self, key: Key, entries: &[Key]) -> Result<(), Error> {
        let entries = self.convert(entries)?;
        self.tags.insert(key, entries);
        Ok(())
    }

    pub fn add(&mut self, key: Key, entries: &[Key]) -> Result<(), Error> {
        let entries = self.convert(entries)?;
        self.tags.entry(key).or_default().extend(entries);
        Ok(())
    }

    fn convert(&self, entries: &[Key]) -> Result<Vec<V>, Error> {
        entries
            .iter()
            .map(|id| (self.from_id)(id).ok_or_else(|| Error::MissingValue(id.clone())))
            .collect()
    }
}

pub const PRE_FLATTEN: &str = "pre-flatten";
pub const POST_FLATTEN: &str = "post-flatten";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadCause {
    Initial,
    Reload,
}

pub type TagListener<T, E> = Box<dyn FnMut(ReloadCause, &mut T) -> Result<(), E>>;

type PrioritizedListeners<T, E> = Vec<(i32, TagListener<T, E>)>;

pub struct TagListeners<T, E>(BTreeMap<Key, PrioritizedListeners<T, E>>);

impl<T, E> Default for TagListeners<T, E> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T, E> TagListeners<T, E> {
    pub fn register(&mut self, registry: Key, priority: i32, listener: TagListener<T, E>) {
        let listeners = self.0.entry(registry).or_default();
        let index = listeners.partition_point(|(value, _)| *value <= priority);
        listeners.insert(index, (priority, listener));
    }

    pub fn fire(&mut self, registry: &Key, cause: ReloadCause, tags: &mut T) -> Result<(), E> {
        if let Some(listeners) = self.0.get_mut(registry) {
            for (_, listener) in listeners {
                listener(cause, tags)?;
            }
        }
        Ok(())
    }
}
