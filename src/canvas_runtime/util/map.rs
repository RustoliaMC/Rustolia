//! Registry-ID collections for brain activities and behavior controls.
//!
//! The underlying Canvas package includes the Leaf brain collection optimization
//! under the MIT license.

/// Size of the pinned built-in Minecraft activity registry.
pub const ACTIVITY_SIZE: i32 = 26;

const ACTIVITY_NAMES: [&str; ACTIVITY_SIZE as usize] = [
    "core",
    "idle",
    "work",
    "play",
    "rest",
    "meet",
    "panic",
    "raid",
    "pre_raid",
    "hide",
    "fight",
    "celebrate",
    "admire_item",
    "avoid",
    "ride",
    "play_dead",
    "long_jump",
    "ram",
    "tongue",
    "swim",
    "lay_spawn",
    "sniff",
    "investigate",
    "roar",
    "emerge",
    "dig",
];

pub fn activity_name(id: i32) -> Option<&'static str> {
    ACTIVITY_NAMES.get(usize::try_from(id).ok()?).copied()
}

fn activity_hash(id: i32) -> i32 {
    activity_name(id)
        .unwrap_or_default()
        .bytes()
        .fold(0i32, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(i32::from(byte))
        })
}

fn mask(id: i32) -> u32 {
    u32::try_from(id)
        .ok()
        .filter(|&id| id < ACTIVITY_SIZE as u32)
        .and_then(|id| 1_u32.checked_shl(id))
        .unwrap_or_default()
}

/// Error from an explicit cursor operation. Borrowing iterators use `None`
/// for exhaustion in the usual Rust iterator interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorError {
    Exhausted,
    NoCurrent,
}

#[derive(Clone, Debug)]
pub struct ActivityBitSet {
    bits: u32,
    dirty: bool,
}

impl Default for ActivityBitSet {
    fn default() -> Self {
        Self {
            bits: 0,
            dirty: true,
        }
    }
}

impl PartialEq for ActivityBitSet {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits
    }
}

impl Eq for ActivityBitSet {}

impl ActivityBitSet {
    pub fn unset_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn bits(&self) -> u32 {
        self.bits
    }

    pub fn add(&mut self, id: i32) -> bool {
        let bit = mask(id);
        if bit == 0 || self.bits & bit != 0 {
            return false;
        }
        self.bits |= bit;
        self.dirty = true;
        true
    }

    pub fn remove(&mut self, id: i32) -> bool {
        if !self.contains(id) {
            return false;
        }
        self.bits &= !mask(id);
        self.dirty = true;
        true
    }

    pub fn contains(&self, id: i32) -> bool {
        self.bits & mask(id) != 0
    }

    pub fn iter(&self) -> ActivityBitIter {
        ActivityBitIter(self.bits)
    }

    pub fn len(&self) -> usize {
        self.bits.count_ones() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.bits == 0
    }

    pub fn java_hash(&self) -> i32 {
        self.iter().map(activity_hash).fold(0, i32::wrapping_add)
    }

    pub fn clear(&mut self) {
        self.bits = 0;
        self.dirty = true;
    }
}

/// Visits registry entries in ID order regardless of insertion order.
pub struct ActivityBitIter(u32);

impl ActivityBitIter {
    pub fn has_next(&self) -> bool {
        self.0 != 0
    }

    pub fn next_activity(&mut self) -> Result<i32, CursorError> {
        self.next().ok_or(CursorError::Exhausted)
    }
}

impl Iterator for ActivityBitIter {
    type Item = i32;

