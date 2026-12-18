use super::Uuid;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Weak};

#[derive(Debug)]
pub struct PluginOwner {
    pub name: String,
}

pub trait MetadataValue {
    fn invalidate(&mut self);
}

type PluginValues<V> = Vec<(Weak<PluginOwner>, V)>;

pub struct MetadataStore<K, V> {
    subjects: HashMap<K, HashMap<String, PluginValues<V>>>,
}

impl<K, V> Default for MetadataStore<K, V> {
    fn default() -> Self {
        Self {
            subjects: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash, V> MetadataStore<K, V> {
    pub fn set(&mut self, subject: K, key: &str, owner: &Arc<PluginOwner>, value: V) {
        let entries = self
            .subjects
            .entry(subject)
            .or_default()
            .entry(key.into())
            .or_default();
        let owner = Arc::downgrade(owner);
        entries.retain(|(existing, _)| existing.strong_count() != 0 && !existing.ptr_eq(&owner));
        entries.push((owner, value));
    }

    pub fn get(&self, subject: &K, key: &str) -> impl Iterator<Item = &V> {
        self.subjects
            .get(subject)
            .and_then(|keys| keys.get(key))
            .into_iter()
            .flatten()
            .filter(|(owner, _)| owner.strong_count() != 0)
            .map(|(_, value)| value)
    }

    /// Paper checks the outer metadata key, even if weak owners have disappeared.
    pub fn has(&self, subject: &K, key: &str) -> bool {
        self.subjects
            .get(subject)
            .is_some_and(|keys| keys.contains_key(key))
    }

    pub fn remove(&mut self, subject: &K, key: &str, owner: &Arc<PluginOwner>) {
        let owner = Arc::downgrade(owner);
        if let Some(keys) = self.subjects.get_mut(subject) {
            if let Some(entries) = keys.get_mut(key) {
                entries.retain(|(existing, _)| {
                    existing.strong_count() != 0 && !existing.ptr_eq(&owner)
                });
                if entries.is_empty() {
                    keys.remove(key);
                }
            }
            if keys.is_empty() {
                self.subjects.remove(subject);
            }
        }
    }

    pub fn remove_all(&mut self, owner: &Arc<PluginOwner>) {
        let owner = Arc::downgrade(owner);
        self.subjects.retain(|_, keys| {
            keys.retain(|_, entries| {
                entries.retain(|(existing, _)| {
                    existing.strong_count() != 0 && !existing.ptr_eq(&owner)
                });
                !entries.is_empty()
            });
            !keys.is_empty()
        });
    }

    pub fn invalidate_all(&mut self, owner: &Arc<PluginOwner>)
    where
        V: MetadataValue,
    {
        let owner = Arc::downgrade(owner);
        for (existing, value) in self
            .subjects
            .values_mut()
            .flat_map(HashMap::values_mut)
            .flatten()
        {
            if existing.ptr_eq(&owner) {
                value.invalidate();
            }
        }
    }
}

pub type EntityMetadataStore<V> = MetadataStore<Uuid, V>;
pub type PlayerMetadataStore<V> = MetadataStore<Uuid, V>;
pub type WorldMetadataStore<V> = MetadataStore<Uuid, V>;

#[derive(Debug)]
pub struct WorldOwner {
    pub id: Uuid,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrongWorld;

pub struct BlockMetadataStore<V> {
    world: Arc<WorldOwner>,
    values: MetadataStore<[i32; 3], V>,
}

impl<V> BlockMetadataStore<V> {
    pub fn new(world: Arc<WorldOwner>) -> Self {
        Self {
            world,
            values: MetadataStore::default(),
        }
    }
    fn check(&self, world: &Arc<WorldOwner>) -> Result<(), WrongWorld> {
        if Arc::ptr_eq(&self.world, world) {
            Ok(())
        } else {
            Err(WrongWorld)
        }
    }
    pub fn set(
        &mut self,
        world: &Arc<WorldOwner>,
        pos: [i32; 3],
        key: &str,
        owner: &Arc<PluginOwner>,
        value: V,
    ) -> Result<(), WrongWorld> {
        self.check(world)?;
        self.values.set(pos, key, owner, value);
        Ok(())
    }
    pub fn get(
        &self,
        world: &Arc<WorldOwner>,
        pos: [i32; 3],
        key: &str,
    ) -> Result<Vec<&V>, WrongWorld> {
        self.check(world)?;
        Ok(self.values.get(&pos, key).collect())
    }
    pub fn has(
        &self,
        world: &Arc<WorldOwner>,
        pos: [i32; 3],
        key: &str,
    ) -> Result<bool, WrongWorld> {
        self.check(world)?;
        Ok(self.values.has(&pos, key))
    }
    pub fn remove(
        &mut self,
        world: &Arc<WorldOwner>,
        pos: [i32; 3],
        key: &str,
        owner: &Arc<PluginOwner>,
    ) -> Result<(), WrongWorld> {
        self.check(world)?;
        self.values.remove(&pos, key, owner);
        Ok(())
    }
    pub fn remove_all(&mut self, owner: &Arc<PluginOwner>) {
        self.values.remove_all(owner);
    }
    pub fn invalidate_all(&mut self, owner: &Arc<PluginOwner>)
    where
        V: MetadataValue,
    {
        self.values.invalidate_all(owner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_per_subject_and_weak_plugin_identity() {
        let a = Arc::new(PluginOwner {
            name: "plugin".into(),
        });
        let b = Arc::new(PluginOwner {
            name: "plugin".into(),
        });
        let mut store = PlayerMetadataStore::default();
        store.set(1, "key:extra", &a, 1);
        store.set(1, "key:extra", &a, 2);
        store.set(1, "key:extra", &b, 3);
        store.set(2, "key:extra", &b, 4);
        assert_eq!(
            store.get(&1, "key:extra").copied().collect::<Vec<_>>(),
            [2, 3]
        );
        drop(a);
        assert_eq!(store.get(&1, "key:extra").copied().collect::<Vec<_>>(), [3]);
        store.remove_all(&b);
        assert!(!store.has(&1, "key:extra"));
        assert!(!store.has(&2, "key:extra"));
    }

    #[test]
    fn block_store_checks_world_handle_identity() {
        let owner = Arc::new(PluginOwner {
            name: "test".into(),
        });
        let world = Arc::new(WorldOwner { id: 2 });
        let mut store = BlockMetadataStore::new(world.clone());
        let pos = [0, -64, 0];
        store.set(&world, pos, "key", &owner, 7).unwrap();
        assert_eq!(store.get(&world, pos, "key"), Ok(vec![&7]));
        assert_eq!(
            store.get(&Arc::new(WorldOwner { id: 2 }), pos, "key"),
            Err(WrongWorld)
        );
    }
}
