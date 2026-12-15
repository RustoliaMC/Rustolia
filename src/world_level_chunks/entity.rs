//! Spatial indexing, visible entity lookup, and entity lifecycle management.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
    ops::ControlFlow,
    sync::Arc,
};

use super::ChunkPos;
use crate::phys::Aabb;

pub type Uuid = [u8; 16];

pub trait UniquelyIdentifyable {
    fn uuid(&self) -> Uuid;
}

pub trait EntityAccess: UniquelyIdentifyable {
    fn id(&self) -> i32;
    fn block_position(&self) -> [i32; 3];
    fn bounding_box(&self) -> Aabb;
    fn is_always_ticking(&self) -> bool {
        false
    }
    fn should_be_saved(&self) -> bool {
        true
    }
    fn passenger_ids(&self) -> Vec<i32> {
        Vec::new()
    }
    fn set_removed(&self, _reason: RemovalReason) {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemovalReason {
    Killed,
    Discarded,
    UnloadedToChunk,
    UnloadedWithPlayer,
    ChangedDimension,
}

impl RemovalReason {
    pub fn should_destroy(self) -> bool {
        matches!(self, Self::Killed | Self::Discarded)
    }
}

pub trait EntityInLevelCallback {
    fn on_move(&mut self, id: i32);
    fn on_remove(&mut self, id: i32, reason: RemovalReason);
}

impl EntityInLevelCallback for () {
    fn on_move(&mut self, _id: i32) {}
    fn on_remove(&mut self, _id: i32, _reason: RemovalReason) {}
}

pub trait LevelCallback<T> {
    fn on_created(&mut self, _entity: &T) {}
    fn on_destroyed(&mut self, _entity: &T) {}
    fn on_ticking_start(&mut self, _entity: &T) {}
    fn on_ticking_end(&mut self, _entity: &T) {}
    fn on_tracking_start(&mut self, _entity: &T) {}
    fn on_tracking_end(&mut self, _entity: &T) {}
    fn on_section_change(&mut self, _entity: &T) {}
    fn on_entities_loaded(&mut self, _pos: ChunkPos, _entities: &[Arc<T>]) {}
    fn on_entities_unloaded(&mut self, _pos: ChunkPos, _entities: &[Arc<T>]) {}
}

impl<T> LevelCallback<T> for () {}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Visibility {
    #[default]
    Hidden,
    Tracked,
    Ticking,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FullChunkStatus {
    Inaccessible,
    Full,
    BlockTicking,
    EntityTicking,
}

impl Visibility {
    pub fn is_accessible(self) -> bool {
        self != Self::Hidden
    }
    pub fn is_ticking(self) -> bool {
        self == Self::Ticking
    }
    pub fn from_full_chunk_status(status: FullChunkStatus) -> Self {
        match status {
            FullChunkStatus::Inaccessible => Self::Hidden,
            FullChunkStatus::Full | FullChunkStatus::BlockTicking => Self::Tracked,
            FullChunkStatus::EntityTicking => Self::Ticking,
        }
    }

    fn effective(self, entity: &impl EntityAccess) -> Self {
        if entity.is_always_ticking() {
            Self::Ticking
        } else {
            self
        }
    }
}

pub trait EntityTypeTest<T, U: ?Sized> {
    fn try_cast<'a>(&self, entity: &'a T) -> Option<&'a U>;
}

impl<T, U: ?Sized, F> EntityTypeTest<T, U> for F
where
    F: for<'a> Fn(&'a T) -> Option<&'a U>,
{
    fn try_cast<'a>(&self, entity: &'a T) -> Option<&'a U> {
        self(entity)
    }
}

pub trait UUIDLookup<T> {
    fn by_uuid(&self, uuid: Uuid) -> Option<&T>;
}

pub struct EntityLookup<T> {
    by_id: HashMap<i32, Arc<T>>,
    by_uuid: HashMap<Uuid, i32>,
    order: Vec<i32>,
}

impl<T> Default for EntityLookup<T> {
    fn default() -> Self {
        Self {
            by_id: HashMap::new(),
            by_uuid: HashMap::new(),
            order: Vec::new(),
        }
    }
}

impl<T: EntityAccess> EntityLookup<T> {
    pub fn add(&mut self, entity: Arc<T>) -> bool {
        let (id, uuid) = (entity.id(), entity.uuid());
        if self.by_id.contains_key(&id) || self.by_uuid.contains_key(&uuid) {
            return false;
        }
        self.by_id.insert(id, entity);
        self.by_uuid.insert(uuid, id);
        self.order.push(id);
        true
    }

    pub fn remove(&mut self, id: i32) -> Option<Arc<T>> {
        let entity = self.by_id.remove(&id)?;
        self.by_uuid.remove(&entity.uuid());
        self.order.retain(|&old| old != id);
        Some(entity)
    }

    pub fn by_id(&self, id: i32) -> Option<&T> {
        self.by_id.get(&id).map(Arc::as_ref)
    }
    pub fn all(&self) -> impl Iterator<Item = &T> {
        self.order.iter().filter_map(|&id| self.by_id(id))
    }
    pub fn count(&self) -> usize {
        self.by_id.len()
    }
}

