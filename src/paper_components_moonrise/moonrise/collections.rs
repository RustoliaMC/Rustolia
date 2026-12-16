use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, ThreadId},
};

fn identity<T>(value: &Rc<T>) -> *const T {
    Rc::as_ptr(value)
}

fn reserve_capacity<T>(values: &mut Vec<T>, capacity: usize) {
    if capacity > values.capacity() {
        values.reserve_exact(capacity - values.len());
    }
}

fn grow_full<T>(values: &mut Vec<T>, minimum: usize) {
    if values.len() == values.capacity() {
        let capacity = minimum.max(values.len() * 2);
        reserve_capacity(values, capacity);
    }
}

fn clone_with_capacity<T: Clone>(values: &[T], capacity: usize) -> Vec<T> {
    let mut copy = Vec::with_capacity(capacity);
    copy.extend_from_slice(values);
    copy
}

pub struct ReferenceList<T> {
    indices: HashMap<*const T, usize>,
    values: Vec<Rc<T>>,
}

impl<T> Default for ReferenceList<T> {
    fn default() -> Self {
        Self {
            indices: HashMap::new(),
            values: Vec::new(),
        }
    }
}

impl<T> Clone for ReferenceList<T> {
    fn clone(&self) -> Self {
        Self {
            indices: self.indices.clone(),
            values: clone_with_capacity(&self.values, self.values.capacity()),
        }
    }
}

impl<T> ReferenceList<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            values: Vec::with_capacity(capacity),
            ..Self::default()
        }
    }

    pub fn add(&mut self, value: Rc<T>) -> bool {
        let std::collections::hash_map::Entry::Vacant(entry) = self.indices.entry(identity(&value))
        else {
            return false;
        };
        grow_full(&mut self.values, 4);
        entry.insert(self.values.len());
        self.values.push(value);
        true
    }

    pub fn contains(&self, value: &Rc<T>) -> bool {
        self.indices.contains_key(&identity(value))
    }

    pub fn remove(&mut self, value: &Rc<T>) -> bool {
        let Some(index) = self.indices.remove(&identity(value)) else {
            return false;
        };
        self.values.swap_remove(index);
        if let Some(moved) = self.values.get(index) {
            self.indices.insert(identity(moved), index);
        }
        true
    }

    pub fn as_slice(&self) -> &[Rc<T>] {
        &self.values
    }

    pub fn size(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get_checked(&self, index: usize) -> &Rc<T> {
        &self.values[index]
    }

    pub fn get_unchecked(&self, index: usize) -> Option<&Rc<T>> {
        assert!(index < self.values.capacity());
        self.values.get(index)
    }

    pub fn get_raw_data_unchecked(&self) -> Vec<Option<&Rc<T>>> {
        (0..self.values.capacity())
            .map(|index| self.values.get(index))
            .collect()
    }

    pub fn get_raw_data(&self) -> Vec<Option<&Rc<T>>> {
        self.get_raw_data_unchecked()
    }

    pub fn copy(&self) -> Self {
        self.clone()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Rc<T>> {
        self.into_iter()
    }

    pub fn iter_mut(&mut self) -> ReferenceListIter<'_, T> {
        ReferenceListIter {
            list: self,
            next_index: 0,
            last: None,
        }
    }

    pub fn clear(&mut self) {
        self.indices.clear();
        self.values.clear();
    }
}

impl<'a, T> IntoIterator for &'a ReferenceList<T> {
    type Item = &'a Rc<T>;
    type IntoIter = std::slice::Iter<'a, Rc<T>>;

    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}

pub struct ReferenceListIter<'a, T> {
    list: &'a mut ReferenceList<T>,
    next_index: usize,
    last: Option<Rc<T>>,
}

impl<T> ReferenceListIter<'_, T> {
    pub fn has_next(&self) -> bool {
        self.next_index < self.list.size()
    }

    pub fn remove_last(&mut self) -> Option<bool> {
        let last = self.last.take()?;
        self.next_index -= 1;
        Some(self.list.remove(&last))
    }
}

impl<T> Iterator for ReferenceListIter<'_, T> {
    type Item = Rc<T>;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.list.values.get(self.next_index)?;
        self.next_index += 1;
        self.last = Some(Rc::clone(value));
        Some(Rc::clone(value))
    }
}

/// Primitive lists use unordered, swap-with-last removal.
#[derive(Debug)]
pub struct PrimitiveList<T> {
    values: Vec<T>,
    indices: HashMap<T, usize>,
    raw_capacity: usize,
    // Java clear retains the old primitive values in the backing array.
    stale_slots: Vec<Option<T>>,
}

pub type IntList = PrimitiveList<i32>;
pub type ShortList = PrimitiveList<i16>;

impl<T> Default for PrimitiveList<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            indices: HashMap::new(),
            raw_capacity: 0,
            stale_slots: Vec::new(),
        }
    }
}

impl<T: Clone> Clone for PrimitiveList<T> {
    fn clone(&self) -> Self {
        Self {
            values: clone_with_capacity(&self.values, self.raw_capacity),
            indices: self.indices.clone(),
            raw_capacity: self.raw_capacity,
            stale_slots: self.stale_slots.clone(),
        }
    }
}

impl<T: Copy + Eq + std::hash::Hash> PrimitiveList<T> {
    pub fn add(&mut self, value: T) -> bool {
        let std::collections::hash_map::Entry::Vacant(entry) = self.indices.entry(value) else {
            return false;
        };
        if self.values.len() == self.raw_capacity {
            let capacity = 4.max(self.raw_capacity * 2);
            reserve_capacity(&mut self.values, capacity);
            self.raw_capacity = capacity;
        }
        entry.insert(self.values.len());
        self.values.push(value);
        true
    }

