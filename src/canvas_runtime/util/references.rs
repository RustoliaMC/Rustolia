use super::super::lock;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, Weak};
use std::thread::{self, ThreadId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanonicalReferenceError {
    AlreadySet,
    NotSet,
}

impl std::fmt::Display for CanonicalReferenceError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::AlreadySet => "Value already set",
            Self::NotSet => "Value not set",
        })
    }
}

impl std::error::Error for CanonicalReferenceError {}

#[derive(Debug)]
pub struct CanonicalReference<T>(OnceLock<T>);

impl<T> Default for CanonicalReference<T> {
    fn default() -> Self {
        Self(OnceLock::new())
    }
}

impl<T> CanonicalReference<T> {
    pub fn new(value: T) -> Self {
        Self(OnceLock::from(value))
    }

    pub fn from_optional(value: Option<T>) -> Self {
        match value {
            Some(value) => Self::new(value),
            None => Self::default(),
        }
    }

    /// A null assignment leaves an empty reference available for a later set.
    pub fn set_optional(&self, value: Option<T>) -> Result<Option<&T>, CanonicalReferenceError> {
        if self.is_set() {
            return Err(CanonicalReferenceError::AlreadySet);
        }
        if let Some(value) = value {
            self.set_value(value)
                .map_err(|_| CanonicalReferenceError::AlreadySet)?;
            return Ok(self.value_safe());
        }
        Ok(None)
    }

    pub fn set_value(&self, value: T) -> Result<(), T> {
        self.0.set(value)
    }

    pub fn value(&self) -> Option<&T> {
        self.0.get()
    }

    pub fn value_safe(&self) -> Option<&T> {
        self.value()
    }

    pub fn require_value(&self) -> Result<&T, CanonicalReferenceError> {
        self.value_safe().ok_or(CanonicalReferenceError::NotSet)
    }

    pub fn get_or_set_optional(
        &self,
        init: impl FnOnce() -> Option<T>,
    ) -> Result<Option<&T>, CanonicalReferenceError> {
        if let Some(value) = self.value_safe() {
            return Ok(Some(value));
        }
        self.set_optional(init())
    }

    pub fn is_set(&self) -> bool {
        self.value().is_some()
    }

    pub fn get_or_set(&self, init: impl FnOnce() -> T) -> &T {
        self.get_or_set_optional(|| Some(init()))
            .unwrap_or_else(|error| panic!("{error}"))
            .expect("initializer supplied a value")
    }
}

#[derive(Default)]
struct Writers {
    owner: Option<ThreadId>,
    depth: usize,
    next_ticket: u64,
    serving: u64,
}

/// Serializes copy-and-replace operations while allowing readers to retain snapshots.
pub struct LockedReference<T> {
    value: Mutex<Option<Arc<T>>>,
    writers: Mutex<Writers>,
    available: Condvar,
}

struct WritePermit<'a, T>(&'a LockedReference<T>);

impl<T> Drop for WritePermit<'_, T> {
    fn drop(&mut self) {
        let mut writers = lock(&self.0.writers);
        writers.depth -= 1;
        if writers.depth == 0 {
            writers.owner = None;
            writers.serving = writers.serving.wrapping_add(1);
            self.0.available.notify_all();
        }
    }
}

impl<T> Default for LockedReference<T> {
    fn default() -> Self {
        Self::new(None)
    }
}

impl<T> LockedReference<T> {
    pub fn new(value: Option<Arc<T>>) -> Self {
        Self {
            value: Mutex::new(value),
            writers: Mutex::default(),
            available: Condvar::new(),
        }
    }

    pub fn get_value(&self) -> Option<Arc<T>> {
        lock(&self.value).clone()
    }

    pub fn as_optional(&self) -> Option<Arc<T>> {
        self.get_value()
    }

    pub fn is_set(&self) -> bool {
        lock(&self.value).is_some()
    }

