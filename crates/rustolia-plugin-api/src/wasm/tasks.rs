// SPDX-License-Identifier: GPL-3.0-only
//! Share handler IDs across tasks, commands and listeners. Release registry
//! borrows before invoking guest callbacks or calling the host.
use crate::{Result, scheduler::Task};
use std::{cell::RefCell, collections::BTreeMap};

#[derive(Default)]
struct Registry {
    next: u64,
    tasks: BTreeMap<u64, (Task, Option<u64>)>,
}
thread_local! {
    static STATE: RefCell<Registry> = RefCell::default();
}

// Startup IDs must be reproducible when the host rebuilds a trapped guest.
// Give later callbacks a fresh range so pending work from the previous guest
// cannot accidentally invoke a newly allocated callback with the same ID.
pub(crate) fn begin_runtime() {
    use std::hash::{BuildHasher, RandomState};
    let base = RandomState::new().hash_one(0_u64) & (u64::MAX >> 1);
    STATE.with_borrow_mut(|r| r.next = base.max(r.next));
}

pub(crate) fn clear() {
    STATE.with_borrow_mut(|r| *r = Registry::default());
}
pub(crate) fn insert(id: u64, callback: Task, other: Option<u64>) {
    STATE.with_borrow_mut(|r| r.tasks.insert(id, (callback, other)));
}

pub(crate) fn allocate() -> u64 {
    STATE.with_borrow_mut(|r| {
        r.next += 1;
        r.next
    })
}
pub(crate) fn remove_task(id: u64) {
    STATE.with_borrow_mut(|r| {
        if let Some((_, Some(other))) = r.tasks.remove(&id) {
            r.tasks.remove(&other);
        }
    });
}
pub(crate) fn teleport(on_complete: Option<Task>, submit: impl FnOnce(u64) -> Result) -> Result {
    let Some(callback) = on_complete else {
        return submit(0);
    };
    let id = allocate();
    insert(id, callback, None);
    submit(id).inspect_err(|_| remove_task(id))
}
pub(crate) fn handle_task(handler: u64, finished: bool) {
    let task = STATE.with_borrow(|r| r.tasks.get(&handler).map(|(task, _)| task.clone()));
    if finished {
        remove_task(handler)
    }
    if let Some(task) = task {
        task()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn teleport_completion_is_dispatched_once_and_removed_on_error() {
        clear();
        begin_runtime();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let callback: Task = Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let mut handler = 0;
        teleport(Some(callback.clone()), |id| {
            handler = id;
            Ok(())
        })
        .unwrap();
        assert_ne!(handler, 0);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        handle_task(handler, true);
        handle_task(handler, true);
        assert!(
            teleport(Some(callback), |id| {
                handler = id;
                Err("rejected".into())
            })
            .is_err()
        );
        handle_task(handler, true);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        teleport(None, |id| {
            assert_eq!(id, 0);
            Ok(())
        })
        .unwrap();
    }
}
