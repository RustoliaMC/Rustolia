//! Indexed collections, identity maps and local caches.

use std::any::{Any, TypeId};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

/// A list and deque backed by a growable ring buffer.
#[derive(Clone, Debug)]
pub struct ArrayListDeque<T> {
    ring: VecDeque<T>,
    capacity: usize,
}

impl<T: PartialEq> PartialEq for ArrayListDeque<T> {
    fn eq(&self, other: &Self) -> bool {
        self.ring == other.ring
    }
}
impl<T: Eq> Eq for ArrayListDeque<T> {}

impl<T> Default for ArrayListDeque<T> {
    fn default() -> Self {
        Self::with_capacity(1)
    }
}

impl<T> ArrayListDeque<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            ring: VecDeque::with_capacity(capacity),
            capacity,
        }
    }
    pub fn capacity(&self) -> usize {
        self.capacity
    }
    pub fn len(&self) -> usize {
        self.ring.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.ring.iter()
    }
    pub fn clear(&mut self) {
        self.ring.clear();
    }
    pub fn remove_if(&mut self, mut filter: impl FnMut(&T) -> bool) -> bool {
        let old = self.len();
        self.ring.retain(|value| !filter(value));
        self.len() != old
    }
    pub fn replace_all(&mut self, mut transform: impl FnMut(&mut T)) {
        self.ring.iter_mut().for_each(&mut transform);
    }
    pub fn reversed(&mut self) -> ReversedDeque<'_, T> {
        ReversedDeque(self)
    }
}

pub trait ListAndDeque<T> {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn get(&self, index: usize) -> Option<&T>;
    fn set(&mut self, index: usize, value: T) -> Result<T, T>;
    fn insert(&mut self, index: usize, value: T) -> Result<(), T>;
    fn remove(&mut self, index: usize) -> Option<T>;
    fn push_front(&mut self, value: T) {
        let _ = self.insert(0, value);
    }
    fn push_back(&mut self, value: T) {
        let _ = self.insert(self.len(), value);
    }
    fn pop_front(&mut self) -> Option<T> {
        self.remove(0)
    }
    fn pop_back(&mut self) -> Option<T> {
        self.remove(self.len().checked_sub(1)?)
    }
    fn front(&self) -> Option<&T> {
        self.get(0)
    }
    fn back(&self) -> Option<&T> {
        self.get(self.len().checked_sub(1)?)
    }

    fn remove_first_occurrence(&mut self, value: &T) -> bool
    where
        T: PartialEq,
    {
        (0..self.len())
            .find(|&i| self.get(i) == Some(value))
            .and_then(|i| self.remove(i))
            .is_some()
    }
    fn remove_last_occurrence(&mut self, value: &T) -> bool
    where
        T: PartialEq,
    {
        (0..self.len())
            .rev()
            .find(|&i| self.get(i) == Some(value))
            .and_then(|i| self.remove(i))
            .is_some()
    }
}
impl<T> ListAndDeque<T> for ArrayListDeque<T> {
    fn len(&self) -> usize {
        self.ring.len()
    }
    fn get(&self, index: usize) -> Option<&T> {
        self.ring.get(index)
    }
    fn set(&mut self, index: usize, value: T) -> Result<T, T> {
        let Some(slot) = self.ring.get_mut(index) else {
            return Err(value);
        };
        Ok(std::mem::replace(slot, value))
    }
    fn insert(&mut self, index: usize, value: T) -> Result<(), T> {
        if index > self.len() {
            return Err(value);
        }
        if self.len() == self.capacity {
            let increase = (self.capacity / 2).max(1);
            if self.ring.try_reserve_exact(increase).is_err() {
                return Err(value);
            }
            self.capacity += increase;
        }
        self.ring.insert(index, value);
        Ok(())
    }
    fn remove(&mut self, index: usize) -> Option<T> {
        self.ring.remove(index)
    }
}