    fn next(&mut self) -> Option<Self::Item> {
        if !self.has_next() {
            return None;
        }
        let id = self.0.trailing_zeros() as i32;
        self.0 &= self.0 - 1;
        Some(id)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.0.count_ones() as usize;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for ActivityBitIter {}
impl std::iter::FusedIterator for ActivityBitIter {}

#[derive(Clone, Debug)]
pub struct ActivityArrayMap<V> {
    entries: Vec<(i32, V)>,
    bits: u32,
    capacity: usize,
}

impl<V> Default for ActivityArrayMap<V> {
    fn default() -> Self {
        Self::with_capacity(0)
    }
}

impl<V> ActivityArrayMap<V> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
            bits: 0,
            capacity,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn raw(&self) -> &[(i32, V)] {
        &self.entries
    }

    fn index(&self, id: i32) -> Option<usize> {
        self.contains_key(id)
            .then(|| self.entries.iter().position(|(key, _)| *key == id))
            .flatten()
    }

    pub fn put(&mut self, id: i32, value: Option<V>) -> Option<V> {
        let Some(value) = value else {
            return self.remove(id);
        };
        if let Some(index) = self.index(id) {
            return Some(std::mem::replace(&mut self.entries[index].1, value));
        }
        let bit = mask(id);
        if bit != 0 {
            if self.entries.len() == self.capacity {
                let capacity = (self.capacity + self.capacity / 2).max(2);
                self.entries.reserve_exact(capacity - self.entries.len());
                self.capacity = capacity;
            }
            self.entries.push((id, value));
            self.bits |= bit;
        }
        None
    }

    pub fn get(&self, id: i32) -> Option<&V> {
        self.index(id).map(|index| &self.entries[index].1)
    }

    pub fn get_value(&self, id: i32) -> Option<&V> {
        self.get(id)
    }

    pub fn put_all(&mut self, entries: impl IntoIterator<Item = (i32, Option<V>)>) {
        for (id, value) in entries {
            self.put(id, value);
        }
    }

    pub fn contains_entry(&self, id: i32, value: &V) -> bool
    where
        V: PartialEq,
    {
        self.get(id) == Some(value)
    }

    pub fn remove_entry(&mut self, id: i32, value: &V) -> bool
    where
        V: PartialEq,
    {
        self.contains_entry(id, value) && self.remove(id).is_some()
    }

    pub fn remove_value(&mut self, value: &V) -> bool
    where
        V: PartialEq,
    {
        let Some(index) = self.entries.iter().position(|(_, stored)| value == stored) else {
            return false;
        };
        self.remove_at(index);
        true
    }

    pub fn cursor(&mut self) -> ActivityMapCursor<'_, V> {
        ActivityMapCursor {
            map: self,
            next: 0,
            last: None,
        }
    }

    pub fn get_mut(&mut self, id: i32) -> Option<&mut V> {
        self.index(id).map(|index| &mut self.entries[index].1)
    }

    pub fn contains_key(&self, id: i32) -> bool {
        self.bits & mask(id) != 0
    }

    pub fn contains_value(&self, value: &V) -> bool
    where
        V: PartialEq,
    {
        self.values().any(|entry| entry == value)
    }

    pub fn remove(&mut self, id: i32) -> Option<V> {
        let index = self.index(id)?;
        Some(self.remove_at(index))
    }

    fn remove_at(&mut self, index: usize) -> V {
        let (id, value) = self.entries.remove(index);
        self.bits &= !mask(id);
        value
    }

    pub fn retain(&mut self, mut keep: impl FnMut(i32, &mut V) -> bool) {
        self.entries.retain_mut(|(id, value)| {
            if keep(*id, value) {
                true
            } else {
                self.bits &= !mask(*id);
                false
            }
        });
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (i32, &V)> {
        self.entries.iter().map(|(id, value)| (*id, value))
    }

    pub fn keys(&self) -> impl ExactSizeIterator<Item = i32> + '_ {
        self.iter().map(|(id, _)| id)
    }

    pub fn values(&self) -> impl ExactSizeIterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn java_hash(&self, mut value_hash: impl FnMut(&V) -> i32) -> i32 {
        self.iter()
            .map(|(id, value)| activity_hash(id) ^ value_hash(value))
            .fold(0, i32::wrapping_add)
    }

    pub fn clear(&mut self) {
        self.bits = 0;
        self.entries.clear();
    }
}

impl<V: PartialEq> PartialEq for ActivityArrayMap<V> {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits && self.iter().all(|(id, value)| other.get(id) == Some(value))
    }
}

impl<V: Eq> Eq for ActivityArrayMap<V> {}

/// Shared removal behavior for the map's live key, value, and entry views.
pub struct ActivityMapCursor<'a, V> {
    map: &'a mut ActivityArrayMap<V>,
    next: usize,
    last: Option<usize>,
}