    pub fn set_min_capacity(&mut self, capacity: usize) {
        let additional = capacity.saturating_sub(self.values.len());
        reserve_capacity(&mut self.values, capacity);
        self.indices.reserve(additional);
        self.raw_capacity = self.raw_capacity.max(capacity);
    }

    pub fn remove(&mut self, value: T) -> bool {
        let Some(index) = self.indices.remove(&value) else {
            return false;
        };
        self.values.swap_remove(index);
        if let Some(&moved) = self.values.get(index) {
            self.indices.insert(moved, index);
        }
        if let Some(slot) = self.stale_slots.get_mut(self.values.len()) {
            *slot = None;
        }
        true
    }

    pub fn as_slice(&self) -> &[T] {
        &self.values
    }

    pub fn size(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn contains(&self, value: T) -> bool {
        self.indices.contains_key(&value)
    }

    pub fn get_raw(&self, index: usize) -> T
    where
        T: Default,
    {
        assert!(index < self.raw_capacity);
        self.values
            .get(index)
            .copied()
            .or_else(|| self.stale_slots.get(index).copied().flatten())
            .unwrap_or_default()
    }

    pub fn get_raw_data(&self) -> Vec<T>
    where
        T: Default,
    {
        (0..self.raw_capacity)
            .map(|index| self.get_raw(index))
            .collect()
    }

    pub fn copy(&self) -> Self {
        self.clone()
    }

    pub fn clear(&mut self) {
        if self.stale_slots.len() < self.values.len() {
            self.stale_slots.resize_with(self.values.len(), || None);
        }
        self.indices.clear();
        for (slot, value) in self.stale_slots.iter_mut().zip(self.values.drain(..)) {
            *slot = Some(value);
        }
    }
}

pub struct SortedList<T, C = fn(&T, &T) -> Ordering> {
    values: Vec<T>,
    compare: C,
}

impl<T, C: Fn(&T, &T) -> Ordering> SortedList<T, C> {
    pub fn new(compare: C) -> Self {
        Self::with_capacity(0, compare)
    }

    pub fn with_capacity(capacity: usize, compare: C) -> Self {
        Self {
            values: Vec::with_capacity(capacity),
            compare,
        }
    }

    pub fn add(&mut self, value: T) -> usize {
        let mut low = 0;
        let mut high = self.values.len();
        while low < high {
            let mid = low + (high - low - 1) / 2;
            if (self.compare)(&value, &self.values[mid]) == Ordering::Less {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        grow_full(&mut self.values, 4);
        self.values.insert(low, value);
        low
    }

    fn search(&self, value: &T) -> Option<usize> {
        let mut low = 0;
        let mut high = self.values.len();
        while low < high {
            let mid = low + (high - low - 1) / 2;
            match (self.compare)(&self.values[mid], value) {
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid,
                Ordering::Equal => return Some(mid),
            }
        }
        None
    }

    pub fn remove(&mut self, value: &T) -> Option<T> {
        let index = self.search(value)?;
        Some(self.values.remove(index))
    }

    pub fn contains(&self, value: &T) -> bool {
        self.search(value).is_some()
    }

    pub fn get(&self, index: usize) -> &T {
        &self.values[index]
    }

    pub fn size(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    pub fn set_min_capacity(&mut self, capacity: usize) {
        reserve_capacity(&mut self.values, capacity);
    }

    pub fn copy(&self) -> Self
    where
        T: Clone,
        C: Clone,
    {
        Self {
            values: clone_with_capacity(&self.values, self.values.capacity()),
            compare: self.compare.clone(),
        }
    }

    pub fn get_raw_data(&self) -> &[T] {
        self.as_slice()
    }

    pub fn as_slice(&self) -> &[T] {
        &self.values
    }
}

/// Sorted maps retain ascending key order and support predecessor lookup.
#[derive(Debug)]
pub struct ArraySortedMap<K, V>(Vec<(K, V)>);

pub type Int2IntArraySortedMap = ArraySortedMap<i32, i32>;
pub type Long2IntArraySortedMap = ArraySortedMap<i64, i32>;
pub type Long2ObjectArraySortedMap<V> = ArraySortedMap<i64, V>;

impl<K, V> Default for ArraySortedMap<K, V> {
    fn default() -> Self {
        Self(Vec::with_capacity(8))
    }
}

impl<K: Clone, V: Clone> Clone for ArraySortedMap<K, V> {
    fn clone(&self) -> Self {
        Self(clone_with_capacity(&self.0, self.0.capacity()))
    }
}

impl<K: Copy + Ord, V> ArraySortedMap<K, V> {
    fn search(&self, key: K) -> Result<usize, usize> {
        self.0.binary_search_by_key(&key, |entry| entry.0)
    }

    fn insert_at(&mut self, index: usize, key: K, value: V) {
        grow_full(&mut self.0, 8);
        self.0.insert(index, (key, value));
    }

    pub fn put(&mut self, key: K, value: V) -> Option<V> {
        match self.search(key) {
            Ok(index) => Some(std::mem::replace(&mut self.0[index].1, value)),
            Err(index) => {
                self.insert_at(index, key, value);
                None
            }
        }
    }

    /// Returns the existing entry, or inserts the value and returns None.
    pub fn put_if_absent(&mut self, key: K, value: V) -> Option<&V> {
        match self.search(key) {
            Ok(index) => Some(&self.0[index].1),
            Err(index) => {
                self.insert_at(index, key, value);
                None
            }
        }
    }

    pub fn compute_if_absent(&mut self, key: K, producer: impl FnOnce(K) -> V) -> &V {
        let index = match self.search(key) {
            Ok(index) => index,
            Err(index) => {
                self.insert_at(index, key, producer(key));
                index
            }
        };
        &self.0[index].1
    }

    pub fn get(&self, key: K) -> Option<&V> {
        let index = self.search(key).ok()?;
        Some(&self.0[index].1)
    }

    pub fn get_floor(&self, key: K) -> Option<&V> {
        let index = match self.search(key) {
            Ok(index) => index,
            Err(index) => index.checked_sub(1)?,
        };
        Some(&self.0[index].1)
    }

    pub fn get_or_default<'a>(&'a self, key: K, default: &'a V) -> &'a V {
        self.get(key).unwrap_or(default)
    }

    pub fn remove(&mut self, key: K) -> Option<V> {
        let index = self.search(key).ok()?;
        Some(self.0.remove(index).1)
    }

    pub fn contains_key(&self, key: K) -> bool {
        self.search(key).is_ok()
    }

    pub fn first_key(&self) -> Option<K> {
        self.first_entry().map(|(key, _)| key)
    }

    pub fn last_key(&self) -> Option<K> {
        self.last_entry().map(|(key, _)| key)
    }

    pub fn first_entry(&self) -> Option<(K, &V)> {
        self.0.first().map(|(key, value)| (*key, value))
    }

    pub fn last_entry(&self) -> Option<(K, &V)> {
        self.0.last().map(|(key, value)| (*key, value))
    }

    pub fn size(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn for_each(&self, mut consumer: impl FnMut(K, &V)) {
        for (key, value) in &self.0 {
            consumer(*key, value);
        }
    }

    pub fn copy(&self) -> Self
    where
        V: Clone,
    {
        self.clone()
    }
}

impl<K: Copy + Ord> ArraySortedMap<K, i32> {
    pub const fn default_return_value(&self) -> i32 {
        0
    }

    pub fn get_or_zero(&self, key: K) -> i32 {
        self.get(key).copied().unwrap_or_default()
    }

    pub fn get_floor_or_zero(&self, key: K) -> i32 {
        self.get_floor(key).copied().unwrap_or_default()
    }

    pub fn put_or_zero(&mut self, key: K, value: i32) -> i32 {
        self.put(key, value).unwrap_or_default()
    }
}

struct CacheState<V> {
    entries: VecDeque<(i64, V)>,
    default: Option<V>,
    callback_owner: Option<ThreadId>,
}

pub struct SynchronisedLong2ObjectMap<V> {
    state: Mutex<CacheState<V>>,
    callback_finished: Condvar,
    limit: usize,
}

/// Holds the Java monitor's ownership across a callback while releasing the Rust mutex.
struct CacheCallback<'a, V> {
    map: &'a SynchronisedLong2ObjectMap<V>,
    outermost: bool,
}

impl<V> Drop for CacheCallback<'_, V> {
    fn drop(&mut self) {
        if self.outermost {
            let mut state = self
                .map
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            state.callback_owner = None;
            self.map.callback_finished.notify_all();
        }
    }
}

impl<V: Clone> SynchronisedLong2ObjectMap<V> {
    pub fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new(CacheState {
                entries: VecDeque::new(),
                default: None,
                callback_owner: None,
            }),
            callback_finished: Condvar::new(),
            limit,
        }
    }

