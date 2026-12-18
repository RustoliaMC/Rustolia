//! Typed memory keys, saved values, live slots, and tracked positions.
use super::util::center;
use super::world::{BlockPos, EntityId, GlobalPos, Path, Uuid, Vec3, World, block_pos};
use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::marker::PhantomData;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryStatus {
    ValuePresent,
    ValueAbsent,
    Registered,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExpirableValue<T> {
    pub value: T,
    pub time_to_live: Option<i64>,
}

impl<T> ExpirableValue<T> {
    pub fn permanent(value: T) -> Self {
        Self {
            value,
            time_to_live: None,
        }
    }
    pub fn expiring(value: T, ticks: i64) -> Self {
        Self {
            value,
            time_to_live: Some(ticks),
        }
    }
    pub fn has_expired(&self) -> bool {
        self.time_to_live.is_some_and(|ttl| ttl <= 0)
    }
    pub fn tick(&mut self) {
        if let Some(ttl) = &mut self.time_to_live {
            *ttl = ttl.saturating_sub(1);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemorySlot<T>(Option<ExpirableValue<T>>);

impl<T> Default for MemorySlot<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> MemorySlot<T> {
    pub fn value(&self) -> Option<&T> {
        Some(&self.0.as_ref()?.value)
    }
    pub fn expirable_value(&self) -> Option<&ExpirableValue<T>> {
        self.0.as_ref()
    }
    pub fn set(&mut self, value: T) {
        self.0 = Some(ExpirableValue::permanent(value));
    }
    pub fn set_with_expiry(&mut self, value: T, ticks: i64) {
        self.0 = Some(if ticks == i64::MAX {
            ExpirableValue::permanent(value)
        } else {
            ExpirableValue::expiring(value, ticks)
        });
    }
    pub fn clear(&mut self) {
        self.0 = None;
    }
    pub fn has_value(&self) -> bool {
        self.0.is_some()
    }
    pub fn can_expire(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|value| value.time_to_live.is_some())
    }
    pub fn has_expired(&self) -> bool {
        self.0.as_ref().is_some_and(ExpirableValue::has_expired)
    }
    pub fn time_to_live(&self) -> i64 {
        self.0
            .as_ref()
            .and_then(|value| value.time_to_live)
            .unwrap_or(i64::MAX)
    }
    /// A value that reaches zero survives until the next tick.
    pub fn tick(&mut self) {
        if self.has_expired() {
            self.clear();
        } else if let Some(value) = &mut self.0 {
            value.tick();
        }
    }
}

#[derive(Debug)]
pub struct MemoryKey<T> {
    id: MemoryModuleType,
    value: PhantomData<fn() -> T>,
}

impl<T> Copy for MemoryKey<T> {}
impl<T> Clone for MemoryKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> MemoryKey<T> {
    pub const fn module(&self) -> MemoryModuleType {
        self.id
    }
}

macro_rules! memory_modules {
    ($($variant:ident, $constant:ident: $ty:ty = $name:literal, $serializable:tt;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum MemoryModuleType { $($variant,)* }

        impl MemoryModuleType {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            pub const fn id(self) -> &'static str {
                match self { $(Self::$variant => $name,)* }
            }
            pub const fn numeric_id(self) -> usize { self as usize }
            pub fn from_numeric_id(id: usize) -> Option<Self> { Self::ALL.get(id).copied() }
            pub fn by_id(id: &str) -> Option<Self> {
                match id { $($name => Some(Self::$variant),)* _ => None }
            }
            pub const fn can_serialize(self) -> bool {
                match self { $(Self::$variant => $serializable,)* }
            }
            fn encode(self, value: &dyn Any) -> Option<MemoryData> {
                match self { $(Self::$variant => encode_memory!($serializable, $ty, value),)* }
            }
            fn decode(self, value: MemoryData) -> Option<Erased> {
                match self { $(Self::$variant => decode_memory!($serializable, $ty, value),)* }
            }
            fn empty_collection(self, value: &dyn Any) -> bool {
                match self { $(Self::$variant => value.downcast_ref::<$ty>().is_some_and(EmptyCollection::empty_collection),)* }
            }
        }

        pub mod keys {
            use super::*;
            $(pub const $constant: MemoryKey<$ty> = MemoryKey { id: MemoryModuleType::$variant, value: PhantomData };)*
        }
    };
}

macro_rules! encode_memory {
    (true, $ty:ty, $value:expr) => {
        $value.downcast_ref::<$ty>().map(SavedMemory::encode)
    };
    (false, $ty:ty, $value:expr) => {
        None
    };
}

macro_rules! decode_memory {
    (true, $ty:ty, $value:expr) => {
        <$ty as SavedMemory>::decode($value).map(|value| Rc::new(value) as Erased)
    };
    (false, $ty:ty, $value:expr) => {
        None
    };
}

include!("memory_registry.rs");

#[derive(Clone, Debug, PartialEq)]
pub struct DamageSource {
    pub kind: String,
    pub attacker: Option<EntityId>,
    pub direct: Option<EntityId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpearStatus {
    Approach,
    Charging,
    Retreat,
}

trait EmptyCollection {
    fn empty_collection(&self) -> bool {
        false
    }
}
impl<T> EmptyCollection for Vec<T> {
    fn empty_collection(&self) -> bool {
        self.is_empty()
    }
}
impl<T> EmptyCollection for HashSet<T> {
    fn empty_collection(&self) -> bool {
        self.is_empty()
    }
}
macro_rules! scalar_memory {
    ($($ty:ty),*) => { $(impl EmptyCollection for $ty {})* };
}
scalar_memory!(
    (),
    bool,
    i32,
    i64,
    Uuid,
    GlobalPos,
    BlockPos,
    WalkTarget,
    PositionTracker,
    Path,
    Vec3,
    SpearStatus,
    NearestVisibleLivingEntities,
    DamageSource
);

type Erased = Rc<dyn Any>;

/// Registered live memory slots. Writes to unregistered keys have no effect.
#[derive(Clone, Default)]
pub struct MemoryMap {
    slots: BTreeMap<MemoryModuleType, MemorySlot<Erased>>,
}

impl MemoryMap {
    pub fn new(modules: impl IntoIterator<Item = MemoryModuleType>) -> Self {
        Self {
            slots: modules
                .into_iter()
                .map(|id| (id, MemorySlot::default()))
                .collect(),
        }
    }
    pub fn register(&mut self, id: MemoryModuleType) {
        self.slots.entry(id).or_default();
    }
    pub fn check(&self, id: MemoryModuleType, status: MemoryStatus) -> bool {
        self.slots.get(&id).is_some_and(|slot| match status {
            MemoryStatus::Registered => true,
            MemoryStatus::ValuePresent => slot.has_value(),
            MemoryStatus::ValueAbsent => !slot.has_value(),
        })
    }
    pub fn get<T: 'static>(&self, key: MemoryKey<T>) -> Option<&T> {
        self.slots.get(&key.id)?.value()?.downcast_ref()
    }
    pub(crate) fn share<T: 'static>(&self, key: MemoryKey<T>) -> Option<Rc<T>> {
        let value = self.slots.get(&key.id)?.value()?.clone();
        Rc::downcast(value).ok()
    }
    pub fn time_to_live(&self, id: MemoryModuleType) -> Option<i64> {
        self.slots.get(&id).map(MemorySlot::time_to_live)
    }
    pub fn set<T: 'static>(&mut self, key: MemoryKey<T>, value: T) {
        self.set_optional(key, Some(value));
    }
    pub fn set_optional<T: 'static>(&mut self, key: MemoryKey<T>, value: Option<T>) {
        self.write(
            key.id,
            value.map(|value| ExpirableValue::permanent(Rc::new(value) as Erased)),
        );
    }
    pub fn set_with_expiry<T: 'static>(&mut self, key: MemoryKey<T>, value: T, ticks: i64) {
        self.write(
            key.id,
            Some(ExpirableValue::expiring(Rc::new(value) as Erased, ticks)),
        );
    }
    pub fn erase<T>(&mut self, key: MemoryKey<T>) {
        self.write(key.id, None);
    }
    fn write(&mut self, id: MemoryModuleType, value: Option<ExpirableValue<Erased>>) {
        if let Some(slot) = self.slots.get_mut(&id) {
            match value {
                Some(value) if !id.empty_collection(&*value.value) => {
                    slot.set_with_expiry(value.value, value.time_to_live.unwrap_or(i64::MAX));
                }
                _ => slot.clear(),
            }
        }
    }
    pub fn tick(&mut self) {
        for slot in self.slots.values_mut() {
            slot.tick();
        }
    }
    pub fn pack(&self) -> PackedMemoryMap {
        PackedMemoryMap(
            self.slots
                .iter()
                .filter_map(|(&id, slot)| {
                    (id.can_serialize()).then_some((id, slot.expirable_value()?.clone()))
                })
                .collect(),
        )
    }
    pub fn restore(&mut self, packed: &PackedMemoryMap) {
        for (&id, value) in &packed.0 {
            self.write(id, Some(value.clone()));
        }
    }
}

