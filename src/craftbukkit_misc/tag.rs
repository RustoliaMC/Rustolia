use super::{Holder, Key};
use std::collections::{BTreeMap, BTreeSet};

pub struct TaggedRegistry<T> {
    entries: BTreeMap<Key, Holder<T>>,
    tags: BTreeMap<Key, BTreeSet<Key>>,
}

impl<T> Default for TaggedRegistry<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            tags: BTreeMap::new(),
        }
    }
}

impl<T> TaggedRegistry<T> {
    pub fn insert(&mut self, value: Holder<T>) -> Option<Holder<T>> {
        self.entries.insert(value.key.clone(), value)
    }
    pub fn bind_tag(&mut self, tag: Key, keys: BTreeSet<Key>) -> Result<(), Key> {
        if let Some(unknown) = keys.iter().find(|key| !self.entries.contains_key(*key)) {
            return Err(unknown.clone());
        }
        self.tags.insert(tag, keys);
        Ok(())
    }
    pub fn get(&self, key: &Key) -> Option<&Holder<T>> {
        self.entries.get(key)
    }
    pub fn members(&self, key: &Key) -> Option<&BTreeSet<Key>> {
        self.tags.get(key)
    }
}

pub struct CraftTag<K> {
    pub key: Key,
    pub kind: K,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Damage;
#[derive(Clone, Copy, Debug, Default)]
pub struct Entity;
#[derive(Clone, Copy, Debug, Default)]
pub struct Fluid;
#[derive(Clone, Copy, Debug, Default)]
pub struct GameEvent;

pub type CraftDamageTag = CraftTag<Damage>;
pub type CraftEntityTag = CraftTag<Entity>;
pub type CraftFluidTag = CraftTag<Fluid>;
pub type CraftGameEventTag = CraftTag<GameEvent>;

impl<K> CraftTag<K> {
    pub fn new(key: Key, kind: K) -> Self {
        Self { key, kind }
    }
    pub fn is_tagged<T>(&self, registry: &TaggedRegistry<T>, value: &Key) -> bool {
        registry
            .members(&self.key)
            .is_some_and(|members| members.contains(value))
    }
    pub fn values<'a, T>(
        &self,
        registry: &'a TaggedRegistry<T>,
    ) -> impl Iterator<Item = &'a Holder<T>> {
        registry
            .members(&self.key)
            .into_iter()
            .flatten()
            .filter_map(|key| registry.get(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membership_follows_registry_tag_rebinding() {
        let mut registry = TaggedRegistry::default();
        let water = Holder {
            key: "water".parse::<Key>().unwrap(),
            value: ().into(),
        };
        let key = water.key.clone();
        registry.insert(water);
        let tag = CraftFluidTag::new("test:liquid".parse().unwrap(), Fluid);
        assert!(!tag.is_tagged(&registry, &key));
        registry
            .bind_tag(tag.key.clone(), [key.clone()].into())
            .unwrap();
        assert!(tag.is_tagged(&registry, &key));
        assert_eq!(tag.values(&registry).count(), 1);
        assert!(
            registry
                .bind_tag(tag.key.clone(), ["missing".parse().unwrap()].into())
                .is_err()
        );
        assert!(tag.is_tagged(&registry, &key));
    }
}