    fn lock(&self) -> MutexGuard<'_, CacheState<V>> {
        let current = thread::current().id();
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.callback_finished
            .wait_while(state, |state| {
                state.callback_owner.is_some_and(|owner| owner != current)
            })
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn reserve_callback(&self, state: &mut CacheState<V>) -> CacheCallback<'_, V> {
        let outermost = state.callback_owner.is_none();
        state.callback_owner = Some(thread::current().id());
        CacheCallback {
            map: self,
            outermost,
        }
    }

    fn take(entries: &mut VecDeque<(i64, V)>, key: i64) -> Option<V> {
        let index = entries.iter().position(|entry| entry.0 == key)?;
        entries.remove(index).map(|(_, value)| value)
    }

    fn touch(entries: &mut VecDeque<(i64, V)>, key: i64) -> Option<V> {
        let index = entries.iter().position(|entry| entry.0 == key)?;
        let value = entries[index].1.clone();
        let entry = entries.remove(index)?;
        entries.push_front(entry);
        Some(value)
    }

    fn insert(&self, entries: &mut VecDeque<(i64, V)>, key: i64, value: V) {
        entries.push_front((key, value));
        entries.truncate(self.limit);
    }

    pub fn default_return_value(&self) -> Option<V> {
        self.lock().default.clone()
    }

    pub fn set_default_return_value(&self, value: Option<V>) {
        self.lock().default = value;
    }

    pub fn get(&self, key: i64) -> Option<V> {
        let mut state = self.lock();
        Self::touch(&mut state.entries, key).or_else(|| state.default.clone())
    }

    pub fn put(&self, key: i64, value: V) -> Option<V> {
        let mut state = self.lock();
        let previous = Self::take(&mut state.entries, key);
        self.insert(&mut state.entries, key, value);
        previous.or_else(|| state.default.clone())
    }

    /// Keeps other threads out of the map while the remapping function runs.
    pub fn compute(&self, key: i64, remap: impl FnOnce(i64, Option<&V>) -> Option<V>) -> Option<V> {
        let mut state = self.lock();
        let previous = state
            .entries
            .iter()
            .find(|entry| entry.0 == key)
            .map(|entry| entry.1.clone());
        let _callback = self.reserve_callback(&mut state);
        drop(state);
        let value = remap(key, previous.as_ref());
        let stored = value.clone();
        let mut state = self.lock();
        Self::take(&mut state.entries, key);
        if let Some(stored) = stored {
            self.insert(&mut state.entries, key, stored);
        }
        value.or_else(|| state.default.clone())
    }

