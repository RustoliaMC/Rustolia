//! RegionizedTaskQueue's one-shot work, independent of delayed location tasks.
//! The worker and producers share the region's queue. Migration moves pending
//! entries between queues while handles keep referring to the same task.

use crate::data::RegionData;
use crate::region::{ChunkPos, RegionId, Regionizer};
use crate::scheduler::TickWorld;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

/// Canvas polls each queue from Blocking through Idle. COMPLETING is a
/// terminal task state, represented by `QueueTask::priority()` returning None.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Blocking,
    Highest,
    Higher,
    High,
    #[default]
    Normal,
    Low,
    Lower,
    Lowest,
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueKind {
    Tick,
    Chunk,
}

type Callback = Box<dyn FnOnce() + Send>;
type RegionCallback = Box<dyn FnOnce(Option<&mut QueueScope<'_>>) + Send>;

/// Bound at execution, after any topology changes and without retaining
/// a reference to the worker or world in a queued callback.
pub(crate) struct QueueScope<'a> {
    pub live: &'a TickWorld,
    pub data: &'a mut RegionData,
}

type Buckets = [VecDeque<QueueTask>; Priority::Idle as usize + 1];

// Like Java's finally block, release the ticket after invocation, cancellation
// or unwinding through a failing callback. Neither mutex is held at this point.
struct Release(Option<Callback>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.take().unwrap()();
    }
}

struct Pending {
    priority: Priority,
    owner: Weak<Mutex<Queues>>,
    run: RegionCallback,
    _release: Release,
}

struct Task {
    chunk: ChunkPos,
    kind: QueueKind,
    pending: Mutex<Option<Pending>>,
}

/// A claim and a cancellation compete to take one pending callback. Only
/// the winner can run or drop it. All handle clones observe the same state.
#[derive(Clone)]
pub struct QueueTask(Arc<Task>);

impl fmt::Debug for QueueTask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QueueTask")
            .field("chunk", &self.0.chunk)
            .field("kind", &self.0.kind)
            .field("priority", &self.priority())
            .finish()
    }
}

impl QueueTask {
    pub fn priority(&self) -> Option<Priority> {
        self.0.pending.lock().unwrap().as_ref().map(|p| p.priority)
    }

    pub fn cancel(&self) -> bool {
        let pending = self.0.pending.lock().unwrap().take();
        pending.is_some()
    }

    pub fn set_priority(&self, priority: Priority) -> bool {
        self.update(priority, |old| old != priority)
    }

    pub fn raise_priority(&self, priority: Priority) -> bool {
        self.update(priority, |old| old > priority)
    }

    pub fn lower_priority(&self, priority: Priority) -> bool {
        self.update(priority, |old| old < priority)
    }

    fn update(&self, priority: Priority, allowed: impl Fn(Priority) -> bool) -> bool {
        loop {
            // Always lock queue before task. Read the weak route separately,
            // then check it again in case a concurrent merge or split moved us.
            let owner = self
                .0
                .pending
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|p| p.owner.upgrade());
            let Some(owner) = owner else { return false };
            let mut queues = owner.lock().unwrap();
            let mut state = self.0.pending.lock().unwrap();
            let Some(pending) = state.as_mut() else {
                return false;
            };
            if pending.owner.as_ptr() != Arc::as_ptr(&owner) {
                continue;
            }
            if queues.retired || !allowed(pending.priority) {
                return false;
            }
            pending.priority = priority;
            // Java enqueues another reference. Leaving the old one preserves
            // FIFO order when a task returns to its original priority.
            queues.push(self.clone(), priority);
            return true;
        }
    }
}

#[derive(Default)]
struct Queues {
    buckets: [Buckets; 2],
    retired: bool,
}

impl Queues {
    fn push(&mut self, task: QueueTask, priority: Priority) {
        self.buckets[task.0.kind as usize][priority as usize].push_back(task);
    }

    fn claim(&mut self, kind: QueueKind) -> Option<Pending> {
        for (index, bucket) in self.buckets[kind as usize].iter_mut().enumerate() {
            while let Some(task) = bucket.pop_front() {
                let mut state = task.0.pending.lock().unwrap();
                if state.as_ref().is_some_and(|p| p.priority as usize <= index) {
                    return state.take();
                }
            }
        }
        None
    }
}

impl Drop for Queues {
    fn drop(&mut self) {
        // External handles must not keep an abandoned task runnable.
        for bucket in self.buckets.iter_mut().flatten() {
            for task in bucket.drain(..) {
                task.cancel();
            }
        }
    }
}

/// Shared submission point for a single region. The scheduler only polls
/// and drains on the owning worker, and migrates while owners are inactive.
#[derive(Clone, Default)]
pub struct RegionQueue(Arc<Mutex<Queues>>);

impl RegionQueue {
    /// The non-panicking finish hook releases the section hold exactly once.
    /// Submitting through an already retired queue cancels the new task.
    pub fn push(
        &self,
        chunk: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        callback: impl FnOnce() + Send + 'static,
        on_finish: impl FnOnce() + Send + 'static,
    ) -> QueueTask {
        self.push_scoped(chunk, kind, priority, move |_| callback(), on_finish)
    }