impl<V> ActivityMapCursor<'_, V> {
    pub fn has_next(&self) -> bool {
        self.next < self.map.len()
    }

    pub fn next_entry(&mut self) -> Result<(i32, &V), CursorError> {
        let (id, value) = self
            .map
            .entries
            .get(self.next)
            .ok_or(CursorError::Exhausted)?;
        self.last = Some(self.next);
        self.next += 1;
        Ok((*id, value))
    }

    pub fn next_key(&mut self) -> Result<i32, CursorError> {
        self.next_entry().map(|(id, _)| id)
    }

    pub fn next_value(&mut self) -> Result<&V, CursorError> {
        self.next_entry().map(|(_, value)| value)
    }

    pub fn next_snapshot(&mut self) -> Result<ActivityMapEntry<V>, CursorError>
    where
        V: Clone,
    {
        self.next_entry().map(|(id, value)| ActivityMapEntry {
            id,
            value: Some(value.clone()),
        })
    }

    pub fn remove_last(&mut self) -> Result<V, CursorError> {
        let index = self.last.take().ok_or(CursorError::NoCurrent)?;
        self.next = index;
        Ok(self.map.remove_at(index))
    }
}

/// An entry retains the value seen when it was returned, and set_value
/// writes through to the map by key even if the key has since been removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityMapEntry<V> {
    id: i32,
    value: Option<V>,
}

impl<V> ActivityMapEntry<V> {
    pub fn key(&self) -> i32 {
        self.id
    }

    pub fn value(&self) -> Option<&V> {
        self.value.as_ref()
    }

    pub fn set_value(&mut self, map: &mut ActivityArrayMap<V>, value: Option<V>) -> Option<V>
    where
        V: Clone,
    {
        map.put(self.id, value.clone());
        std::mem::replace(&mut self.value, value)
    }

    pub fn java_hash(&self, value_hash: impl FnOnce(&V) -> i32) -> i32 {
        activity_hash(self.id) ^ self.value.as_ref().map_or(0, value_hash)
    }
}

impl<V: std::fmt::Display> std::fmt::Display for ActivityMapEntry<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(value) = &self.value {
            write!(f, "{}={value}", self.id)
        } else {
            write!(f, "{}=null", self.id)
        }
    }
}

#[derive(Clone, Debug)]
pub struct BehaviorControlArraySet<T> {
    elements: Vec<T>,
    running: i32,
    capacity: usize,
}

impl<T> Default for BehaviorControlArraySet<T> {
    fn default() -> Self {
        Self {
            elements: Vec::new(),
            running: 0,
            capacity: 0,
        }
    }
}

impl<T> BehaviorControlArraySet<T> {
    pub fn raw(&self) -> &[T] {
        &self.elements
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.elements.iter()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The Java backing-array shape, including empty slots after the live prefix.
    pub fn raw_slots(&self) -> impl ExactSizeIterator<Item = Option<&T>> {
        (0..self.capacity).map(|index| self.elements.get(index))
    }

    pub fn to_array(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.elements.clone()
    }

    pub fn to_array_into(&self, target: &mut Vec<Option<T>>)
    where
        T: Clone,
    {
        super::copy_to_array(self.iter().cloned(), target);
    }

    pub fn cursor(&mut self) -> BehaviorCursor<'_, T> {
        BehaviorCursor {
            set: self,
            next: 0,
            removable: false,
        }
    }

    pub fn java_hash(&self, value_hash: impl FnMut(&T) -> i32) -> i32 {
        self.iter().map(value_hash).fold(0, i32::wrapping_add)
    }

    pub fn inc(&mut self) {
        self.running = self.running.wrapping_add(1);
    }

    pub fn dec(&mut self) {
        self.running = self.running.wrapping_sub(1);
    }

    pub fn running(&self) -> bool {
        self.running != 0
    }

    pub fn len(&self) -> usize {
        self.elements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    pub fn clear(&mut self) {
        self.elements.clear();
    }

    pub fn retain(&mut self, keep: impl FnMut(&T) -> bool) {
        self.elements.retain(keep);
    }
}

impl<T: PartialEq> PartialEq for BehaviorControlArraySet<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|value| other.contains(value))
    }
}

impl<T: Eq> Eq for BehaviorControlArraySet<T> {}

impl<T: PartialEq> BehaviorControlArraySet<T> {
    pub fn contains(&self, value: &T) -> bool {
        self.find_key(value).is_some()
    }

