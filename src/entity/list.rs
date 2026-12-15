//! EntitySchedulerTickList and RegionizedWorldData.allEntities both use
//! ReferenceList. New entries append and removal fills the gap from the tail.
use super::{Arc, EntityId, Mutex};
use std::collections::HashMap;

pub(crate) struct EntityList<T> {
    index: HashMap<EntityId, usize>,
    entries: Vec<(EntityId, T)>,
}

impl<T> Default for EntityList<T> {
    fn default() -> Self {
        Self {
            index: HashMap::new(),
            entries: Vec::new(),
        }
    }
}

impl<T> EntityList<T> {
    pub(crate) fn insert(&mut self, id: EntityId, value: T) {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.index.entry(id) {
            slot.insert(self.entries.len());
            self.entries.push((id, value));
        }
    }

    pub(crate) fn remove(&mut self, id: &EntityId) -> Option<T> {
        let index = self.index.remove(id)?;
        let (_, value) = self.entries.swap_remove(index);
        if let Some((moved, _)) = self.entries.get(index) {
            *self.index.get_mut(moved).unwrap() = index;
        }
        Some(value)
    }

    pub(crate) fn get_mut(&mut self, id: &EntityId) -> Option<&mut T> {
        let index = *self.index.get(id)?;
        Some(&mut self.entries[index].1)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|(_, v)| v)
    }

    pub(crate) fn into_values(self) -> impl Iterator<Item = T> {
        self.entries.into_iter().map(|(_, v)| v)
    }
}

// Register under the entity queue lock. Snapshot IDs under the list lock,
// then release it before consulting any individual queue or running user code.
#[derive(Clone, Default)]
pub(crate) struct EntityTickList(Arc<Mutex<EntityList<()>>>);

impl EntityTickList {
    pub(super) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(super) fn set(&self, id: EntityId, active: bool) {
        let mut list = self.0.lock().unwrap();
        if active {
            list.insert(id, ());
        } else {
            list.remove(&id);
        }
    }

    pub(crate) fn snapshot(&self, ids: &mut Vec<EntityId>) {
        let list = self.0.lock().unwrap();
        ids.clear();
        ids.extend(list.entries.iter().map(|(id, ())| *id));
    }
}