    /// Keeps other threads out of the map while computing a missing value.
    pub fn compute_if_absent(&self, key: i64, produce: impl FnOnce(i64) -> V) -> V {
        let mut state = self.lock();
        if let Some(value) = Self::touch(&mut state.entries, key) {
            return value;
        }
        let _callback = self.reserve_callback(&mut state);
        drop(state);
        let value = produce(key);
        let stored = value.clone();
        let mut state = self.lock();
        Self::take(&mut state.entries, key);
        self.insert(&mut state.entries, key, stored);
        value
    }

    pub fn get_or_compute(&self, key: i64, produce: impl FnOnce(i64) -> V) -> V {
        self.compute_if_absent(key, produce)
    }

    pub fn compute_if_present(
        &self,
        key: i64,
        remap: impl FnOnce(i64, &V) -> Option<V>,
    ) -> Option<V> {
        self.compute(key, |key, previous| remap(key, previous?))
    }

    pub fn remove(&self, key: i64) -> Option<V> {
        let mut state = self.lock();
        Self::take(&mut state.entries, key).or_else(|| state.default.clone())
    }

    /// Removes entries matching a predicate evaluated under the map lock.
    pub fn remove_if(&self, mut predicate: impl FnMut(i64, &V) -> bool) -> usize {
        let mut state = self.lock();
        let before = state.entries.len();
        state.entries.retain(|(key, value)| !predicate(*key, value));
        before - state.entries.len()
    }

    pub fn contains_key(&self, key: i64) -> bool {
        self.lock().entries.iter().any(|entry| entry.0 == key)
    }

    pub fn size(&self) -> usize {
        self.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    pub fn clear(&self) {
        self.lock().entries.clear();
    }

    /// Snapshots entries from most to least recently used.
    pub fn weak_to_array(&self) -> Vec<(i64, V)> {
        self.lock().entries.iter().cloned().collect()
    }
}

pub struct SynchronisedLong2BooleanMap(SynchronisedLong2ObjectMap<bool>);

impl SynchronisedLong2BooleanMap {
    pub fn new(limit: usize) -> Self {
        Self(SynchronisedLong2ObjectMap::new(limit))
    }

    pub fn default_return_value(&self) -> bool {
        self.0.default_return_value().unwrap_or_default()
    }

    pub fn set_default_return_value(&self, value: bool) {
        self.0.set_default_return_value(Some(value));
    }

    pub fn get(&self, key: i64) -> bool {
        self.0.get(key).unwrap_or_default()
    }

    pub fn put(&self, key: i64, value: bool) -> bool {
        self.0.put(key, value).unwrap_or_default()
    }

    pub fn remove(&self, key: i64) -> bool {
        self.0.remove(key).unwrap_or_default()
    }

    /// Computes outside the lock and rechecks for a concurrent insertion.
    pub fn get_or_compute(&self, key: i64, produce: impl FnOnce(i64) -> bool) -> bool {
        {
            let mut state = self.0.lock();
            if let Some(value) = SynchronisedLong2ObjectMap::touch(&mut state.entries, key) {
                return value;
            }
        }
        let computed = produce(key);
        let mut state = self.0.lock();
        if let Some(value) = SynchronisedLong2ObjectMap::touch(&mut state.entries, key) {
            return value;
        }
        self.0.insert(&mut state.entries, key, computed);
        computed
    }

    pub fn compute_if_absent(&self, key: i64, produce: impl FnOnce(i64) -> bool) -> bool {
        self.get_or_compute(key, produce)
    }

    pub fn compute_if_present(
        &self,
        key: i64,
        remap: impl FnOnce(i64, bool) -> Option<bool>,
    ) -> bool {
        self.0
            .compute_if_present(key, |key, value| remap(key, *value))
            .unwrap_or_default()
    }

    pub fn remove_if(&self, mut predicate: impl FnMut(i64, bool) -> bool) -> usize {
        self.0.remove_if(|key, value| predicate(key, *value))
    }

    pub fn contains_key(&self, key: i64) -> bool {
        self.0.contains_key(key)
    }

    pub fn size(&self) -> usize {
        self.0.size()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&self) {
        self.0.clear();
    }

    pub fn weak_to_array(&self) -> Vec<(i64, bool)> {
        self.0.weak_to_array()
    }
}

pub trait EnumOrdinal {
    fn ordinal(self) -> u32;
}

pub struct OptimizedSmallEnumSet<E> {
    bits: u64,
    marker: std::marker::PhantomData<E>,
}

impl<E: EnumOrdinal> Default for OptimizedSmallEnumSet<E> {
    fn default() -> Self {
        Self {
            bits: 0,
            marker: std::marker::PhantomData,
        }
    }
}

impl<E: EnumOrdinal> OptimizedSmallEnumSet<E> {
    pub fn insert(&mut self, value: E) -> bool {
        let bit = 1u64.checked_shl(value.ordinal()).unwrap_or(0);
        let previous = self.bits;
        self.bits |= bit;
        previous != self.bits
    }
    pub fn remove(&mut self, value: E) -> bool {
        let previous = self.bits;
        self.bits &= !1u64.checked_shl(value.ordinal()).unwrap_or(0);
        previous != self.bits
    }
    pub fn contains(&self, value: E) -> bool {
        self.bits & 1u64.checked_shl(value.ordinal()).unwrap_or(0) != 0
    }
    pub fn clear(&mut self) {
        self.bits = 0;
    }
    pub fn bits(&self) -> u64 {
        self.bits
    }
    pub fn len(&self) -> u32 {
        self.bits.count_ones()
    }
    pub fn is_empty(&self) -> bool {
        self.bits == 0
    }
    pub fn intersects(&self, other: &Self) -> bool {
        self.bits & other.bits != 0
    }
}

struct OrderedState<T> {
    indices: HashMap<*const T, usize>,
    entries: Vec<Option<Rc<T>>>,
    list_size: usize,
    cursors: usize,
    raw_cursors: usize,
    max_fragmentation: f64,
}

impl<T> OrderedState<T> {
    fn compact(&mut self) {
        if self.cursors == 0 && self.raw_cursors == 0 && self.indices.len() < self.list_size {
            let fragmentation = 1.0 - self.indices.len() as f64 / self.list_size as f64;
            if fragmentation >= self.max_fragmentation {
                self.defragment();
            }
        }
    }