impl<T: EntityAccess> UUIDLookup<T> for EntityLookup<T> {
    fn by_uuid(&self, uuid: Uuid) -> Option<&T> {
        self.by_id(*self.by_uuid.get(&uuid)?)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SectionPos(pub [i32; 3]);

impl SectionPos {
    pub fn from_block(position: [i32; 3]) -> Self {
        Self(position.map(|coord| coord >> 4))
    }
    pub fn chunk(self) -> ChunkPos {
        ChunkPos {
            x: self.0[0],
            z: self.0[2],
        }
    }

    pub fn packed(self) -> i64 {
        let [x, y, z] = self.0.map(i64::from);
        ((x & 0x3f_ffff) << 42) | ((z & 0x3f_ffff) << 20) | (y & 0xf_ffff)
    }

    pub fn from_packed(packed: i64) -> Self {
        Self([
            (packed >> 42) as i32,
            (packed << 44 >> 44) as i32,
            (packed << 22 >> 42) as i32,
        ])
    }
}

pub struct EntitySection<T> {
    status: Visibility,
    entities: Vec<Arc<T>>,
}

impl<T: EntityAccess> EntitySection<T> {
    pub fn new(status: Visibility) -> Self {
        Self {
            status,
            entities: Vec::new(),
        }
    }
    pub fn add(&mut self, entity: Arc<T>) {
        self.entities.push(entity);
    }
    pub fn remove(&mut self, id: i32) -> Option<Arc<T>> {
        let index = self.entities.iter().position(|entity| entity.id() == id)?;
        Some(self.entities.remove(index))
    }
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }
    pub fn len(&self) -> usize {
        self.entities.len()
    }
    pub fn status(&self) -> Visibility {
        self.status
    }
    pub fn update_chunk_status(&mut self, status: Visibility) -> Visibility {
        std::mem::replace(&mut self.status, status)
    }
    pub fn entities(&self) -> &[Arc<T>] {
        &self.entities
    }

    pub fn query(
        &self,
        bounds: &Aabb,
        mut visitor: impl FnMut(&T) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        for entity in &self.entities {
            let aabb = entity.bounding_box();
            if (0..3).all(|i| aabb.min[i] < bounds.max[i] && aabb.max[i] > bounds.min[i]) {
                visitor(entity)?;
            }
        }
        ControlFlow::Continue(())
    }
}

pub struct EntitySectionStorage<T> {
    sections: BTreeMap<i64, EntitySection<T>>,
}

impl<T> Default for EntitySectionStorage<T> {
    fn default() -> Self {
        Self {
            sections: BTreeMap::new(),
        }
    }
}

impl<T: EntityAccess> EntitySectionStorage<T> {
    pub const CHONKY_ENTITY_SEARCH_GRACE: i32 = 2;
    pub const MAX_NON_CHONKY_ENTITY_SIZE: i32 = 4;

    pub fn get_or_create(
        &mut self,
        position: SectionPos,
        initial: Visibility,
    ) -> &mut EntitySection<T> {
        self.sections
            .entry(position.packed())
            .or_insert_with(|| EntitySection::new(initial))
    }
    pub fn get(&self, position: SectionPos) -> Option<&EntitySection<T>> {
        self.sections.get(&position.packed())
    }
    pub fn remove(&mut self, position: SectionPos) {
        self.sections.remove(&position.packed());
    }
    pub fn count(&self) -> usize {
        self.sections.len()
    }
    pub fn all_entities(&self) -> impl Iterator<Item = &T> {
        self.sections
            .values()
            .flat_map(|section| section.entities().iter().map(Arc::as_ref))
    }

    fn chunk_range(pos: ChunkPos) -> std::ops::RangeInclusive<i64> {
        SectionPos([pos.x, 0, pos.z]).packed()..=SectionPos([pos.x, -1, pos.z]).packed()
    }
    pub fn in_chunk(&self, pos: ChunkPos) -> impl Iterator<Item = (SectionPos, &EntitySection<T>)> {
        self.sections
            .range(Self::chunk_range(pos))
            .map(|(&key, section)| (SectionPos::from_packed(key), section))
    }

    pub fn chunks(&self) -> BTreeSet<ChunkPos> {
        self.sections
            .keys()
            .map(|&key| SectionPos::from_packed(key).chunk())
            .collect()
    }

