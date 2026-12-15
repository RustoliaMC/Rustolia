//! Shared state machine for Folia's location, entity and global tasks. The owning
//! scheduler runs the typed callback. Any thread may cancel via TaskHandle.

use crate::region::{ChunkOrder, ChunkPos, RegionId, Regionizer};
use crate::scheduler::Tick;
use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    Idle,
    Running,
    CancelledRunning,
    Finished,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelledState {
    CancelledByCaller,
    Running,
    NextRunsCancelled,
    NextRunsCancelledAlready,
    AlreadyExecuted,
    CancelledAlready,
}

type Callback<T> = Box<dyn FnMut(&TaskHandle, T) + Send>;

struct State<T> {
    execution: ExecutionState,
    callback: Option<Callback<T>>,
}

// Handles erase the callback argument type. Only the queue's ScheduledTask<T>
// retains the ability to invoke the callback with the matching tick type.
trait Control: Send + Sync {
    fn execution_state(&self) -> ExecutionState;
    fn cancel(&self, repeating: bool) -> CancelledState;
}

impl<T> Control for Mutex<State<T>> {
    fn execution_state(&self) -> ExecutionState {
        self.lock().unwrap().execution
    }

    fn cancel(&self, repeating: bool) -> CancelledState {
        use CancelledState as Outcome;
        use ExecutionState::*;
        let mut state = self.lock().unwrap();
        match state.execution {
            Idle => {
                state.execution = Cancelled;
                // Dropping captured data can run arbitrary code. Release the lock first.
                let callback = state.callback.take();
                drop(state);
                drop(callback);
                Outcome::CancelledByCaller
            }
            Running if repeating => {
                state.execution = CancelledRunning;
                Outcome::NextRunsCancelled
            }
            Running => Outcome::Running,
            CancelledRunning => Outcome::NextRunsCancelledAlready,
            Finished => Outcome::AlreadyExecuted,
            Cancelled => Outcome::CancelledAlready,
        }
    }
}

#[derive(Clone)]
pub struct TaskHandle {
    state: Arc<dyn Control>,
    repeating: bool,
}

impl TaskHandle {
    pub fn execution_state(&self) -> ExecutionState {
        self.state.execution_state()
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(
            self.execution_state(),
            ExecutionState::Cancelled | ExecutionState::CancelledRunning
        )
    }

    pub fn is_repeating(&self) -> bool {
        self.repeating
    }

    pub fn cancel(&self) -> CancelledState {
        self.state.cancel(self.repeating)
    }
}

pub(crate) struct ScheduledTask<T> {
    state: Arc<Mutex<State<T>>>,
    period: Option<i64>,
}

impl<T: 'static> ScheduledTask<T> {
    pub fn new(period: Option<i64>, callback: Callback<T>) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                execution: ExecutionState::Idle,
                callback: Some(callback),
            })),
            period,
        }
    }

    pub fn handle(&self) -> TaskHandle {
        TaskHandle {
            state: self.state.clone(),
            repeating: self.is_repeating(),
        }
    }

    pub fn is_repeating(&self) -> bool {
        self.period.is_some()
    }

    fn invoke(&self, tick: T) -> Option<Callback<T>> {
        let mut callback = {
            let mut state = self.state.lock().unwrap();
            let callback = state.callback.take()?;
            state.execution = ExecutionState::Running;
            callback
        };
        // Report through the panic hook, then continue the other callbacks.
        let _ = catch_unwind(AssertUnwindSafe(|| callback(&self.handle(), tick)));
        Some(callback)
    }

    /// Entity retirement still claims the task as running, but both one-shot
    /// and repeating handles end in Cancelled after the retire callback.
    pub fn run_retired(&self, event: T) {
        if let Some(_callback) = self.invoke(event) {
            self.state.lock().unwrap().execution = ExecutionState::Cancelled;
        }
    }

    /// A callback can cancel itself or be cancelled concurrently. Java's
    /// location and global schedulers differ in which state remains visible
    /// after a cancelled repeating callback returns.
    pub fn run(&self, tick: T, cancelled_after_return: ExecutionState) -> Option<i64> {
        use ExecutionState::*;
        let callback = self.invoke(tick)?;
        let mut state = self.state.lock().unwrap();
        if self.period.is_none() {
            state.execution = Finished;
        } else if state.execution == Running {
            state.execution = Idle;
            state.callback = Some(callback);
            return self.period;
        } else {
            state.execution = cancelled_after_return;
        }
        None
    }
}

impl<T> Drop for ScheduledTask<T> {
    fn drop(&mut self) {
        // A dropped scheduler must not leave pending tasks appearing runnable.
        self.state.cancel(self.period.is_some());
    }
}