    fn defragment(&mut self) {
        let mut write = 0;
        for read in 0..self.list_size {
            if let Some(value) = &self.entries[read] {
                if read != write {
                    self.indices.insert(identity(value), write);
                    self.entries.swap(read, write);
                }
                write += 1;
            }
        }
        self.list_size = write;
    }

    fn remove(&mut self, value: &Rc<T>) -> bool {
        let Some(index) = self.indices.remove(&identity(value)) else {
            return false;
        };
        self.entries[index] = None;
        self.compact();
        true
    }

    fn raw_index_at_or_after(&self, index: usize) -> usize {
        self.entries[index.min(self.list_size)..self.list_size]
            .iter()
            .position(Option::is_some)
            .map_or(RAW_ITERATOR_END, |offset| index + offset)
    }
}

pub const ITERATOR_FLAG_SEE_ADDITIONS: u32 = 1;
pub const RAW_ITERATOR_END: usize = i32::MAX as usize;

/// Removal clears the slot immediately. Live iterators delay moving other slots.
pub struct IteratorSafeOrderedReferenceSet<T>(Rc<RefCell<OrderedState<T>>>);

impl<T> Default for IteratorSafeOrderedReferenceSet<T> {
    fn default() -> Self {
        Self::new(0.2)
    }
}

impl<T> IteratorSafeOrderedReferenceSet<T> {
    pub fn new(max_fragmentation: f64) -> Self {
        Self::with_capacity(16, 16, max_fragmentation)
    }

    pub fn with_capacity(
        set_capacity: usize,
        array_capacity: usize,
        max_fragmentation: f64,
    ) -> Self {
        Self(Rc::new(RefCell::new(OrderedState {
            indices: HashMap::with_capacity(set_capacity),
            entries: vec![None; array_capacity],
            list_size: 0,
            cursors: 0,
            raw_cursors: 0,
            max_fragmentation,
        })))
    }

    pub fn insert(&self, value: Rc<T>) -> bool {
        let mut state = self.0.borrow_mut();
        let OrderedState {
            indices,
            entries,
            list_size,
            ..
        } = &mut *state;
        let std::collections::hash_map::Entry::Vacant(entry) = indices.entry(identity(&value))
        else {
            return false;
        };
        let index = *list_size;
        if index == entries.len() {
            entries.resize_with((index * 2).max(1), || None);
        }
        entry.insert(index);
        entries[index] = Some(value);
        *list_size += 1;
        true
    }

    pub fn add(&self, value: Rc<T>) -> bool {
        self.insert(value)
    }

    pub fn remove(&self, value: &Rc<T>) -> bool {
        self.0.borrow_mut().remove(value)
    }

    pub fn contains(&self, value: &Rc<T>) -> bool {
        self.0.borrow().indices.contains_key(&identity(value))
    }

    pub fn len(&self) -> usize {
        self.0.borrow().indices.len()
    }

    pub fn size(&self) -> usize {
        self.len()
    }

    pub fn raw_size(&self) -> usize {
        self.0.borrow().list_size
    }

    pub fn get_list_size(&self) -> usize {
        self.raw_size()
    }

    /// Snapshots the backing slots, including holes and capacity past the raw size.
    pub fn get_list_raw(&self) -> Vec<Option<Rc<T>>> {
        self.0.borrow().entries.clone()
    }

    pub fn get_raw(&self, index: usize) -> Option<Rc<T>> {
        self.0.borrow().entries[index].clone()
    }

    pub fn first(&self) -> Option<Rc<T>> {
        let state = self.0.borrow();
        state.entries[..state.list_size]
            .iter()
            .flatten()
            .next()
            .cloned()
    }

    pub fn last(&self) -> Option<Rc<T>> {
        let state = self.0.borrow();
        state.entries[..state.list_size]
            .iter()
            .flatten()
            .next_back()
            .cloned()
    }

    pub fn clear(&self) {
        let mut state = self.0.borrow_mut();
        state.indices.clear();
        let end = state.list_size;
        state.entries[..end].fill_with(|| None);
        state.compact();
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self, see_additions: bool) -> OrderedReferenceIter<T> {
        self.iterator(if see_additions {
            ITERATOR_FLAG_SEE_ADDITIONS
        } else {
            0
        })
    }

    pub fn iterator(&self, flags: u32) -> OrderedReferenceIter<T> {
        self.make_iterator(flags, true)
    }

    /// Compaction may move entries past this cursor while it is live.
    pub fn untracked_iterator(&self, flags: u32) -> OrderedReferenceIter<T> {
        self.make_iterator(flags, false)
    }

    fn make_iterator(&self, flags: u32, tracked: bool) -> OrderedReferenceIter<T> {
        let mut state = self.0.borrow_mut();
        if tracked {
            state.cursors += 1;
        }
        OrderedReferenceIter {
            state: Rc::clone(&self.0),
            limit: if flags & ITERATOR_FLAG_SEE_ADDITIONS != 0 {
                usize::MAX
            } else {
                state.list_size
            },
            next_index: 0,
            pending: None,
            last: None,
            tracked,
            finished: false,
        }
    }