    pub fn add(&mut self, value: T) -> bool {
        if self.contains(&value) {
            return false;
        }
        if self.elements.len() == self.capacity {
            let capacity = (self.capacity * 2).max(2);
            self.elements.reserve_exact(capacity - self.elements.len());
            self.capacity = capacity;
        }
        self.elements.push(value);
        true
    }

    pub fn remove(&mut self, value: &T) -> bool {
        let Some(index) = self.find_key(value) else {
            return false;
        };
        self.elements.remove(index);
        true
    }

    fn find_key(&self, value: &T) -> Option<usize> {
        self.elements.iter().rposition(|existing| existing == value)
    }
}

pub struct BehaviorCursor<'a, T> {
    set: &'a mut BehaviorControlArraySet<T>,
    next: usize,
    removable: bool,
}

impl<T> BehaviorCursor<'_, T> {
    pub fn has_next(&self) -> bool {
        self.next < self.set.len()
    }

    pub fn next_control(&mut self) -> Result<&T, CursorError> {
        let value = self
            .set
            .elements
            .get(self.next)
            .ok_or(CursorError::Exhausted)?;
        self.removable = true;
        self.next += 1;
        Ok(value)
    }

    pub fn skip(&mut self, count: i32) -> Result<usize, String> {
        let count =
            usize::try_from(count).map_err(|_| format!("Argument must be nonnegative: {count}"))?;
        let count = count.min(self.set.len() - self.next);
        self.next += count;
        self.removable |= count != 0;
        Ok(count)
    }

    pub fn for_each_remaining(&mut self, mut visit: impl FnMut(&T)) {
        while self.has_next() {
            let index = self.next;
            self.next += 1;
            visit(&self.set.elements[index]);
        }
    }

    pub fn remove_last(&mut self) -> Result<T, CursorError> {
        // Canvas checks the last next/skip call, then removes the element just
        // behind the cursor, even after forEachRemaining moved the cursor.
        if !std::mem::take(&mut self.removable) {
            return Err(CursorError::NoCurrent);
        }
        self.next -= 1;
        Ok(self.set.elements.remove(self.next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_bits_follow_registry_order_and_mark_changes() {
        let mut bits = ActivityBitSet::default();
        assert!(bits.unset_dirty());
        assert!(bits.add(25));
        assert!(bits.add(0));
        assert!(bits.unset_dirty());
        for id in [25, 26, 31, 32, -1, i32::MAX] {
            assert!(!bits.add(id));
        }
        assert!(!bits.unset_dirty());
        assert_eq!(bits.iter().collect::<Vec<_>>(), [0, 25]);
        assert_eq!(bits.bits(), 0x0200_0001);
        assert_eq!(activity_name(25), Some("dig"));
        assert_eq!(bits.java_hash(), 3_159_073);
        assert!(bits.remove(25));
        assert!(bits.unset_dirty());
        bits.clear();
        assert!(bits.unset_dirty());
        bits.clear();
        assert!(bits.unset_dirty());
    }

    #[test]
    fn activity_map_replaces_in_place_and_compacts_removal() {
        let mut map = ActivityArrayMap::default();
        map.put(25, Some(1));
        map.put(0, Some(2));
        map.put(4, Some(3));
        assert_eq!(map.put(0, Some(4)), Some(2));
        assert_eq!(map.put(25, None), Some(1));
        map.put(32, Some(9));
        assert_eq!(
            map.iter().map(|(k, v)| (k, *v)).collect::<Vec<_>>(),
            [(0, 4), (4, 3)]
        );
        map.retain(|key, _| key == 4);
        assert_eq!(map.get(0), None);
        assert_eq!(map.get(4), Some(&3));
    }

    #[test]
    fn behavior_set_preserves_order_and_separate_running_counter() {
        let mut set = BehaviorControlArraySet::default();
        assert!(set.add("walk"));
        assert!(set.add("wait"));
        assert!(!set.add("walk"));
        assert!(set.remove(&"walk"));
        assert!(set.add("walk"));
        assert_eq!(set.raw(), ["wait", "walk"]);
        set.inc();
        set.clear();
        assert!(set.running());
        assert!(set.is_empty());
        set.dec();
        assert!(!set.running());
    }
}