/// A value accepted by a vanilla memory codec. Container formats can map these
/// payloads to their native representations of names, positions, and integers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MemoryData {
    Unit,
    Boolean(bool),
    Int(i32),
    Long(i64),
    Uuid(Uuid),
    BlockPosition(BlockPos),
    GlobalPosition(GlobalPos),
    GlobalPositions(Vec<GlobalPos>),
}

trait SavedMemory: Sized {
    fn encode(&self) -> MemoryData;
    fn decode(value: MemoryData) -> Option<Self>;
}

impl SavedMemory for () {
    fn encode(&self) -> MemoryData {
        MemoryData::Unit
    }
    fn decode(value: MemoryData) -> Option<Self> {
        (value == MemoryData::Unit).then_some(())
    }
}

macro_rules! saved_values {
    ($($variant:ident: $type:ty),*) => {
        $(impl SavedMemory for $type {
            fn encode(&self) -> MemoryData { MemoryData::$variant(self.clone()) }
            fn decode(value: MemoryData) -> Option<Self> {
                if let MemoryData::$variant(value) = value { Some(value) } else { None }
            }
        })*
    };
}

saved_values!(Boolean: bool, Int: i32, Long: i64, Uuid: Uuid, BlockPosition: BlockPos, GlobalPosition: GlobalPos, GlobalPositions: Vec<GlobalPos>);