    fn begin_write(&self) -> WritePermit<'_, T> {
        let current = thread::current().id();
        let mut writers = lock(&self.writers);
        if writers.owner != Some(current) {
            let ticket = writers.next_ticket;
            writers.next_ticket = ticket.wrapping_add(1);
            writers = self
                .available
                .wait_while(writers, |state| state.serving != ticket)
                .unwrap_or_else(PoisonError::into_inner);
            writers.owner = Some(current);
        }
        writers.depth += 1;
        WritePermit(self)
    }

    pub fn swap_and_get(
        &self,
        update: impl FnOnce(Option<Arc<T>>) -> Option<Arc<T>>,
    ) -> Option<Arc<T>> {
        let _writer = self.begin_write();
        let next = update(self.get_value());
        let previous = std::mem::replace(&mut *lock(&self.value), next.clone());
        drop(previous);
        next
    }

    pub fn swap_value(&self, value: Option<Arc<T>>) {
        self.swap_with(|_| value);
    }

    pub fn swap_with(&self, update: impl FnOnce(Option<Arc<T>>) -> Option<Arc<T>>) {
        self.swap_and_get(update);
    }

    pub fn unset(&self) {
        self.swap_value(None);
    }
}

type WeakSlot<T> = Arc<Mutex<Option<Weak<T>>>>;

/// Snapshots the slots for iteration. Each slot is resolved only as it is visited.
pub struct WeakConcurrentCollection<T> {
    slots: Mutex<Vec<WeakSlot<T>>>,
}

impl<T> Default for WeakConcurrentCollection<T> {
    fn default() -> Self {
        Self {
            slots: Mutex::default(),
        }
    }
}

impl<T> WeakConcurrentCollection<T> {
    pub fn add(&self, value: &Arc<T>) -> bool {
        let mut slots = lock(&self.slots);
        slots.push(Arc::new(Mutex::new(Some(Arc::downgrade(value)))));
        let dead = slots.iter().filter(|slot| !Self::live(slot)).count();
        if dead > 0 && dead >= slots.len().div_ceil(4) {
            slots.retain(Self::live);
        }
        true
    }

    pub fn add_all<'a>(&self, values: impl IntoIterator<Item = &'a Arc<T>>) -> bool
    where
        T: 'a,
    {
        let mut changed = false;
        for value in values {
            changed |= self.add(value);
        }
        changed
    }

    pub fn to_array(&self) -> Vec<Arc<T>> {
        self.iter().collect()
    }

    pub fn to_array_into(&self, target: &mut Vec<Option<Arc<T>>>) {
        super::copy_to_array(self.iter(), target);
    }

    fn live(slot: &WeakSlot<T>) -> bool {
        lock(slot)
            .as_ref()
            .is_some_and(|weak| weak.strong_count() != 0)
    }

    fn resolve(slot: &WeakSlot<T>) -> Option<Arc<T>> {
        lock(slot).as_ref().and_then(Weak::upgrade)
    }

    pub fn iter(&self) -> WeakIter<'_, T> {
        WeakIter {
            owner: self,
            slots: lock(&self.slots).clone().into_iter(),
            pending: None,
            last: None,
        }
    }

    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        !lock(&self.slots).iter().any(Self::live)
    }

    pub fn clear(&self) {
        let mut slots = lock(&self.slots);
        for slot in slots.drain(..) {
            lock(&slot).take();
        }
    }

    pub fn compact(&self) {
        lock(&self.slots).retain(Self::live);
    }

    fn remove_slot(&self, target: &WeakSlot<T>) {
        let mut slots = lock(&self.slots);
        if let Some(index) = slots.iter().position(|slot| Arc::ptr_eq(slot, target)) {
            lock(&slots.remove(index)).take();
        }
    }
}

pub struct WeakIter<'a, T> {
    owner: &'a WeakConcurrentCollection<T>,
    slots: std::vec::IntoIter<WeakSlot<T>>,
    pending: Option<Arc<T>>,
    last: Option<Arc<T>>,
}

impl<T> WeakIter<'_, T> {
    pub fn has_next(&mut self) -> bool {
        if self.pending.is_none() {
            self.pending = self
                .slots
                .find_map(|slot| WeakConcurrentCollection::resolve(&slot));
        }
        self.pending.is_some()
    }

    pub fn next_value(&mut self) -> Result<Arc<T>, super::map::CursorError> {
        self.next().ok_or(super::map::CursorError::Exhausted)
    }
}

