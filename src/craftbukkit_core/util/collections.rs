use std::collections::HashSet;
use std::hash::Hash;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

pub struct LazyHashSet<T, F> {
    values: OnceLock<HashSet<T>>,
    factory: F,
}

impl<T: Eq + Hash, F: Fn() -> HashSet<T>> LazyHashSet<T, F> {
    pub fn new(factory: F) -> Self {
        Self {
            values: OnceLock::new(),
            factory,
        }
    }
    pub fn is_lazy(&self) -> bool {
        self.values.get().is_none()
    }
    pub fn values(&self) -> &HashSet<T> {
        self.values.get_or_init(&self.factory)
    }
    pub fn values_mut(&mut self) -> &mut HashSet<T> {
        self.values.get_or_init(&self.factory);
        self.values.get_mut().expect("the set was initialized")
    }
}

pub type LazyPlayerSet<T, F> = LazyHashSet<T, F>;

/// Safe replacement for the reusable backing array used by CraftBukkit.
#[derive(Clone, Debug)]
pub struct UnsafeList<T> {
    contents: Vec<T>,
}

impl<T> UnsafeList<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            contents: Vec::with_capacity(capacity),
        }
    }
    pub fn push(&mut self, value: T) {
        self.contents.push(value);
    }
    pub fn get(&self, index: usize) -> Option<&T> {
        self.contents.get(index)
    }
    pub fn as_slice(&self) -> &[T] {
        &self.contents
    }
    pub fn remove(&mut self, index: usize) -> Option<T> {
        (index < self.contents.len()).then(|| self.contents.remove(index))
    }
    pub fn truncate(&mut self, size: usize) {
        self.contents.truncate(size);
    }
    pub fn clear(&mut self) {
        self.contents.clear();
    }
    pub fn trim_to_size(&mut self) {
        self.contents.shrink_to_fit();
    }
}

#[derive(Debug)]
pub struct WeakCollection<T>(Vec<Weak<T>>);

impl<T> Default for WeakCollection<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> WeakCollection<T> {
    pub fn add(&mut self, value: &Arc<T>) {
        self.0.push(Arc::downgrade(value));
    }
    pub fn retain_live(&mut self) {
        self.0.retain(|value| value.strong_count() != 0);
    }
    pub fn iter(&self) -> impl Iterator<Item = Arc<T>> + '_ {
        self.0.iter().filter_map(Weak::upgrade)
    }
    pub fn remove(&mut self, value: &Arc<T>) -> bool {
        let pointer = Arc::downgrade(value);
        let Some(index) = self.0.iter().position(|entry| entry.ptr_eq(&pointer)) else {
            return false;
        };
        self.0.remove(index);
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaitError {
    AlreadyStarted,
    EvaluationPanicked,
}

enum WaitState<T> {
    Waiting,
    Running,
    Finished(Result<Arc<T>, WaitError>),
}

pub struct Waitable<T> {
    state: Mutex<WaitState<T>>,
    changed: Condvar,
}

impl<T> Default for Waitable<T> {
    fn default() -> Self {
        Self {
            state: Mutex::new(WaitState::Waiting),
            changed: Condvar::new(),
        }
    }
}

impl<T> Waitable<T> {
    pub fn run(&self, evaluate: impl FnOnce() -> T) -> Result<(), WaitError> {
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !matches!(*state, WaitState::Waiting) {
                return Err(WaitError::AlreadyStarted);
            }
            *state = WaitState::Running;
        }
        let result = catch_unwind(AssertUnwindSafe(evaluate))
            .map(Arc::new)
            .map_err(|_| WaitError::EvaluationPanicked);
        *self.state.lock().unwrap_or_else(|error| error.into_inner()) = WaitState::Finished(result);
        self.changed.notify_all();
        Ok(())
    }

    pub fn get(&self) -> Result<Arc<T>, WaitError> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            if let WaitState::Finished(result) = &*state {
                return result.clone();
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_lifetimes_and_waitable_completion() {
        let set = LazyHashSet::new(|| HashSet::from([1]));
        assert!(set.is_lazy());
        assert!(set.values().contains(&1));
        assert!(!set.is_lazy());
        let mut weak = WeakCollection::default();
        let value = Arc::new(7);
        weak.add(&value);
        assert_eq!(weak.iter().count(), 1);
        drop(value);
        assert_eq!(weak.iter().count(), 0);
        let waitable = Waitable::default();
        std::thread::scope(|scope| {
            scope.spawn(|| waitable.run(|| 7).unwrap());
            assert_eq!(*waitable.get().unwrap(), 7);
        });
        assert_eq!(waitable.run(|| 0), Err(WaitError::AlreadyStarted));
    }
}