    /// Pins slot indices until the matching finish call, even on an empty set.
    pub fn create_raw_iterator(&self) -> usize {
        let mut state = self.0.borrow_mut();
        state.raw_cursors += 1;
        state.raw_index_at_or_after(0)
    }

    pub fn advance_raw_iterator(&self, index: usize) -> usize {
        if index == RAW_ITERATOR_END {
            return RAW_ITERATOR_END;
        }
        self.0
            .borrow()
            .raw_index_at_or_after(index.saturating_add(1))
    }

    pub fn finish_raw_iterator(&self) {
        let mut state = self.0.borrow_mut();
        assert!(state.raw_cursors != 0, "no active raw iterator");
        state.raw_cursors -= 1;
        state.compact();
    }
}

pub struct OrderedReferenceIter<T> {
    state: Rc<RefCell<OrderedState<T>>>,
    limit: usize,
    next_index: usize,
    pending: Option<Rc<T>>,
    last: Option<Rc<T>>,
    tracked: bool,
    finished: bool,
}

impl<T> OrderedReferenceIter<T> {
    /// A successful lookahead retains the pending reference even if it is removed.
    pub fn has_next(&mut self) -> bool {
        if self.finished {
            return false;
        }
        if self.pending.is_none() {
            let state = self.state.borrow();
            let end = self.limit.min(state.list_size);
            while self.next_index < end {
                let entry = &state.entries[self.next_index];
                self.next_index += 1;
                if let Some(entry) = entry {
                    self.pending = Some(Rc::clone(entry));
                    break;
                }
            }
        }
        self.pending.is_some()
    }

    /// Returns None when next has never succeeded or its result was already removed here.
    pub fn remove_last(&mut self) -> Option<bool> {
        self.last
            .take()
            .map(|value| self.state.borrow_mut().remove(&value))
    }

    pub fn finished_iterating(&mut self) {
        assert!(
            self.tracked && !self.finished,
            "iterator cannot be finished"
        );
        self.release();
        self.last = None;
        self.pending = None;
    }

    fn release(&mut self) {
        if self.tracked && !self.finished {
            let mut state = self.state.borrow_mut();
            state.cursors -= 1;
            state.compact();
        }
        self.finished = true;
    }
}

impl<T> Iterator for OrderedReferenceIter<T> {
    type Item = Rc<T>;

    fn next(&mut self) -> Option<Self::Item> {
        self.has_next();
        let value = self.pending.take()?;
        self.last = Some(Rc::clone(&value));
        Some(value)
    }
}

impl<T> Drop for OrderedReferenceIter<T> {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    #[test]
    fn int_list_raw_slots_survive_clear_and_zero_on_remove() {
        let mut list = IntList::default();
        assert!(list.get_raw_data().is_empty());
        list.set_min_capacity(3);
        assert_eq!(list.get_raw_data(), [0; 3]);
        for value in [i32::MIN, 17, i32::MAX, 0] {
            assert!(list.add(value));
        }
        assert_eq!(list.get_raw_data().len(), 6);
        assert!(!list.add(i32::MIN));
        assert!(!list.remove(99));
        assert!(list.remove(17));
        assert_eq!(list.as_slice(), [i32::MIN, 0, i32::MAX]);
        assert!(list.contains(0));
        assert!(list.remove(0));
        assert_eq!(list.get_raw_data(), [i32::MIN, i32::MAX, 0, 0, 0, 0]);
        let copy = list.copy();
        list.clear();
        assert!(list.is_empty());
        assert!(!list.contains(i32::MIN));
        assert_eq!(list.get_raw_data(), copy.get_raw_data());
        assert!(list.add(1));
        assert!(list.remove(1));
        assert_eq!(list.get_raw(0), 0);
        assert_eq!(list.get_raw(1), i32::MAX);
        assert_eq!(copy.size(), 2);
    }

    #[test]
    fn short_list_handles_extreme_values_and_repairs_swapped_indices() {
        let mut list = ShortList::default();
        for value in [i16::MIN, -1, 0, i16::MAX] {
            assert!(list.add(value));
        }
        assert!(!list.add(i16::MIN));
        assert!(list.remove(i16::MIN));
        assert_eq!(list.get_raw(0), i16::MAX);
        assert_eq!(list.get_raw(3), 0);
        assert!(list.remove(i16::MAX));
        assert!(!list.remove(i16::MAX));
        assert!(!list.contains(i16::MAX));
        list.set_min_capacity(7);
        let mut copy = list.copy();
        assert_eq!(copy.get_raw_data(), [0, -1, 0, 0, 0, 0, 0]);
        copy.clear();
        assert!(copy.is_empty());
        assert_eq!(copy.get_raw(1), -1);
        assert_eq!(list.size(), 2);
    }

    #[test]
    fn reference_list_copy_and_iterator_removal_follow_identity() {
        struct Item(i32);
        let [first, equal, tail] = [4, 4, 7].map(|value| Rc::new(Item(value)));
        let mut list = ReferenceList::with_capacity(3);
        for item in [&first, &equal, &tail] {
            assert!(list.add(Rc::clone(item)));
        }
        assert!(!list.add(Rc::clone(&first)));
        assert!(!list.contains(&Rc::new(Item(4))));
        let copy = list.copy();
        let mut iter = list.iter_mut();
        assert_eq!(iter.remove_last(), None);
        assert!(Rc::ptr_eq(&iter.next().unwrap(), &first));
        assert_eq!(iter.remove_last(), Some(true));
        assert!(Rc::ptr_eq(&iter.next().unwrap(), &tail));
        assert!(Rc::ptr_eq(&iter.next().unwrap(), &equal));
        assert!(!iter.has_next());
        assert!(iter.next().is_none());
        assert_eq!(iter.remove_last(), Some(true));
        assert_eq!(iter.remove_last(), None);
        assert!(Rc::ptr_eq(list.get_checked(0), &tail));
        assert!(list.get_unchecked(1).is_none());
        assert!(list.get_raw_data_unchecked()[2].is_none());
        assert_eq!(
            copy.iter().map(|item| item.0).collect::<Vec<_>>(),
            [4, 4, 7]
        );
        assert!(Rc::ptr_eq(copy.get_checked(1), &equal));
        list.clear();
        assert!(list.get_raw_data().iter().all(Option::is_none));
        assert_eq!(copy.size(), 3);
    }