impl<T> Iterator for WeakIter<'_, T> {
    type Item = Arc<T>;

    fn next(&mut self) -> Option<Self::Item> {
        if !self.has_next() {
            return None;
        }
        let value = self.pending.take();
        self.last.clone_from(&value);
        value
    }
}

impl<T> std::iter::FusedIterator for WeakIter<'_, T> {}

impl<T: PartialEq> WeakIter<'_, T> {
    pub fn try_remove_last(&mut self) -> Result<(), &'static str> {
        self.remove_last()
            .map(|_| ())
            .ok_or("No element to remove, call next() first")
    }

    pub fn remove_last(&mut self) -> Option<bool> {
        self.last.take().map(|last| self.owner.remove(&last))
    }
}

impl<T: PartialEq> WeakConcurrentCollection<T> {
    pub fn contains(&self, value: &T) -> bool {
        self.iter().any(|entry| value.eq(&entry))
    }

    pub fn contains_all<'a>(&self, values: impl IntoIterator<Item = &'a T>) -> bool
    where
        T: 'a,
    {
        values.into_iter().all(|value| self.contains(value))
    }

    pub fn retain_all(&self, values: &[T]) -> bool {
        self.retain(|entry| values.iter().any(|value| entry.eq(value)))
    }

    pub fn remove(&self, value: &T) -> bool {
        let snapshot = lock(&self.slots).clone();
        snapshot.iter().any(|slot| {
            if Self::resolve(slot).is_some_and(|entry| value.eq(&entry)) {
                self.remove_slot(slot);
                true
            } else {
                false
            }
        })
    }

    pub fn remove_all(&self, values: &[T]) -> bool {
        self.retain(|entry| !values.iter().any(|value| entry.eq(value)))
    }

    pub fn retain(&self, mut keep: impl FnMut(&T) -> bool) -> bool {
        let snapshot = lock(&self.slots).clone();
        let mut changed = false;
        for slot in snapshot {
            if Self::resolve(&slot).is_some_and(|entry| !keep(&entry)) {
                self.remove_slot(&slot);
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn locked_reference_serializes_updates_and_recovers_after_unwind() {
        let reference = LockedReference::new(Some(Arc::new(0)));
        let original = reference.get_value().unwrap();
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        reference.swap_and_get(|value| Some(Arc::new(*value.unwrap() + 1)));
                    }
                });
            }
        });
        assert_eq!(*original, 0);
        assert!(
            catch_unwind(AssertUnwindSafe(
                || reference.swap_and_get(|_| panic!("update"))
            ))
            .is_err()
        );
        assert_eq!(*reference.get_value().unwrap(), 200);
        reference.swap_and_get(|_| {
            reference.swap_value(Some(Arc::new(201)));
            reference.get_value()
        });
        assert_eq!(*reference.get_value().unwrap(), 201);
        reference.unset();
        assert!(!reference.is_set());
        let poisoned = Mutex::new(1);
        let _ = catch_unwind(|| {
            let _guard = poisoned.lock().unwrap_or_else(PoisonError::into_inner);
            panic!("poison");
        });
        assert_eq!(*lock(&poisoned), 1);
    }

    #[test]
    fn weak_collection_keeps_duplicates_and_honors_clear_in_snapshot() {
        let collection = WeakConcurrentCollection::default();
        let value = Arc::new("alive");
        let dead = Arc::new("dead");
        collection.add(&value);
        collection.add(&value);
        collection.add(&dead);
        assert!(collection.remove(&"alive"));
        drop(dead);
        collection.compact();
        assert_eq!(collection.len(), 1);
        let snapshot = collection.iter();
        collection.clear();
        assert_eq!(snapshot.count(), 0);
        assert!(collection.is_empty());
        assert_eq!(Arc::strong_count(&value), 1);
        collection.add(&value);
        let mut snapshot = collection.iter();
        assert_eq!(snapshot.remove_last(), None);
        assert_eq!(snapshot.next().as_deref(), Some(&"alive"));
        assert_eq!(snapshot.remove_last(), Some(true));
        assert_eq!(snapshot.remove_last(), None);
        assert!(collection.is_empty());
    }
}