    pub fn for_each_accessible(
        &self,
        bounds: &Aabb,
        mut visitor: impl FnMut(&EntitySection<T>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let min = SectionPos::from_block(
            [
                bounds.min[0] - 2.0,
                bounds.min[1] - 4.0,
                bounds.min[2] - 2.0,
            ]
            .map(|v| v.floor() as i32),
        )
        .0;
        let max = SectionPos::from_block(
            [bounds.max[0] + 2.0, bounds.max[1], bounds.max[2] + 2.0].map(|v| v.floor() as i32),
        )
        .0;
        let low = SectionPos([min[0].max(-2_097_152), 0, 0]).packed();
        let high = SectionPos([max[0].min(2_097_151), -1, -1]).packed();
        if low > high || min[0] > 2_097_151 || max[0] < -2_097_152 {
            return ControlFlow::Continue(());
        }
        for (&key, section) in self.sections.range(low..=high) {
            let [_, y, z] = SectionPos::from_packed(key).0;
            if y >= min[1]
                && y <= max[1]
                && z >= min[2]
                && z <= max[2]
                && section.status().is_accessible()
                && !section.is_empty()
            {
                visitor(section)?;
            }
        }
        ControlFlow::Continue(())
    }

    pub fn query(
        &self,
        bounds: &Aabb,
        mut visitor: impl FnMut(&T) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.for_each_accessible(bounds, |section| section.query(bounds, &mut visitor))
    }
}

pub trait LevelEntityGetter<T: EntityAccess>: UUIDLookup<T> {
    fn by_id(&self, id: i32) -> Option<&T>;
    fn all<'a>(&'a self) -> impl Iterator<Item = &'a T>
    where
        T: 'a;
    fn query(&self, bounds: &Aabb, visitor: impl FnMut(&T) -> ControlFlow<()>) -> ControlFlow<()>;

    fn query_type<U: ?Sized>(
        &self,
        bounds: &Aabb,
        test: impl EntityTypeTest<T, U>,
        mut visitor: impl FnMut(&U) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.query(bounds, |entity| {
            test.try_cast(entity)
                .map_or(ControlFlow::Continue(()), &mut visitor)
        })
    }

    fn all_of_type<U: ?Sized>(
        &self,
        test: impl EntityTypeTest<T, U>,
        mut visitor: impl FnMut(&U) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        for entity in self.all().filter_map(|entity| test.try_cast(entity)) {
            visitor(entity)?;
        }
        ControlFlow::Continue(())
    }
}

pub struct LevelEntityGetterAdapter<'a, T> {
    pub visible: &'a EntityLookup<T>,
    pub sections: &'a EntitySectionStorage<T>,
}

impl<T: EntityAccess> UUIDLookup<T> for LevelEntityGetterAdapter<'_, T> {
    fn by_uuid(&self, uuid: Uuid) -> Option<&T> {
        self.visible.by_uuid(uuid)
    }
}

impl<T: EntityAccess> LevelEntityGetter<T> for LevelEntityGetterAdapter<'_, T> {
    fn by_id(&self, id: i32) -> Option<&T> {
        self.visible.by_id(id)
    }
    fn all<'a>(&'a self) -> impl Iterator<Item = &'a T>
    where
        T: 'a,
    {
        self.visible.all()
    }
    fn query(&self, bounds: &Aabb, visitor: impl FnMut(&T) -> ControlFlow<()>) -> ControlFlow<()> {
        self.sections.query(bounds, visitor)
    }
}

/// Iteration snapshots the insertion order. Mutations copy that order only
/// while a visitor holds a snapshot. Removed entries are skipped by live identity.
struct TickEntry<T>(Arc<T>);

pub struct EntityTickList<T> {
    order: Arc<Vec<Arc<TickEntry<T>>>>,
    entries: HashMap<i32, Arc<TickEntry<T>>>,
}

impl<T> Default for EntityTickList<T> {
    fn default() -> Self {
        Self {
            order: Arc::default(),
            entries: HashMap::new(),
        }
    }
}

impl<T: EntityAccess> EntityTickList<T> {
    pub fn add(&mut self, entity: Arc<T>) -> bool {
        let id = entity.id();
        if self.contains(id) {
            return false;
        }
        let entry = Arc::new(TickEntry(entity));
        self.entries.insert(id, Arc::clone(&entry));
        Arc::make_mut(&mut self.order).push(entry);
        true
    }
    pub fn remove(&mut self, id: i32) -> bool {
        let Some(removed) = self.entries.remove(&id) else {
            return false;
        };
        Arc::make_mut(&mut self.order).retain(|entry| !Arc::ptr_eq(entry, &removed));
        true
    }
    pub fn contains(&self, id: i32) -> bool {
        self.entries.contains_key(&id)
    }

    pub fn for_each(&mut self, mut visitor: impl FnMut(&Arc<T>, &mut Self)) {
        let snapshot = Arc::clone(&self.order);
        for entry in snapshot.iter() {
            if self
                .entries
                .get(&entry.0.id())
                .is_some_and(|live| Arc::ptr_eq(live, entry))
            {
                visitor(&entry.0, self);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChunkEntities<T> {
    pub pos: ChunkPos,
    pub entities: Vec<T>,
}

pub trait EntityPersistentStorage<T> {
    fn load_entities(&mut self, pos: ChunkPos) -> io::Result<ChunkEntities<Arc<T>>>;
    fn store_entities(&mut self, entities: ChunkEntities<Arc<T>>) -> io::Result<()>;
    fn flush(&mut self, _sync: bool) -> io::Result<()> {
        Ok(())
    }
    fn close(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub trait ChunkStatusUpdateListener {
    fn on_chunk_status_change(&mut self, pos: ChunkPos, status: FullChunkStatus);
}

#[path = "entity_managers.rs"]
mod managers;
pub use managers::{PersistentEntitySectionManager, TransientEntitySectionManager};
