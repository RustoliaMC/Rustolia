//! JLine cleanup tasks run during explicit server shutdown.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HookId(u64);

type Hook = Box<dyn FnOnce() -> Result<(), String> + Send>;

/// A reusable JLine task. Clones have the same registration identity.
#[derive(Clone)]
pub struct ShutdownTask(Arc<dyn Fn() -> Result<(), String> + Send + Sync>);

impl ShutdownTask {
    pub fn new(task: impl Fn() -> Result<(), String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(task))
    }
}

enum Registration {
    Once(Hook),
    Shared(ShutdownTask),
}

#[derive(Default)]
pub struct ShutdownHooks {
    next_id: u64,
    hooks: Vec<(HookId, Registration)>,
    registered: bool,
}

impl ShutdownHooks {
    pub fn add(&mut self, task: impl FnOnce() -> Result<(), String> + Send + 'static) -> HookId {
        self.register(Registration::Once(Box::new(task)))
    }

    /// Each addition is a separate entry, even when the task has already been added.
    pub fn add_task(&mut self, task: &ShutdownTask) -> HookId {
        self.register(Registration::Shared(task.clone()))
    }

    fn register(&mut self, task: Registration) -> HookId {
        let id = HookId(self.next_id);
        self.next_id += 1;
        self.registered = true;
        self.hooks.push((id, task));
        id
    }

    pub fn is_registered(&self) -> bool {
        self.registered
    }

    pub fn remove(&mut self, id: HookId) -> bool {
        let index = self
            .hooks
            .iter()
            .position(|(candidate, _)| *candidate == id);
        self.remove_entry(index)
    }

    /// Removes the first registration of this task.
    pub fn remove_task(&mut self, task: &ShutdownTask) -> bool {
        let index = self.hooks.iter().position(|(_, candidate)| {
            matches!(candidate, Registration::Shared(candidate) if Arc::ptr_eq(&candidate.0, &task.0))
        });
        self.remove_entry(index)
    }

    fn remove_entry(&mut self, index: Option<usize>) -> bool {
        if let Some(index) = index {
            drop(self.hooks.remove(index));
        }
        if self.hooks.is_empty() {
            self.registered = false;
        }
        index.is_some()
    }

    /// Drains tasks in registration order and continues after failed hooks.
    /// The registration remains installed until a removal sees an empty task list.
    pub fn run_tasks(&mut self, mut warn: impl FnMut(&str)) {
        for (_, task) in self.hooks.drain(..) {
            match catch_unwind(AssertUnwindSafe(|| match task {
                Registration::Once(task) => task(),
                Registration::Shared(task) => (task.0)(),
            })) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => warn(&error),
                Err(_) => warn("Shutdown task panicked"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[test]
    fn duplicate_tasks_remove_one_entry_and_can_be_registered_again() {
        let mut hooks = ShutdownHooks::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let task = ShutdownTask::new({
            let runs = runs.clone();
            move || {
                runs.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        });
        assert!(!hooks.is_registered());
        let first = hooks.add_task(&task);
        hooks.add_task(&task);
        assert!(hooks.remove_task(&task));
        assert!(!hooks.remove(first));
        assert!(hooks.is_registered());
        hooks.run_tasks(|error| panic!("{error}"));
        assert_eq!(runs.load(Ordering::Relaxed), 1);
        assert!(hooks.is_registered());
        assert!(!hooks.remove_task(&task));
        assert!(!hooks.is_registered());
        hooks.add_task(&task);
        hooks.add_task(&task);
        hooks.run_tasks(|error| panic!("{error}"));
        assert_eq!(runs.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn explicit_shutdown_runs_fifo_and_keeps_going_after_failure() {
        let mut hooks = ShutdownHooks::default();
        let received = Arc::new(Mutex::new(Vec::new()));
        let first = received.clone();
        hooks.add(move || {
            first.lock().unwrap().push(1);
            Err("failed".into())
        });
        let removed = hooks.add(|| panic!("removed"));
        assert!(hooks.remove(removed));
        hooks.add(|| panic!("panic in task"));
        let second = received.clone();
        hooks.add(move || {
            second.lock().unwrap().push(2);
            Ok(())
        });
        let mut warnings = Vec::new();
        hooks.run_tasks(|warning| warnings.push(warning.to_owned()));
        hooks.run_tasks(|_| panic!("ran twice"));
        assert_eq!(*received.lock().unwrap(), [1, 2]);
        assert_eq!(warnings, ["failed", "Shutdown task panicked"]);
    }
}
