//! JLine cleanup tasks run during explicit server shutdown.
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HookId(u64);

type Hook = Box<dyn FnOnce() -> Result<(), String> + Send>;

#[derive(Default)]
pub struct ShutdownHooks {
    next_id: u64,
    hooks: Vec<(HookId, Hook)>,
}

impl ShutdownHooks {
    pub fn add(&mut self, task: impl FnOnce() -> Result<(), String> + Send + 'static) -> HookId {
        let id = HookId(self.next_id);
        self.next_id += 1;
        self.hooks.push((id, Box::new(task)));
        id
    }

    pub fn remove(&mut self, id: HookId) -> bool {
        let Some(index) = self
            .hooks
            .iter()
            .position(|(candidate, _)| *candidate == id)
        else {
            return false;
        };
        drop(self.hooks.remove(index));
        true
    }

    /// Canvas iterates registration order and continues after failed hooks.
    pub fn run_tasks(&mut self, mut warn: impl FnMut(&str)) {
        for (_, task) in self.hooks.drain(..) {
            match catch_unwind(AssertUnwindSafe(task)) {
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
    use std::sync::{Arc, Mutex};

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
        let second = received.clone();
        hooks.add(move || {
            second.lock().unwrap().push(2);
            Ok(())
        });
        let mut warnings = Vec::new();
        hooks.run_tasks(|warning| warnings.push(warning.to_owned()));
        hooks.run_tasks(|_| panic!("ran twice"));
        assert_eq!(*received.lock().unwrap(), [1, 2]);
        assert_eq!(warnings, ["failed"]);
    }
}