pub struct ReversedDeque<'a, T>(&'a mut ArrayListDeque<T>);
impl<T> ReversedDeque<'_, T> {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.0.iter().rev()
    }
    pub fn reversed(&mut self) -> &mut ArrayListDeque<T> {
        self.0
    }
    fn position(&self, index: usize) -> Option<usize> {
        self.len().checked_sub(index)?.checked_sub(1)
    }
}
impl<T> ListAndDeque<T> for ReversedDeque<'_, T> {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn get(&self, index: usize) -> Option<&T> {
        self.0.get(self.position(index)?)
    }
    fn set(&mut self, index: usize, value: T) -> Result<T, T> {
        let Some(index) = self.position(index) else {
            return Err(value);
        };
        self.0.set(index, value)
    }
    fn insert(&mut self, index: usize, value: T) -> Result<(), T> {
        let Some(index) = self.len().checked_sub(index) else {
            return Err(value);
        };
        self.0.insert(index, value)
    }
    fn remove(&mut self, index: usize) -> Option<T> {
        self.0.remove(self.position(index)?)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutOfBoundsStrategy {
    Zero,
    Wrap,
    Clamp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdMapError {
    Empty,
    Duplicate(i32),
    NonContinuous(i32),
}

pub struct ByIdMap<T>(IdMapStorage<T>);
enum IdMapStorage<T> {
    Sparse(HashMap<i32, T>, T),
    Continuous(Vec<T>, OutOfBoundsStrategy),
}

impl<T> ByIdMap<T> {
    pub fn sparse(
        values: impl IntoIterator<Item = T>,
        id: impl Fn(&T) -> i32,
        fallback: T,
    ) -> Result<Self, IdMapError> {
        let mut map = HashMap::new();
        for value in values {
            let key = id(&value);
            if map.insert(key, value).is_some() {
                return Err(IdMapError::Duplicate(key));
            }
        }
        if map.is_empty() {
            return Err(IdMapError::Empty);
        }
        Ok(Self(IdMapStorage::Sparse(map, fallback)))
    }

    pub fn continuous(
        values: Vec<T>,
        id: impl Fn(&T) -> i32,
        strategy: OutOfBoundsStrategy,
    ) -> Result<Self, IdMapError> {
        if values.is_empty() {
            return Err(IdMapError::Empty);
        }
        let mut sorted: Vec<Option<T>> = (0..values.len()).map(|_| None).collect();
        for value in values {
            let key = id(&value);
            let slot = usize::try_from(key)
                .ok()
                .and_then(|index| sorted.get_mut(index))
                .ok_or(IdMapError::NonContinuous(key))?;
            if slot.replace(value).is_some() {
                return Err(IdMapError::Duplicate(key));
            }
        }
        let sorted = sorted
            .into_iter()
            .enumerate()
            .map(|(i, v)| v.ok_or(IdMapError::NonContinuous(i as i32)))
            .collect::<Result<_, _>>()?;
        Ok(Self(IdMapStorage::Continuous(sorted, strategy)))
    }

    pub fn get(&self, id: i32) -> &T {
        match &self.0 {
            IdMapStorage::Sparse(values, fallback) => values.get(&id).unwrap_or(fallback),
            IdMapStorage::Continuous(values, strategy) => {
                let id = i64::from(id);
                let len = values.len() as i64;
                let index = match strategy {
                    OutOfBoundsStrategy::Zero if !(0..len).contains(&id) => 0,
                    OutOfBoundsStrategy::Zero => id,
                    OutOfBoundsStrategy::Wrap => id.rem_euclid(len),
                    OutOfBoundsStrategy::Clamp => id.clamp(0, len - 1),
                };
                &values[index as usize]
            }
        }
    }
}

/// The identity is the allocation shared by clones of an Arc.
pub struct CrudeIncrementalIntIdentityHashBiMap<T> {
    slots: Vec<Option<(Arc<T>, usize)>>,
    by_id: Vec<Option<Arc<T>>>,
    next_id: usize,
    len: usize,
}

impl<T> Clone for CrudeIncrementalIntIdentityHashBiMap<T> {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            by_id: self.by_id.clone(),
            next_id: self.next_id,
            len: self.len,
        }
    }
}

