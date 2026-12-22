//! Entities looked up by ID for interactions and by column for ticking.
//! Keep both views under the same lock, including when a hook moves.
use super::*;
use std::collections::BTreeMap;

pub(super) struct EntityIndex<T> {
    by_id: BTreeMap<i32, (ChunkPos, T)>,
    by_chunk: HashMap<ChunkPos, Vec<i32>>,
}

impl<T> Default for EntityIndex<T> {
    fn default() -> Self {
        Self {
            by_id: BTreeMap::new(),
            by_chunk: HashMap::new(),
        }
    }
}

impl<T> EntityIndex<T> {
    pub(super) fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub(super) fn get(&self, id: &i32) -> Option<&T> {
        self.by_id.get(id).map(|(_, value)| value)
    }

    pub(super) fn get_mut(&mut self, id: &i32) -> Option<&mut T> {
        self.by_id.get_mut(id).map(|(_, value)| value)
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.by_id.values().map(|(_, value)| value)
    }

    pub(super) fn nearby(&self, center: ChunkPos, range: u32) -> impl Iterator<Item = &T> {
        let mut ids = Vec::new();
        if range > u32::from(VIEW_RADIUS) {
            ids.extend(self.by_id.iter().filter_map(|(&id, &(key, _))| {
                (center.x.abs_diff(key.x) <= range && center.z.abs_diff(key.z) <= range)
                    .then_some(id)
            }));
        } else if !self.is_empty() {
            let r = range as i32;
            for x in center.x - r..=center.x + r {
                for z in center.z - r..=center.z + r {
                    if let Some(group) = self.by_chunk.get(&ChunkPos::new(x, z)) {
                        ids.extend_from_slice(group);
                    }
                }
            }
            ids.sort_unstable();
        }
        ids.into_iter().map(|id| &self.by_id[&id].1)
    }

    pub(super) fn snapshot(&self) -> BTreeMap<i32, T>
    where
        T: Clone,
    {
        self.by_id
            .iter()
            .map(|(&id, (_, v))| (id, v.clone()))
            .collect()
    }

    pub(super) fn insert(&mut self, id: i32, key: ChunkPos, value: T) {
        self.remove(&id);
        self.by_id.insert(id, (key, value));
        self.by_chunk.entry(key).or_default().push(id);
    }

    pub(super) fn remove(&mut self, id: &i32) -> Option<T> {
        let (key, value) = self.by_id.remove(id)?;
        let group = self.by_chunk.get_mut(&key).unwrap();
        group.retain(|other| other != id);
        if group.is_empty() {
            self.by_chunk.remove(&key);
        }
        Some(value)
    }

    // Expired holders cannot appear in a tick list. Reap their transient
    // entities on creation of another cast or strike instead of every tick.
    pub(super) fn prune(&mut self, expired: impl Fn(&T) -> bool) {
        let ids: Vec<_> = self
            .by_id
            .iter()
            .filter_map(|(&id, (_, value))| expired(value).then_some(id))
            .collect();
        for id in ids {
            self.remove(&id);
        }
    }

    pub(super) fn retain_active(
        &mut self,
        chunks: &Chunks,
        live: &TickWorld,
        mut keep: impl FnMut(ChunkPos, &mut T) -> bool,
    ) {
        if self.is_empty() {
            return;
        }
        let mut ids = Vec::new();
        for &key in chunks.entity_ticking_keys().iter() {
            if let Some(group) = self.by_chunk.get(&key)
                && chunks.ticks_entities(live, key)
            {
                ids.extend_from_slice(group);
            }
        }
        // Preserve allocation order for simultaneous strikes across columns.
        ids.sort_unstable();
        for id in ids {
            let (key, value) = self.by_id.get_mut(&id).unwrap();
            if !keep(*key, value) {
                self.remove(&id);
            }
        }
    }
}
