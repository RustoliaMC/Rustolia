use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Mutex,
};

fn identity<T>(value: &Rc<T>) -> *const T {
    Rc::as_ptr(value)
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
            values: self.values.clone(),
        }
    }
}

impl<T> ReferenceList<T> {
    pub fn add(&mut self, value: Rc<T>) -> bool {
        if self.contains(&value) {
            return false;
        }
        self.indices.insert(identity(&value), self.values.len());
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

    pub fn clear(&mut self) {
        self.indices.clear();
        self.values.clear();
    }
}

/// Primitive lists use unordered, swap-with-last removal.
#[derive(Clone, Debug)]
pub struct PrimitiveList<T> {
    values: Vec<T>,
    indices: HashMap<T, usize>,
}

pub type IntList = PrimitiveList<i32>;
pub type ShortList = PrimitiveList<i16>;

impl<T> Default for PrimitiveList<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            indices: HashMap::new(),
        }
    }
}

impl<T: Copy + Eq + std::hash::Hash> PrimitiveList<T> {
    pub fn add(&mut self, value: T) -> bool {
        let std::collections::hash_map::Entry::Vacant(entry) = self.indices.entry(value) else {
            return false;
        };
        entry.insert(self.values.len());
        self.values.push(value);
        true
    }

    pub fn set_min_capacity(&mut self, capacity: usize) {
        let additional = capacity.saturating_sub(self.values.len());
        self.values.reserve(additional);
        self.indices.reserve(additional);
    }

    pub fn remove(&mut self, value: T) -> bool {
        let Some(index) = self.indices.remove(&value) else {
            return false;
        };
        self.values.swap_remove(index);
        if let Some(&moved) = self.values.get(index) {
            self.indices.insert(moved, index);
        }
        true
    }

    pub fn as_slice(&self) -> &[T] {
        &self.values
    }

    pub fn clear(&mut self) {
        self.indices.clear();
        self.values.clear();
    }
}

pub struct SortedList<T, C = fn(&T, &T) -> Ordering> {
    values: Vec<T>,
    compare: C,
}

impl<T, C: Fn(&T, &T) -> Ordering> SortedList<T, C> {
    pub fn new(compare: C) -> Self {
        Self {
            values: Vec::new(),
            compare,
        }
    }

    pub fn add(&mut self, value: T) -> usize {
        let low = self
            .values
            .partition_point(|existing| (self.compare)(existing, &value) != Ordering::Greater);
        self.values.insert(low, value);
        low
    }

    pub fn remove(&mut self, value: &T) -> Option<T> {
        let mut low = 0;
        let mut high = self.values.len();
        let index = loop {
            if low == high {
                return None;
            }
            let mid = low + (high - low - 1) / 2;
            match (self.compare)(&self.values[mid], value) {
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid,
                Ordering::Equal => break mid,
            }
        };
        Some(self.values.remove(index))
    }

    pub fn as_slice(&self) -> &[T] {
        &self.values
    }
}

/// Sorted maps retain ascending key order and support predecessor lookup.
#[derive(Clone, Debug)]
pub struct ArraySortedMap<K, V>(Vec<(K, V)>);

pub type Int2IntArraySortedMap = ArraySortedMap<i32, i32>;
pub type Long2IntArraySortedMap = ArraySortedMap<i64, i32>;
pub type Long2ObjectArraySortedMap<V> = ArraySortedMap<i64, V>;

impl<K, V> Default for ArraySortedMap<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: Copy + Ord, V> ArraySortedMap<K, V> {
    pub fn put(&mut self, key: K, value: V) -> Option<V> {
        match self.0.binary_search_by_key(&key, |entry| entry.0) {
            Ok(index) => Some(std::mem::replace(&mut self.0[index].1, value)),
            Err(index) => {
                self.0.insert(index, (key, value));
                None
            }
        }
    }

    pub fn compute_if_absent(&mut self, key: K, producer: impl FnOnce(K) -> V) -> &V {
        let index = match self.0.binary_search_by_key(&key, |entry| entry.0) {
            Ok(index) => index,
            Err(index) => {
                self.0.insert(index, (key, producer(key)));
                index
            }
        };
        &self.0[index].1
    }

    pub fn get(&self, key: K) -> Option<&V> {
        let index = self.0.binary_search_by_key(&key, |entry| entry.0).ok()?;
        Some(&self.0[index].1)
    }

    pub fn get_floor(&self, key: K) -> Option<&V> {
        let end = self.0.partition_point(|entry| entry.0 <= key);
        self.0[..end].last().map(|entry| &entry.1)
    }
}

pub struct SynchronisedLong2ObjectMap<V> {
    entries: Mutex<VecDeque<(i64, V)>>,
    limit: usize,
}