impl<T> CrudeIncrementalIntIdentityHashBiMap<T> {
    pub fn new(initial_capacity: usize) -> Result<Self, std::collections::TryReserveError> {
        let capacity = (initial_capacity as f32 / 0.8) as usize;
        let mut map = Self {
            slots: Vec::new(),
            by_id: Vec::new(),
            next_id: 0,
            len: 0,
        };
        map.grow(capacity.max(2))?;
        Ok(map)
    }
    fn start(key: &Arc<T>, capacity: usize) -> usize {
        let mut hash = Arc::as_ptr(key) as usize as u32;
        hash ^= hash >> 16;
        hash = hash.wrapping_mul(0x85ebca6b);
        hash ^= hash >> 13;
        hash = hash.wrapping_mul(0xc2b2ae35);
        hash ^= hash >> 16;
        (hash & 0x7fff_ffff) as usize % capacity
    }
    fn probe(slots: &[Option<(Arc<T>, usize)>], key: &Arc<T>) -> impl Iterator<Item = usize> {
        let start = Self::start(key, slots.len());
        (start..slots.len()).chain(0..start)
    }
    fn grow(&mut self, capacity: usize) -> Result<(), std::collections::TryReserveError> {
        let mut slots = Vec::new();
        slots.try_reserve_exact(capacity)?;
        self.by_id.try_reserve_exact(capacity - self.by_id.len())?;
        slots.resize_with(capacity, || None);
        self.by_id.resize_with(capacity, || None);
        for (key, id) in self.slots.drain(..).flatten() {
            let index = Self::probe(&slots, &key)
                .find(|&i| slots[i].is_none())
                .expect("growing table has free slots");
            slots[index] = Some((key, id));
        }
        self.slots = slots;
        Ok(())
    }
    pub fn get_id(&self, key: &Arc<T>) -> Option<usize> {
        for index in Self::probe(&self.slots, key) {
            let (found, id) = self.slots[index].as_ref()?;
            if Arc::ptr_eq(found, key) {
                return Some(*id);
            }
        }
        None
    }
    pub fn by_id(&self, id: usize) -> Option<&Arc<T>> {
        self.by_id.get(id)?.as_ref()
    }
    pub fn add(&mut self, key: Arc<T>) -> Result<usize, std::collections::TryReserveError> {
        while self.by_id(self.next_id).is_some() {
            self.next_id += 1;
        }
        let id = self.next_id;
        self.add_mapping(key, id)?;
        Ok(id)
    }
    pub fn add_mapping(
        &mut self,
        key: Arc<T>,
        id: usize,
    ) -> Result<(), std::collections::TryReserveError> {
        let needed = id.saturating_add(1);
        if needed > self.slots.len()
            || self.len.max(id) as f32 + 1.0 >= self.slots.len() as f32 * 0.8
        {
            let mut capacity = self.slots.len().saturating_mul(2);
            while capacity < needed {
                capacity = capacity.saturating_mul(2);
            }
            self.grow(capacity)?;
        }
        let index = Self::probe(&self.slots, &key)
            .find(|&i| self.slots[i].is_none())
            .expect("table has free slots");
        self.by_id[id] = Some(Arc::clone(&key));
        self.slots[index] = Some((key, id));
        self.len += 1;
        if id == self.next_id {
            self.next_id += 1;
        }
        Ok(())
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = &Arc<T>> {
        self.by_id.iter().filter_map(Option::as_ref)
    }
    pub fn clear(&mut self) {
        self.slots.fill(None);
        self.by_id.fill(None);
        self.next_id = 0;
        self.len = 0;
    }
}

#[derive(Clone)]
pub struct SortedArraySet<T, C = fn(&T, &T) -> Ordering> {
    values: Vec<T>,
    compare: C,
}

impl<T: Ord> Default for SortedArraySet<T> {
    fn default() -> Self {
        Self::with_comparator(10, T::cmp)
    }
}

impl<T, C: Fn(&T, &T) -> Ordering> SortedArraySet<T, C> {
    pub fn with_comparator(capacity: usize, compare: C) -> Self {
        Self {
            values: Vec::with_capacity(capacity),
            compare,
        }
    }
    fn search(&self, value: &T) -> Result<usize, usize> {
        self.values
            .binary_search_by(|probe| (self.compare)(probe, value))
    }
    pub fn add(&mut self, value: T) -> bool {
        let Err(index) = self.search(&value) else {
            return false;
        };
        self.values.insert(index, value);
        true
    }
    pub fn add_or_get(&mut self, value: T) -> &T {
        let index = self.search(&value).unwrap_or_else(|index| {
            self.values.insert(index, value);
            index
        });
        &self.values[index]
    }
    pub fn replace(&mut self, value: T) -> Option<T> {
        match self.search(&value) {
            Ok(index) => Some(std::mem::replace(&mut self.values[index], value)),
            Err(index) => {
                self.values.insert(index, value);
                None
            }
        }
    }
    pub fn get(&self, value: &T) -> Option<&T> {
        self.values.get(self.search(value).ok()?)
    }
    pub fn remove(&mut self, value: &T) -> Option<T> {
        self.search(value)
            .ok()
            .map(|index| self.values.remove(index))
    }
    pub fn remove_if(&mut self, mut filter: impl FnMut(&T) -> bool) -> bool {
        let length = self.values.len();
        self.values.retain(|value| !filter(value));
        self.values.len() != length
    }
    pub fn first(&self) -> Option<&T> {
        self.values.first()
    }
    pub fn last(&self) -> Option<&T> {
        self.values.last()
    }
    pub fn as_slice(&self) -> &[T] {
        &self.values
    }
    pub fn clear(&mut self) {
        self.values.clear();
    }
}

pub struct SequencedPriorityIterator<T> {
    queues: BTreeMap<i32, VecDeque<T>>,
    done: bool,
}

impl<T> Default for SequencedPriorityIterator<T> {
    fn default() -> Self {
        Self {
            queues: BTreeMap::new(),
            done: false,
        }
    }
}

impl<T> SequencedPriorityIterator<T> {
    pub fn add(&mut self, data: T, priority: i32) {
        self.queues.entry(priority).or_default().push_back(data);
    }
}

impl<T> Iterator for SequencedPriorityIterator<T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        if self.done {
            return None;
        }
        let Some(mut highest) = self.queues.last_entry() else {
            self.done = true;
            return None;
        };
        let item = highest.get_mut().pop_front();
        if highest.get().is_empty() {
            highest.remove();
        }
        item
    }
}