struct Section {
    origin: ChunkPos,
    deadlines: HashMap<i64, Vec<ScheduledTask<Tick>>>,
}

struct Due {
    key: ChunkPos,
    origin: ChunkPos,
    tasks: Vec<ScheduledTask<Tick>>,
}

// The worker and its in-flight claim share one clock. Tick and chunk work
// see the previous count until FoliaRegionScheduler.tick advances it.
#[derive(Default)]
struct Deadlines {
    current: i64,
    order: ChunkOrder,
    sections: HashMap<ChunkPos, Section>,
    // Avoid walking every section in ticks without location callbacks.
    pending: BTreeSet<i64>,
}

impl Deadlines {
    // Sections move as a unit. A section cannot be owned by both regions.
    fn attach(&mut self, key: ChunkPos, section: Section) {
        self.pending.extend(section.deadlines.keys().copied());
        self.order.add(key);
        assert!(self.sections.insert(key, section).is_none());
    }

    fn due(&mut self) -> Vec<Due> {
        // Interrupted ticks that never reached this phase do not advance it.
        self.current = self.current.wrapping_add(1);
        let now = self.current;
        let mut due = Vec::new();
        if !self.pending.remove(&now) {
            return due;
        }
        let sections = &mut self.sections;
        self.order.retain(|key| {
            let section = sections.get_mut(&key).unwrap();
            if let Some(tasks) = section.deadlines.remove(&now) {
                due.push(Due {
                    key,
                    origin: section.origin,
                    tasks,
                });
                if section.deadlines.is_empty() {
                    sections.remove(&key);
                    return false;
                }
            }
            true
        });
        due
    }
}

#[derive(Clone, Default)]
pub(crate) struct TaskQueue(Arc<Mutex<Deadlines>>);

impl TaskQueue {
    pub fn insert(
        &self,
        key: ChunkPos,
        origin: ChunkPos,
        delay: i64,
        scheduled: ScheduledTask<Tick>,
    ) {
        let mut queue = self.0.lock().unwrap();
        let deadline = queue.current.wrapping_add(delay);
        queue.pending.insert(deadline);
        queue.order.add(key);
        queue
            .sections
            .entry(key)
            .or_insert_with(|| Section {
                origin,
                deadlines: HashMap::new(),
            })
            .deadlines
            .entry(deadline)
            .or_default()
            .push(scheduled);
    }

    /// Detach all due lists before entering user code. A nested callback
    /// precedes a repeat at the same deadline in its section.
    pub fn run_due(&self, tick: Tick) -> Vec<ChunkPos> {
        let due = self.0.lock().unwrap().due();
        let mut released = Vec::new();
        for section in due {
            for task in section.tasks {
                if let Some(period) = task.run(tick, ExecutionState::CancelledRunning) {
                    self.insert(section.key, section.origin, period, task);
                } else {
                    released.push(section.origin);
                }
            }
        }
        released
    }

    // A claim must be released before the region can merge or split.
    fn retire(self) -> Deadlines {
        Arc::into_inner(self.0)
            .expect("retiring a claimed location queue")
            .into_inner()
            .unwrap()
    }

    fn inactive(&mut self) -> &mut Deadlines {
        Arc::get_mut(&mut self.0)
            .expect("editing a claimed location queue")
            .get_mut()
            .unwrap()
    }

    pub fn merge(&mut self, from: Self) {
        let mut source = from.retire();
        let queue = self.inactive();
        // A recovered region can have fewer location phases than ticks.
        // Rebase deadlines against the clocks that scheduled them.
        let offset = queue.current.wrapping_sub(source.current);
        for key in source.order.keys() {
            let mut section = source.sections.remove(&key).unwrap();
            if offset != 0 {
                section.deadlines = section
                    .deadlines
                    .into_iter()
                    .map(|(at, tasks)| (at.wrapping_add(offset), tasks))
                    .collect();
            }
            queue.attach(key, section);
        }
    }

    pub fn split(self, regions: &Regionizer, children: &[RegionId]) -> HashMap<RegionId, Self> {
        let mut parent = self.retire();
        let mut queues = HashMap::with_capacity(children.len());
        for &child in children {
            let deadlines = Deadlines {
                current: parent.current,
                ..Deadlines::default()
            };
            queues.insert(child, Self(Arc::new(Mutex::new(deadlines))));
        }
        for key in parent.order.keys() {
            let section = parent.sections.remove(&key).unwrap();
            let owner = regions
                .owner(section.origin)
                .expect("a task holds its section");
            queues
                .get_mut(&owner)
                .unwrap()
                .inactive()
                .attach(key, section);
        }
        queues
    }
}
