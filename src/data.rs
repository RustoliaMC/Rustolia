//! Region-local storage following Canvas's RegionTickData.IRegionizedData.
//! A region owns its values exclusively. Only definitions are shared across
//! workers. Merges consume the old values and splits initialize every child.

use crate::region::{ChunkPos, RegionId, Regionizer};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

type Merge<T> = dyn Fn(T, &mut T, i64) + Send + Sync;
type Split<T> = dyn Fn(T, &mut SplitTargets<'_, T>) + Send + Sync;

struct Definition<T> {
    create: Box<dyn Fn(RegionId) -> T + Send + Sync>,
    merge: Box<Merge<T>>,
    split: Box<Split<T>>,
}

/// An identity-based key. Cloning a key shares the definition. Two keys
/// created independently are distinct even if their value type is identical.
pub struct DataKey<T>(Arc<Definition<T>>);

impl<T> Clone for DataKey<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Send + 'static> DataKey<T> {
    /// Callbacks and value destructors can run under the topology lock. They
    /// must finish promptly, never block, never reenter the scheduler and never panic.
    /// On merge, add the supplied tick offset to absolute source deadlines
    /// using wrapping arithmetic. On split the clocks are inherited unchanged.
    pub fn new(
        create: impl Fn(RegionId) -> T + Send + Sync + 'static,
        merge: impl Fn(T, &mut T, i64) + Send + Sync + 'static,
        split: impl Fn(T, &mut SplitTargets<'_, T>) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Definition {
            create: Box::new(create),
            merge: Box::new(merge),
            split: Box::new(split),
        }))
    }

    fn id(&self) -> usize {
        // The stored value keeps its Arc alive, so the allocation address
        // cannot be reused while this entry is in a region's map.
        Arc::as_ptr(&self.0).addr()
    }
}

/// The new value for each child, addressable by chunk (including empty buffer
/// sections) or as one value per child. Other regions are never exposed.
pub struct SplitTargets<'a, T> {
    regions: &'a Regionizer,
    values: HashMap<RegionId, T>,
}

impl<T> SplitTargets<'_, T> {
    pub fn section_shift(&self) -> u32 {
        self.regions.section_shift()
    }

    /// Packed section keys and their new owners, including empty buffers.
    pub fn sections(&self) -> impl Iterator<Item = (i64, RegionId)> {
        self.values
            .keys()
            .flat_map(|&id| self.regions.section_keys(id).map(move |key| (key, id)))
    }

    pub fn at_section(&mut self, key: i64) -> Option<&mut T> {
        let pos = ChunkPos::from_packed(key);
        let shift = self.section_shift();
        let origin = ChunkPos::new(pos.x << shift, pos.z << shift);
        // An out-of-range section must not alias another after shifting.
        if self.regions.section_key(origin) != key {
            return None;
        }
        self.at(origin)
    }

    pub fn at(&mut self, chunk: ChunkPos) -> Option<&mut T> {
        self.values.get_mut(&self.regions.owner(chunk)?)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (RegionId, &mut T)> {
        self.values.iter_mut().map(|(&id, value)| (id, value))
    }
}

/// Per-handle storage. Moving the handle between workers preserves all values.
pub struct RegionData {
    owner: RegionId,
    values: HashMap<usize, Box<dyn Stored>>,
}

/// A tick visitor may mutate values without replacing the storage that
/// identifies the worker's claimed region.
pub struct RegionDataMut<'a>(&'a mut RegionData);

impl RegionDataMut<'_> {
    pub fn owner(&self) -> RegionId {
        self.0.owner()
    }

    pub fn get<T: Send + 'static>(&self, key: &DataKey<T>) -> Option<&T> {
        self.0.get(key)
    }

    pub fn get_or_create<T: Send + 'static>(&mut self, key: &DataKey<T>) -> &mut T {
        self.0.get_or_create(key)
    }
}

impl RegionData {
    pub fn new(owner: RegionId) -> Self {
        Self {
            owner,
            values: HashMap::new(),
        }
    }

    pub fn owner(&self) -> RegionId {
        self.owner
    }

    pub(crate) fn view(&mut self) -> RegionDataMut<'_> {
        RegionDataMut(self)
    }

    pub fn get<T: Send + 'static>(&self, key: &DataKey<T>) -> Option<&T> {
        let stored: &dyn Any = self.values.get(&key.id())?.as_ref();
        Some(
            &stored
                .downcast_ref::<Entry<T>>()
                .expect("typed data key")
                .value,
        )
    }

    pub fn get_or_create<T: Send + 'static>(&mut self, key: &DataKey<T>) -> &mut T {
        let stored: &mut dyn Any = self
            .values
            .entry(key.id())
            .or_insert_with(|| {
                Box::new(Entry {
                    key: key.clone(),
                    value: (key.0.create)(self.owner),
                })
            })
            .as_mut();
        &mut stored
            .downcast_mut::<Entry<T>>()
            .expect("typed data key")
            .value
    }

    /// Offset is the target tick minus the source tick, as in TickRegions.
    pub fn merge(&mut self, source: Self, offset: i64) {
        for value in source.values.into_values() {
            value.merge(self, offset);
        }
    }

    /// Call after the regionizer has assigned all sections to their children.
    pub fn split(self, regions: &Regionizer, children: &[RegionId]) -> HashMap<RegionId, Self> {
        let mut targets = children.iter().map(|&id| (id, Self::new(id))).collect();
        for value in self.values.into_values() {
            value.split(regions, &mut targets);
        }
        targets
    }
}

// Type erasure is confined to the map. Each entry still owns its typed
// callbacks, so merging or splitting never needs a registry of concrete types.
trait Stored: Any + Send {
    fn merge(self: Box<Self>, target: &mut RegionData, offset: i64);
    fn split(self: Box<Self>, regions: &Regionizer, children: &mut HashMap<RegionId, RegionData>);
}

struct Entry<T> {
    key: DataKey<T>,
    value: T,
}

impl<T: Send + 'static> Stored for Entry<T> {
    fn merge(self: Box<Self>, target: &mut RegionData, offset: i64) {
        (self.key.0.merge)(self.value, target.get_or_create(&self.key), offset);
    }

    fn split(self: Box<Self>, regions: &Regionizer, children: &mut HashMap<RegionId, RegionData>) {
        let mut targets = SplitTargets {
            regions,
            values: children
                .keys()
                .map(|&id| (id, (self.key.0.create)(id)))
                .collect(),
        };
        (self.key.0.split)(self.value, &mut targets);
        for (id, value) in targets.values {
            let entry = Entry {
                key: self.key.clone(),
                value,
            };
            children
                .get_mut(&id)
                .unwrap()
                .values
                .insert(self.key.id(), Box::new(entry));
        }
    }
}

#[cfg(test)]
mod tests;