pub struct SingleKeyCache<K, V, F> {
    compute: F,
    cached: Option<(K, V)>,
}

impl<K: Eq, V, F: FnMut(&K) -> V> SingleKeyCache<K, V, F> {
    pub fn new(compute: F) -> Self {
        Self {
            compute,
            cached: None,
        }
    }
    pub fn get_value(&mut self, key: K) -> &V {
        if self
            .cached
            .as_ref()
            .is_some_and(|(cached, _)| cached != &key)
        {
            self.cached = None;
        }
        &self
            .cached
            .get_or_insert_with(|| {
                let value = (self.compute)(&key);
                (key, value)
            })
            .1
    }
}

#[derive(Clone, Debug)]
pub struct StaticCache2D<T> {
    min_x: i32,
    min_z: i32,
    width: usize,
    height: usize,
    values: Vec<T>,
}

impl<T> StaticCache2D<T> {
    pub fn create(
        x: i32,
        z: i32,
        range: i32,
        initialize: impl FnMut(i32, i32) -> T,
    ) -> Option<Self> {
        let side = usize::try_from(range)
            .ok()?
            .checked_mul(2)?
            .checked_add(1)?;
        Self::from_bounds(
            x.checked_sub(range)?,
            z.checked_sub(range)?,
            side,
            side,
            initialize,
        )
    }
    pub fn from_bounds(
        min_x: i32,
        min_z: i32,
        width: usize,
        height: usize,
        mut initialize: impl FnMut(i32, i32) -> T,
    ) -> Option<Self> {
        min_x.checked_add(i32::try_from(width.saturating_sub(1)).ok()?)?;
        min_z.checked_add(i32::try_from(height.saturating_sub(1)).ok()?)?;
        let mut values = Vec::new();
        values.try_reserve_exact(width.checked_mul(height)?).ok()?;
        for x in 0..width {
            for z in 0..height {
                values.push(initialize(min_x + x as i32, min_z + z as i32));
            }
        }
        Some(Self {
            min_x,
            min_z,
            width,
            height,
            values,
        })
    }
    pub fn get(&self, x: i32, z: i32) -> Option<&T> {
        let x = usize::try_from(i64::from(x) - i64::from(self.min_x)).ok()?;
        let z = usize::try_from(i64::from(z) - i64::from(self.min_z)).ok()?;
        if x >= self.width || z >= self.height {
            return None;
        }
        self.values.get(x * self.height + z)
    }
    pub fn contains(&self, x: i32, z: i32) -> bool {
        self.get(x, z).is_some()
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.values.iter()
    }
    pub fn map<U>(&self, mut transform: impl FnMut(&T, i32, i32) -> U) -> StaticCache2D<U> {
        let values = self
            .values
            .iter()
            .enumerate()
            .map(|(index, value)| {
                transform(
                    value,
                    self.min_x + (index / self.height) as i32,
                    self.min_z + (index % self.height) as i32,
                )
            })
            .collect();
        StaticCache2D {
            min_x: self.min_x,
            min_z: self.min_z,
            width: self.width,
            height: self.height,
            values,
        }
    }
}