    #[test]
    fn sorted_list_appends_comparator_ties_and_removes_java_midpoint() {
        let mut list = SortedList::new(|left: &(i32, char), right| right.0.cmp(&left.0));
        list.set_min_capacity(6);
        assert_eq!(list.add((2, 'a')), 0);
        assert_eq!(list.add((2, 'b')), 1);
        assert_eq!(list.add((2, 'c')), 2);
        assert_eq!(list.add((3, 'd')), 0);
        assert_eq!(list.add((1, 'e')), 4);
        assert!(list.contains(&(2, 'x')));
        assert_eq!(list.get(2), &(2, 'b'));
        assert_eq!(list.remove(&(2, 'x')), Some((2, 'b')));
        assert_eq!(list.remove(&(0, 'x')), None);
        let copy = list.copy();
        list.clear();
        assert!(list.is_empty());
        assert_eq!(copy.size(), 4);
        assert_eq!(
            copy.get_raw_data(),
            [(3, 'd'), (2, 'a'), (2, 'c'), (1, 'e')]
        );
        assert_eq!(copy.values.capacity(), 6);
    }

    #[test]
    fn ordered_reference_set_nested_iterators_readd_and_compact() {
        let set = IteratorSafeOrderedReferenceSet::new(0.5);
        let [a, b, c, d] = ['a', 'b', 'c', 'd'].map(Rc::new);
        for item in [&a, &b, &c] {
            assert!(set.add(Rc::clone(item)));
        }
        let mut fixed = set.iterator(0);
        let mut live = set.iterator(ITERATOR_FLAG_SEE_ADDITIONS);
        assert!(fixed.has_next());
        assert!(set.remove(&a));
        assert!(!set.contains(&a));
        assert!(set.add(Rc::clone(&a)));
        assert!(!set.add(Rc::clone(&a)));
        assert!(set.remove(&b));
        assert_eq!(set.size(), 2);
        assert_eq!(set.raw_size(), 4);
        let raw = set.get_list_raw();
        assert_eq!(raw.len(), 16);
        assert!(raw[..2].iter().all(Option::is_none));
        assert_eq!(set.first(), Some(Rc::clone(&c)));
        assert_eq!(set.last(), Some(Rc::clone(&a)));
        assert_eq!(fixed.next().as_deref(), Some(&'a'));
        assert_eq!(fixed.next().as_deref(), Some(&'c'));
        assert_eq!(fixed.next(), None);
        fixed.finished_iterating();
        assert_eq!(set.raw_size(), 4);
        assert_eq!(live.next().as_deref(), Some(&'c'));
        assert_eq!(live.next().as_deref(), Some(&'a'));
        assert_eq!(live.next(), None);
        assert!(set.add(Rc::clone(&d)));
        assert_eq!(live.next().as_deref(), Some(&'d'));
        assert_eq!(live.remove_last(), Some(true));
        drop(live);
        assert_eq!(set.raw_size(), 2);
        assert_eq!(
            set.iterator(0).map(|value| *value).collect::<Vec<_>>(),
            ['c', 'a']
        );
        assert!(set.remove(&a));
        assert_eq!(set.raw_size(), 1);
    }

    #[test]
    fn ordered_reference_set_raw_iterators_pin_holes_until_last_finish() {
        let set = IteratorSafeOrderedReferenceSet::new(0.5);
        let [a, b, c] = [1, 2, 3].map(Rc::new);
        assert_eq!(set.create_raw_iterator(), RAW_ITERATOR_END);
        assert!(set.add(Rc::clone(&a)));
        assert!(set.add(Rc::clone(&b)));
        assert!(set.add(Rc::clone(&c)));
        assert_eq!(set.create_raw_iterator(), 0);
        assert!(set.remove(&a));
        assert!(set.remove(&b));
        assert_eq!(set.create_raw_iterator(), 2);
        assert!(Rc::ptr_eq(&set.get_raw(2).unwrap(), &c));
        assert_eq!(set.advance_raw_iterator(0), 2);
        assert_eq!(set.advance_raw_iterator(2), RAW_ITERATOR_END);
        set.finish_raw_iterator();
        set.finish_raw_iterator();
        assert_eq!(set.get_list_size(), 3);
        set.clear();
        assert!(set.is_empty());
        assert_eq!(set.raw_size(), 3);
        assert!(set.add(a));
        assert_eq!(set.advance_raw_iterator(2), 3);
        set.finish_raw_iterator();
        assert_eq!(set.raw_size(), 1);
        assert_eq!(set.first().as_deref(), Some(&1));
        assert!(set.add(Rc::clone(&b)));
        assert!(set.add(Rc::clone(&c)));
        let mut untracked = set.untracked_iterator(0);
        assert_eq!(untracked.next().as_deref(), Some(&1));
        assert!(set.remove(&b));
        assert_eq!(set.raw_size(), 3);
        assert!(set.remove(&c));
        assert_eq!(set.raw_size(), 1);
        assert_eq!(untracked.next(), None);
    }