impl<V: Clone> SynchronisedLong2ObjectMap<V> {
    pub fn new(limit: usize) -> Self {
        Self {
            entries: Mutex::default(),
            limit,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<(i64, V)>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn take(entries: &mut VecDeque<(i64, V)>, key: i64) -> Option<V> {
        let index = entries.iter().position(|entry| entry.0 == key)?;
        entries.remove(index).map(|(_, value)| value)
    }

    fn touch(entries: &mut VecDeque<(i64, V)>, key: i64) -> Option<V> {
        let value = Self::take(entries, key)?;
        entries.push_front((key, value.clone()));
        Some(value)
    }

    pub fn get(&self, key: i64) -> Option<V> {
        Self::touch(&mut self.lock(), key)
    }

    pub fn put(&self, key: i64, value: V) -> Option<V> {
        let mut entries = self.lock();
        let previous = Self::take(&mut entries, key);
        entries.push_front((key, value));
        entries.truncate(self.limit);
        previous
    }

    pub fn compute(&self, key: i64, remap: impl FnOnce(i64, Option<&V>) -> Option<V>) -> Option<V> {
        let mut entries = self.lock();
        let previous = entries
            .iter()
            .find(|entry| entry.0 == key)
            .map(|entry| &entry.1);
        let value = remap(key, previous);
        Self::take(&mut entries, key);
        if let Some(value) = &value {
            entries.push_front((key, value.clone()));
            entries.truncate(self.limit);
        }
        value
    }
}

pub struct SynchronisedLong2BooleanMap(SynchronisedLong2ObjectMap<bool>);

impl SynchronisedLong2BooleanMap {
    pub fn new(limit: usize) -> Self {
        Self(SynchronisedLong2ObjectMap::new(limit))
    }
    pub fn remove(&self, key: i64) -> bool {
        SynchronisedLong2ObjectMap::take(&mut self.0.lock(), key).unwrap_or(false)
    }
    pub fn get_or_compute(&self, key: i64, produce: impl FnOnce(i64) -> bool) -> bool {
        if let Some(value) = self.0.get(key) {
            return value;
        }
        let computed = produce(key);
        let mut entries = self.0.lock();
        if let Some(value) = SynchronisedLong2ObjectMap::touch(&mut entries, key) {
            return value;
        }
        entries.push_front((key, computed));
        entries.truncate(self.0.limit);
        computed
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
    cursors: usize,
    max_fragmentation: f64,
}

impl<T> OrderedState<T> {
    fn compact(&mut self) {
        let holes = self.entries.len() - self.indices.len();
        if self.cursors > 0
            || holes == 0
            || 1.0 - self.indices.len() as f64 / (self.entries.len() as f64)
                < self.max_fragmentation
        {
            return;
        }
        self.entries.retain(Option::is_some);
        for (index, value) in self.entries.iter().enumerate() {
            if let Some(value) = value {
                self.indices.insert(identity(value), index);
            }
        }
    }

    fn remove(&mut self, value: &Rc<T>) -> bool {
        let Some(index) = self.indices.remove(&identity(value)) else {
            return false;
        };
        self.entries[index] = None;
        self.compact();
        true
    }
}

/// Removal leaves a tombstone until all live iterators are dropped.
pub struct IteratorSafeOrderedReferenceSet<T>(Rc<RefCell<OrderedState<T>>>);

impl<T> Default for IteratorSafeOrderedReferenceSet<T> {
    fn default() -> Self {
        Self::new(0.2)
    }
}

impl<T> IteratorSafeOrderedReferenceSet<T> {
    pub fn new(max_fragmentation: f64) -> Self {
        Self(Rc::new(RefCell::new(OrderedState {
            indices: HashMap::new(),
            entries: Vec::new(),
            cursors: 0,
            max_fragmentation,
        })))
    }

    pub fn insert(&self, value: Rc<T>) -> bool {
        let mut state = self.0.borrow_mut();
        if state.indices.contains_key(&identity(&value)) {
            return false;
        }
        let index = state.entries.len();
        state.indices.insert(identity(&value), index);
        state.entries.push(Some(value));
        true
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

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self, see_additions: bool) -> OrderedReferenceIter<T> {
        let mut state = self.0.borrow_mut();
        state.cursors += 1;
        OrderedReferenceIter {
            state: Rc::clone(&self.0),
            limit: if see_additions {
                usize::MAX
            } else {
                state.entries.len()
            },
            next_index: 0,
            pending: None,
            last: None,
        }
    }
}

pub struct OrderedReferenceIter<T> {
    state: Rc<RefCell<OrderedState<T>>>,
    limit: usize,
    next_index: usize,
    pending: Option<Rc<T>>,
    last: Option<Rc<T>>,
}

impl<T> OrderedReferenceIter<T> {
    /// A successful lookahead retains the pending reference even if it is removed.
    pub fn has_next(&mut self) -> bool {
        if self.pending.is_none() {
            let state = self.state.borrow();
            let end = self.limit.min(state.entries.len());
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
        let mut state = self.state.borrow_mut();
        state.cursors -= 1;
        state.compact();
    }
}