/// Java class membership can be modeled with caller-provided projections.
#[derive(Clone, Debug, Default)]
pub struct ClassInstanceMultiMap<T> {
    instances: Vec<T>,
}

impl<T> ClassInstanceMultiMap<T> {
    pub fn add(&mut self, value: T) {
        self.instances.push(value);
    }
    pub fn find<'a, U: ?Sized + 'a>(
        &'a self,
        project: impl Fn(&T) -> Option<&U>,
    ) -> impl Iterator<Item = &'a U> {
        self.instances.iter().filter_map(project)
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.instances.iter()
    }
    pub fn remove(&mut self, value: &T) -> bool
    where
        T: PartialEq,
    {
        let Some(index) = self.instances.iter().position(|entry| entry == value) else {
            return false;
        };
        self.instances.remove(index);
        true
    }
}

/// Rust has no class inheritance. Supply ancestors in nearest-first order.
#[derive(Default)]
pub struct ClassTreeIdRegistry {
    ids: HashMap<TypeId, i32>,
}

impl ClassTreeIdRegistry {
    pub const NO_ID_VALUE: i32 = -1;
    pub fn last_id<T: Any>(&self, ancestors: &[TypeId]) -> i32 {
        std::iter::once(TypeId::of::<T>())
            .chain(ancestors.iter().copied())
            .find_map(|class| self.ids.get(&class).copied())
            .unwrap_or(Self::NO_ID_VALUE)
    }
    pub fn count<T: Any>(&self, ancestors: &[TypeId]) -> i32 {
        self.last_id::<T>(ancestors).wrapping_add(1)
    }
    pub fn define<T: Any>(&mut self, ancestors: &[TypeId]) -> i32 {
        let id = self.count::<T>(ancestors);
        self.ids.insert(TypeId::of::<T>(), id);
        id
    }
}

pub struct EncoderCache<K, V> {
    max_entries: usize,
    entries: VecDeque<(K, V)>,
}

impl<K: Eq, V: Clone> EncoderCache<K, V> {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries,
            entries: VecDeque::new(),
        }
    }
    /// The key contains codec identity, input, ops and any relevant obfuscation level.
    pub fn encode(&mut self, key: K, resolve: impl FnOnce(&K) -> V) -> V {
        if let Some(index) = self.entries.iter().position(|(entry, _)| entry == &key) {
            let entry = self
                .entries
                .remove(index)
                .expect("position comes from the same deque");
            let value = entry.1.clone();
            self.entries.push_back(entry);
            return value;
        }
        let value = resolve(&key);
        if self.max_entries != 0 {
            if self.entries.len() == self.max_entries {
                self.entries.pop_front();
            }
            self.entries.push_back((key, value.clone()));
        }
        value
    }
}