    #[test]
    fn int2int_array_sorted_map_keeps_zero_values_and_sorted_bounds() {
        let mut map = Int2IntArraySortedMap::default();
        assert_eq!(map.default_return_value(), 0);
        assert_eq!(map.put_or_zero(i32::MIN, 0), 0);
        assert!(map.contains_key(i32::MIN));
        assert_eq!(map.put_if_absent(i32::MIN, 2), Some(&0));
        assert_eq!(map.put_if_absent(i32::MAX, 3), None);
        for key in (0..16).rev() {
            assert_eq!(map.compute_if_absent(key, |key| key + 1), &(key + 1));
        }
        assert_eq!(map.0.capacity(), 32);
        assert_eq!(map.first_entry(), Some((i32::MIN, &0)));
        assert_eq!(map.last_key(), Some(i32::MAX));
        assert_eq!(map.get_floor_or_zero(-1), 0);
        assert_eq!(map.get_floor_or_zero(16), 16);
        assert_eq!(map.remove(i32::MIN), Some(0));
        assert_eq!(map.get(i32::MIN), None);
        assert_eq!(map.first_key(), Some(0));
        let copy = map.copy();
        map.clear();
        assert!(map.is_empty());
        assert_eq!(copy.size(), 17);
    }

    #[test]
    fn long2int_array_sorted_map_searches_full_signed_key_range() {
        let mut map = Long2IntArraySortedMap::default();
        assert_eq!(map.get_or_zero(1), 0);
        assert_eq!(map.get_or_default(1, &-1), &-1);
        map.put(i64::MAX, 6);
        map.put(i64::MIN, -1);
        map.put(1_i64 << 40, 4);
        assert_eq!(map.get_floor(0), Some(&-1));
        assert_eq!(map.get_floor(i64::MAX - 1), Some(&4));
        assert_eq!(map.last_entry(), Some((i64::MAX, &6)));
        assert_eq!(map.compute_if_absent(i64::MAX, |_| unreachable!()), &6);
        let mut order = Vec::new();
        map.for_each(|key, value| order.push((key, *value)));
        assert_eq!(order, [(i64::MIN, -1), (1_i64 << 40, 4), (i64::MAX, 6)]);
        assert_eq!(map.remove(i64::MIN), Some(-1));
        assert_eq!(map.get_floor(i64::MIN), None);
    }

    #[test]
    fn long2object_array_sorted_map_distinguishes_absent_and_null_values() {
        let mut map = Long2ObjectArraySortedMap::default();
        assert_eq!(map.compute_if_absent(-1, |_| None), &None);
        assert_eq!(map.compute_if_absent(-1, |_| unreachable!()), &None);
        map.put(4, Some("four"));
        assert_eq!(map.get_floor(3), Some(&None));
        assert_eq!(map.get_floor(-2), None);
        assert_eq!(map.put(-1, Some("replaced")), Some(None));
        let copy = map.copy();
        assert_eq!(map.remove(4), Some(Some("four")));
        assert_eq!(copy.last_entry(), Some((4, &Some("four"))));
        assert_eq!(map.last_entry(), Some((-1, &Some("replaced"))));
    }

    #[test]
    fn synchronised_long2boolean_map_rechecks_after_racing_producers() {
        let map = SynchronisedLong2BooleanMap::new(2);
        let ready = Barrier::new(2);
        thread::scope(|scope| {
            let left = scope.spawn(|| {
                map.get_or_compute(1, |_| {
                    ready.wait();
                    false
                })
            });
            let right = scope.spawn(|| {
                map.get_or_compute(1, |_| {
                    ready.wait();
                    true
                })
            });
            assert_eq!(left.join().unwrap(), right.join().unwrap());
        });
        map.set_default_return_value(true);
        assert!(map.get(99));
        assert!(!map.get_or_compute(2, |_| false));
        assert!(!map.get_or_compute(2, |_| unreachable!()));
        let _ = map.get(1);
        map.put(3, false);
        assert!(!map.contains_key(2));
        assert!(map.remove(2));
        assert_eq!(map.remove_if(|key, value| key == 3 && !value), 1);
        assert_eq!(map.weak_to_array().len(), 1);
        map.clear();
        assert!(map.is_empty());
        let no_cache = SynchronisedLong2BooleanMap::new(0);
        assert!(no_cache.get_or_compute(4, |_| true));
        assert!(!no_cache.contains_key(4));
    }

    #[test]
    fn synchronised_long2object_map_serializes_compute_and_evicts_lru() {
        let map = SynchronisedLong2ObjectMap::new(2);
        map.set_default_return_value(Some(-1));
        assert_eq!(map.put(1, 0), Some(-1));
        assert_eq!(map.put(2, 200), Some(-1));
        assert_eq!(
            map.compute(1, |key, old| {
                assert_eq!(map.get(key), old.copied());
                map.compute(2, |_, value| value.copied());
                old.copied()
            }),
            Some(0)
        );
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            map.compute(1, |_, _| panic!("callback panic"))
        }));
        assert!(failed.is_err());
        thread::scope(|scope| {
            for _ in 0..4 {
                let _ = scope.spawn(|| {
                    for _ in 0..100 {
                        map.compute(1, |_, value| Some(value.unwrap() + 1));
                    }
                });
            }
        });
        assert_eq!(map.weak_to_array(), [(1, 400), (2, 200)]);
        assert_eq!(
            map.compute_if_absent(3, |key| i32::try_from(key).unwrap()),
            3
        );
        assert!(!map.contains_key(2));
        assert_eq!(map.compute_if_present(3, |_, _| None), Some(-1));
        assert!(!map.contains_key(3));
        assert_eq!(map.remove_if(|key, value| key == 1 && *value == 400), 1);
        assert!(map.is_empty());
        let no_cache = SynchronisedLong2ObjectMap::new(0);
        assert_eq!(no_cache.compute(5, |_, _| Some("result")), Some("result"));
        assert_eq!(no_cache.get(5), None);
    }
}