impl SavedMemory for HashSet<GlobalPos> {
    fn encode(&self) -> MemoryData {
        let mut positions: Vec<_> = self.iter().cloned().collect();
        positions.sort_unstable_by(|a, b| (&a.dimension, a.pos).cmp(&(&b.dimension, b.pos)));
        MemoryData::GlobalPositions(positions)
    }
    fn decode(value: MemoryData) -> Option<Self> {
        Some(Vec::<GlobalPos>::decode(value)?.into_iter().collect())
    }
}

/// Immutable memory values with their optional saved TTLs.
#[derive(Clone, Default)]
pub struct PackedMemoryMap(BTreeMap<MemoryModuleType, ExpirableValue<Erased>>);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackedMemoryError {
    Duplicate(MemoryModuleType),
    MissingCodec(MemoryModuleType),
    UnknownKey(String),
    InvalidValue(MemoryModuleType),
}

impl PackedMemoryMap {
    pub const EMPTY: Self = Self(BTreeMap::new());
    pub fn insert<T: 'static>(
        &mut self,
        key: MemoryKey<T>,
        value: ExpirableValue<T>,
    ) -> Result<(), PackedMemoryError> {
        match self.0.entry(key.id) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(ExpirableValue {
                    value: Rc::new(value.value),
                    time_to_live: value.time_to_live,
                });
                Ok(())
            }
            std::collections::btree_map::Entry::Occupied(_) => {
                Err(PackedMemoryError::Duplicate(key.id))
            }
        }
    }
    pub fn encode(
        &self,
    ) -> Result<BTreeMap<&'static str, ExpirableValue<MemoryData>>, PackedMemoryError> {
        self.0
            .iter()
            .map(|(&id, value)| {
                if !id.can_serialize() {
                    return Err(PackedMemoryError::MissingCodec(id));
                }
                let data = id
                    .encode(&*value.value)
                    .ok_or(PackedMemoryError::InvalidValue(id))?;
                Ok((
                    id.id(),
                    ExpirableValue {
                        value: data,
                        time_to_live: value.time_to_live,
                    },
                ))
            })
            .collect()
    }

    pub fn decode<I, S>(values: I) -> Result<Self, PackedMemoryError>
    where
        I: IntoIterator<Item = (S, ExpirableValue<MemoryData>)>,
        S: AsRef<str>,
    {
        let mut map = Self::default();
        for (key, value) in values {
            let id = MemoryModuleType::by_id(key.as_ref())
                .ok_or_else(|| PackedMemoryError::UnknownKey(key.as_ref().to_owned()))?;
            if !id.can_serialize() {
                return Err(PackedMemoryError::MissingCodec(id));
            }
            let data = id
                .decode(value.value)
                .ok_or(PackedMemoryError::InvalidValue(id))?;
            if map
                .0
                .insert(
                    id,
                    ExpirableValue {
                        value: data,
                        time_to_live: value.time_to_live,
                    },
                )
                .is_some()
            {
                return Err(PackedMemoryError::Duplicate(id));
            }
        }
        Ok(map)
    }

    pub fn get<T: 'static>(&self, key: MemoryKey<T>) -> Option<ExpirableValue<&T>> {
        let value = self.0.get(&key.id)?;
        Some(ExpirableValue {
            value: value.value.downcast_ref()?,
            time_to_live: value.time_to_live,
        })
    }
    pub fn iter(&self) -> impl Iterator<Item = (MemoryModuleType, ExpirableValue<&dyn Any>)> {
        self.0.iter().map(|(&id, value)| {
            (
                id,
                ExpirableValue {
                    value: &*value.value,
                    time_to_live: value.time_to_live,
                },
            )
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct NearestVisibleLivingEntities {
    nearby: Vec<EntityId>,
    cache: RefCell<HashMap<EntityId, bool>>,
}

impl NearestVisibleLivingEntities {
    pub fn new(nearest_first: Vec<EntityId>) -> Self {
        Self {
            nearby: nearest_first,
            cache: RefCell::default(),
        }
    }
    pub fn empty() -> Self {
        Self::default()
    }
    pub fn nearby_entities(&self) -> &[EntityId] {
        &self.nearby
    }
    pub fn test_visibility(&self, entity: EntityId, test: impl FnOnce(EntityId) -> bool) -> bool {
        if let Some(result) = self.cache.borrow().get(&entity).copied() {
            return result;
        }
        let result = test(entity);
        self.cache.borrow_mut().insert(entity, result);
        result
    }
    pub fn find<'a>(
        &'a self,
        mut filter: impl FnMut(EntityId) -> bool + 'a,
        mut visible: impl FnMut(EntityId) -> bool + 'a,
    ) -> impl Iterator<Item = EntityId> + 'a {
        self.nearby
            .iter()
            .copied()
            .filter(move |&id| filter(id) && self.test_visibility(id, &mut visible))
    }
    pub fn find_closest(
        &self,
        filter: impl FnMut(EntityId) -> bool,
        visible: impl FnMut(EntityId) -> bool,
    ) -> Option<EntityId> {
        self.find(filter, visible).next()
    }
    pub fn find_with_list(
        &self,
        filter: impl FnMut(EntityId) -> bool,
        visible: impl FnMut(EntityId) -> bool,
    ) -> Vec<EntityId> {
        self.find(filter, visible).collect()
    }
    pub fn contains_matching(
        &self,
        filter: impl FnMut(EntityId) -> bool,
        visible: impl FnMut(EntityId) -> bool,
    ) -> bool {
        self.find_closest(filter, visible).is_some()
    }
    pub fn contains(&self, id: EntityId, visible: impl FnOnce(EntityId) -> bool) -> bool {
        self.nearby.contains(&id) && self.test_visibility(id, visible)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionTracker {
    Block(BlockPos),
    Entity { id: EntityId, track_eye: bool },
}

impl PositionTracker {
    pub fn position(self, world: &dyn World) -> Option<Vec3> {
        match self {
            Self::Block(pos) => Some(center(pos)),
            Self::Entity { id, track_eye } => {
                let entity = world.entity(id)?;
                Some(if track_eye { entity.eyes() } else { entity.pos })
            }
        }
    }
    pub fn block_position(self, world: &dyn World) -> Option<BlockPos> {
        match self {
            Self::Block(pos) => Some(pos),
            Self::Entity { id, .. } => Some(block_pos(world.entity(id)?.pos)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkTarget {
    pub target: PositionTracker,
    pub speed_modifier: f32,
    pub close_enough_distance: i32,
}
impl WalkTarget {
    pub fn new(target: PositionTracker, speed_modifier: f32, close_enough_distance: i32) -> Self {
        Self {
            target,
            speed_modifier,
            close_enough_distance,
        }
    }
    pub fn block(pos: BlockPos, speed: f32, distance: i32) -> Self {
        Self::new(PositionTracker::Block(pos), speed, distance)
    }
    pub fn position(pos: Vec3, speed: f32, distance: i32) -> Self {
        Self::block(block_pos(pos), speed, distance)
    }
    pub fn entity(id: EntityId, speed: f32, distance: i32) -> Self {
        Self::new(
            PositionTracker::Entity {
                id,
                track_eye: false,
            },
            speed,
            distance,
        )
    }
}