    /// Standalone queues carry plain callbacks. On the scheduler's private
    /// queues, the executing worker supplies its current exclusive claim.
    pub(crate) fn push_scoped(
        &self,
        chunk: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        callback: impl FnOnce(Option<&mut QueueScope<'_>>) + Send + 'static,
        on_finish: impl FnOnce() + Send + 'static,
    ) -> QueueTask {
        let task = QueueTask(Arc::new(Task {
            chunk,
            kind,
            pending: Mutex::new(Some(Pending {
                priority,
                owner: Arc::downgrade(&self.0),
                run: Box::new(callback),
                _release: Release(Some(Box::new(on_finish))),
            })),
        }));
        let mut queues = self.0.lock().unwrap();
        if queues.retired {
            drop(queues);
            task.cancel();
        } else {
            queues.push(task.clone(), priority);
        }
        task
    }

    /// Counts physical queue entries, including stale references from
    /// cancellations and priority changes, just like getScheduledTasks.
    pub fn scheduled(&self, kind: QueueKind) -> usize {
        self.0.lock().unwrap().buckets[kind as usize]
            .iter()
            .map(VecDeque::len)
            .sum()
    }

    pub fn has_tasks(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .buckets
            .iter()
            .flatten()
            .any(|bucket| !bucket.is_empty())
    }

    pub fn execute(&self, kind: QueueKind) -> bool {
        self.execute_scoped(kind, None)
    }

    pub(crate) fn execute_scoped(
        &self,
        kind: QueueKind,
        scope: Option<&mut QueueScope<'_>>,
    ) -> bool {
        let pending = self.0.lock().unwrap().claim(kind);
        let Some(pending) = pending else { return false };
        (pending.run)(scope);
        true
    }

    /// Snapshot the two budgets, then alternate tick, chunk and world-global
    /// chunk work. New submissions can compete for the remaining local slots.
    pub fn drain(&self, execute_global: impl FnMut() -> bool) {
        self.drain_scoped(None, execute_global);
    }

    pub(crate) fn drain_scoped(
        &self,
        mut scope: Option<&mut QueueScope<'_>>,
        mut execute_global: impl FnMut() -> bool,
    ) {
        let mut ticks = self.scheduled(QueueKind::Tick);
        let mut chunks = self.scheduled(QueueKind::Chunk);
        let mut global = true;
        while ticks > 0 || chunks > 0 || global {
            if ticks > 0 {
                ticks = if self.execute_scoped(QueueKind::Tick, scope.as_deref_mut()) {
                    ticks - 1
                } else {
                    0
                };
            }
            if chunks > 0 {
                chunks = if self.execute_scoped(QueueKind::Chunk, scope.as_deref_mut()) {
                    chunks - 1
                } else {
                    0
                };
            }
            global = global && execute_global();
        }
    }

    /// Source tasks come before target tasks of equal priority.
    pub fn merge(&self, source: Self) {
        assert!(!Arc::ptr_eq(&source.0, &self.0));
        let (mut from, mut to) = if Arc::as_ptr(&source.0) < Arc::as_ptr(&self.0) {
            (source.0.lock().unwrap(), self.0.lock().unwrap())
        } else {
            let to = self.0.lock().unwrap();
            (source.0.lock().unwrap(), to)
        };
        assert!(!to.retired && !from.retired);
        from.retired = true;
        for (source, target) in from
            .buckets
            .iter_mut()
            .flatten()
            .zip(to.buckets.iter_mut().flatten())
        {
            for task in source.drain(..).rev() {
                if let Some(pending) = task.0.pending.lock().unwrap().as_mut() {
                    pending.owner = Arc::downgrade(&self.0);
                }
                target.push_front(task);
            }
        }
    }

    /// A live task's ticket holds its section. Terminal references can
    /// outlive their ticket and may point at a section that was reclaimed.
    pub fn split(self, regions: &Regionizer) -> HashMap<RegionId, Self> {
        let mut targets = HashMap::<RegionId, Self>::new();
        let mut queues = self.0.lock().unwrap();
        assert!(!queues.retired);
        queues.retired = true;
        for (kind, buckets) in queues.buckets.iter_mut().enumerate() {
            for (priority, bucket) in buckets.iter_mut().enumerate() {
                for task in bucket.drain(..).rev() {
                    let Some(id) = regions.owner(task.0.chunk) else {
                        assert!(task.priority().is_none(), "a live task holds its section");
                        continue;
                    };
                    let target = targets.entry(id).or_default();
                    let mut to = target.0.lock().unwrap();
                    if let Some(pending) = task.0.pending.lock().unwrap().as_mut() {
                        pending.owner = Arc::downgrade(&target.0);
                    }
                    to.buckets[kind][priority].push_front(task);
                }
            }
        }
        targets
    }

    /// Cancel pending work outside the queue lock, including callbacks
    /// holding a clone of this queue.
    pub fn close(&self) {
        let pending = {
            let mut queues = self.0.lock().unwrap();
            queues.retired = true;
            std::mem::take(&mut queues.buckets)
        };
        for task in pending.into_iter().flatten().flatten() {
            task.cancel();
        }
    }
}
