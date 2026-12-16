//! ConcurrentUtil task groups and scheduled tick state.
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEADLINE_NOT_SET: i64 = i64::MIN;
pub const DEFAULT_GROUP_TIME_SLICE: Duration = Duration::from_millis(15);
pub const FLAG_ORDER_BY_STREAM: u64 = 1;

static NEXT_TICK: AtomicI64 = AtomicI64::new(0);

pub struct SchedulableTick<S, T> {
    id: i64,
    pub scheduled_start: i64,
    pub last_queue_insertion: i64,
    state: Option<S>,
    task: T,
}

pub trait TickTask<S>: Sized {
    fn run_tick(tick: &mut SchedulableTick<S, Self>) -> bool;
    fn has_tasks(&self) -> bool;
    fn run_tasks(&mut self, can_continue: &mut dyn FnMut() -> bool) -> bool;
}

impl<S, T> SchedulableTick<S, T> {
    pub fn new(task: T) -> Self {
        Self {
            id: NEXT_TICK.fetch_add(1, Relaxed),
            scheduled_start: DEADLINE_NOT_SET,
            last_queue_insertion: DEADLINE_NOT_SET,
            state: None,
            task,
        }
    }

    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn scheduled_start(&self) -> i64 {
        self.scheduled_start
    }

    /// A scheduled task may change its next deadline during its tick.
    pub fn set_scheduled_start(&mut self, scheduled_start: i64) {
        self.scheduled_start = scheduled_start;
    }

    pub fn state(&self) -> Option<&S> {
        self.state.as_ref()
    }
    pub fn task(&mut self) -> &mut T {
        &mut self.task
    }

    pub fn set_state(&mut self, state: S) -> bool {
        if self.state.is_some() {
            return false;
        }
        self.state = Some(state);
        true
    }

    /// Deadlines use a wrapping monotonic clock. Live deadlines must fit
    /// within one half of the clock's range.
    pub fn compare_start(&self, other: &Self) -> Ordering {
        self.scheduled_start
            .wrapping_sub(other.scheduled_start)
            .cmp(&0)
            .then_with(|| self.id.wrapping_sub(other.id).cmp(&0))
    }

    pub fn compare_insertion(&self, other: &Self) -> Ordering {
        // Canvas compares insertion timestamps as signed longs.
        self.last_queue_insertion
            .cmp(&other.last_queue_insertion)
            .then_with(|| self.id.wrapping_sub(other.id).cmp(&0))
    }
}

impl<S, T: TickTask<S>> SchedulableTick<S, T> {
    pub fn run_tick(&mut self) -> bool {
        T::run_tick(self)
    }
    pub fn has_tasks(&self) -> bool {
        self.task.has_tasks()
    }
    pub fn run_tasks(&mut self, mut can_continue: impl FnMut() -> bool) -> bool {
        self.task.run_tasks(&mut can_continue)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PriorityState {
    pub priority: Priority,
    pub sub_order: i64,
    pub stream: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PoolClosed;

type Job = Box<dyn FnOnce() + Send + 'static>;

struct Entry {
    queue: usize,
    order: PriorityState,
    queued: bool,
    job: Job,
}

type QueueKey = (Priority, i64, i64, u64);

fn queue_key(order: PriorityState, stream: bool, id: u64) -> QueueKey {
    (
        order.priority,
        if stream { order.stream } else { 0 },
        order.sub_order,
        id,
    )
}

#[derive(Default)]
struct QueueState {
    shutdown: bool,
    halted: bool,
    scheduled: u64,
    executed: u64,
    running: u64,
    ready: BTreeSet<QueueKey>,
}

struct GroupState {
    active_workers: usize,
    last_retrieved: i64,
    sub_order: Arc<AtomicI64>,
    queues: Vec<QueueState>,
    attached: BTreeSet<usize>,
    tasks: BTreeMap<u64, Entry>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Lifecycle {
    Running,
    Draining,
    Halted,
}

struct State {
    groups: Vec<GroupState>,
    lifecycle: Lifecycle,
    next_task: u64,
    sequence: i64,
    live: usize,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    time_slice: Duration,
    order_by_stream: bool,
}

pub struct BalancedPrioritisedThreadPool {
    shared: Arc<Shared>,
    workers: Vec<CoreWorker>,
    retired: Vec<JoinHandle<()>>,
}

struct CoreWorker {
    retire: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub struct OrderedStreamGroup {
    shared: Arc<Shared>,
    id: usize,
}

#[derive(Clone)]
pub struct Queue {
    group: OrderedStreamGroup,
    id: usize,
}

#[derive(Clone)]
pub struct PrioritisedTask {
    queue: Queue,
    id: u64,
    _unqueued: Option<Arc<UnqueuedTask>>,
}

struct UnqueuedTask {
    shared: std::sync::Weak<Shared>,
    group: usize,
    id: u64,
}

impl Drop for UnqueuedTask {
    fn drop(&mut self) {
        if let Some(shared) = self.shared.upgrade() {
            let task = {
                let mut state = shared.state.lock().unwrap();
                let tasks = &mut state.groups[self.group].tasks;
                if tasks.get(&self.id).is_some_and(|task| !task.queued) {
                    tasks.remove(&self.id)
                } else {
                    None
                }
            };
            drop(task);
        }
    }
}

impl BalancedPrioritisedThreadPool {
    pub fn new(time_slice: Duration, flags: u64) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    groups: Vec::new(),
                    lifecycle: Lifecycle::Running,
                    next_task: 0,
                    sequence: 0,
                    live: 0,
                }),
                changed: Condvar::new(),
                time_slice,
                order_by_stream: flags & FLAG_ORDER_BY_STREAM != 0,
            }),
            workers: Vec::new(),
            retired: Vec::new(),
        }
    }

    pub fn create_group(&self) -> Result<OrderedStreamGroup, PoolClosed> {
        self.create_group_with_sub_order(Arc::new(AtomicI64::new(0)))
    }

    pub fn create_group_with_sub_order(
        &self,
        sub_order: Arc<AtomicI64>,
    ) -> Result<OrderedStreamGroup, PoolClosed> {
        let mut state = self.shared.state.lock().unwrap();
        if state.lifecycle != Lifecycle::Running {
            return Err(PoolClosed);
        }
        let id = state.groups.len();
        let last_retrieved = state.sequence;
        state.sequence = state.sequence.wrapping_add(1);
        state.groups.push(GroupState {
            active_workers: 0,
            last_retrieved,
            sub_order,
            queues: Vec::new(),
            attached: BTreeSet::new(),
            tasks: BTreeMap::new(),
        });
        Ok(OrderedStreamGroup {
            shared: self.shared.clone(),
            id,
        })
    }

    pub fn adjust_thread_count(&mut self, count: usize) -> io::Result<()> {
        let mut state = self.shared.state.lock().unwrap();
        if state.lifecycle != Lifecycle::Running || self.workers.len() == count {
            return Ok(());
        }
        while self.workers.len() > count {
            let worker = self.workers.pop().unwrap();
            worker.retire.store(true, Relaxed);
            self.retired.extend(worker.handle);
        }
        self.shared.changed.notify_all();
        while self.workers.len() < count {
            let retire = Arc::new(AtomicBool::new(false));
            let worker_retire = retire.clone();
            let shared = self.shared.clone();
            let handle = thread::Builder::new()
                .name(format!("priority-worker-{}", self.workers.len()))
                .spawn(move || worker(&shared, &worker_retire))?;
            state.live += 1;
            self.workers.push(CoreWorker {
                retire,
                handle: Some(handle),
            });
        }
        self.retired.retain(|thread| !thread.is_finished());
        Ok(())
    }

    pub fn core_thread_count(&self) -> usize {
        self.workers.len()
    }
    pub fn alive_thread_count(&self) -> usize {
        self.shared.state.lock().unwrap().live
    }

    pub fn shutdown(&mut self, wait: bool) {
        self.close(Lifecycle::Draining, true);
        if wait {
            let _ = self.join(None);
        }
    }

    pub fn halt(&self, shutdown_queues: bool) {
        self.close(Lifecycle::Halted, shutdown_queues);
    }

    fn close(&self, lifecycle: Lifecycle, shutdown_queues: bool) {
        let mut state = self.shared.state.lock().unwrap();
        if state.lifecycle != Lifecycle::Halted {
            state.lifecycle = lifecycle;
        }
        if shutdown_queues {
            for group in &mut state.groups {
                for &id in &group.attached {
                    group.queues[id].shutdown = true;
                }
            }
        }
        self.shared.changed.notify_all();
    }

    /// Returns false on timeout. A zero duration waits indefinitely, as does
    /// an absent timeout. Joining a running pool is an error.
    pub fn join(&mut self, timeout: Option<Duration>) -> Result<bool, PoolClosed> {
        let state = self.shared.state.lock().unwrap();
        if state.lifecycle == Lifecycle::Running {
            return Err(PoolClosed);
        }
        let state = if let Some(timeout) = timeout.filter(|timeout| !timeout.is_zero()) {
            self.shared
                .changed
                .wait_timeout_while(state, timeout, |state| state.live != 0)
                .unwrap()
                .0
        } else {
            self.shared
                .changed
                .wait_while(state, |state| state.live != 0)
                .unwrap()
        };
        if state.live != 0 {
            return Ok(false);
        }
        drop(state);
        for handle in self.retired.drain(..).chain(
            self.workers
                .iter_mut()
                .filter_map(|worker| worker.handle.take()),
        ) {
            let _ = handle.join();
        }
        Ok(true)
    }
}

impl Drop for BalancedPrioritisedThreadPool {
    fn drop(&mut self) {
        self.halt(true);
        let tasks: Vec<_> = {
            let mut state = self.shared.state.lock().unwrap();
            state
                .groups
                .iter_mut()
                .map(|group| {
                    for queue in &mut group.queues {
                        queue.executed += queue.ready.len() as u64;
                        queue.ready.clear();
                    }
                    std::mem::take(&mut group.tasks)
                })
                .collect()
        };
        drop(tasks);
    }
}

impl GroupState {
    fn has_any_tasks(&self) -> bool {
        self.attached
            .iter()
            .any(|&id| !self.queues[id].ready.is_empty())
    }

    fn best(&mut self) -> Option<u64> {
        // Each queue puts priority first. Across queues, the optional stream
        // precedes priority, with equal heads resolved in executor order.
        let rank = |(priority, stream, sub_order, _): QueueKey| (stream, priority, sub_order);
        let mut best = None;
        self.attached.retain(|&id| {
            let queue = &self.queues[id];
            if let Some(&head) = queue.ready.first() {
                if best.is_none_or(|current: QueueKey| rank(head) < rank(current)) {
                    best = Some(head);
                }
                true
            } else {
                !queue.shutdown || queue.scheduled != queue.executed
            }
        });
        best.map(|key| key.3)
    }

    fn remove(&mut self, id: u64, stream: bool) -> Option<Entry> {
        let task = self.tasks.remove(&id)?;
        if task.queued {
            self.queues[task.queue]
                .ready
                .remove(&queue_key(task.order, stream, id));
        }
        Some(task)
    }

    fn claim(&mut self, id: u64, stream: bool) -> Option<Entry> {
        let task = self.remove(id, stream)?;
        self.queues[task.queue].running += 1;
        Some(task)
    }
}

impl OrderedStreamGroup {
    pub fn has_any_tasks(&self) -> bool {
        self.shared.state.lock().unwrap().groups[self.id].has_any_tasks()
    }

    pub fn create_executor(&self) -> Result<Queue, PoolClosed> {
        let mut state = self.shared.state.lock().unwrap();
        if state.lifecycle != Lifecycle::Running {
            return Err(PoolClosed);
        }
        let group = &mut state.groups[self.id];
        let id = group.queues.len();
        group.queues.push(QueueState::default());
        group.attached.insert(id);
        Ok(Queue {
            group: self.clone(),
            id,
        })
    }

    pub fn peek_task(&self) -> Option<PrioritisedTask> {
        let mut state = self.shared.state.lock().unwrap();
        let id = state.groups[self.id].best()?;
        let queue = state.groups[self.id].tasks[&id].queue;
        Some(PrioritisedTask {
            queue: Queue {
                group: self.clone(),
                id: queue,
            },
            id,
            _unqueued: None,
        })
    }

    pub fn execute_task(&self) -> bool {
        let task = {
            let mut state = self.shared.state.lock().unwrap();
            let group = &mut state.groups[self.id];
            group
                .best()
                .and_then(|id| group.claim(id, self.shared.order_by_stream))
        };
        execute_claim(&self.shared, self.id, task)
    }
}

impl Queue {
    pub fn next_sub_order(&self) -> i64 {
        self.group.shared.state.lock().unwrap().groups[self.group.id]
            .sub_order
            .fetch_add(1, Relaxed)
    }

    pub fn create_task(
        &self,
        order: PriorityState,
        job: impl FnOnce() + Send + 'static,
    ) -> PrioritisedTask {
        let mut state = self.group.shared.state.lock().unwrap();
        let id = state.next_task;
        state.next_task = state.next_task.wrapping_add(1);
        state.groups[self.group.id].tasks.insert(
            id,
            Entry {
                queue: self.id,
                order,
                queued: false,
                job: Box::new(job),
            },
        );
        PrioritisedTask {
            queue: self.clone(),
            id,
            _unqueued: Some(Arc::new(UnqueuedTask {
                shared: Arc::downgrade(&self.group.shared),
                group: self.group.id,
                id,
            })),
        }
    }

    pub fn queue_task(
        &self,
        priority: Priority,
        job: impl FnOnce() + Send + 'static,
    ) -> Result<PrioritisedTask, PoolClosed> {
        let task = self.create_task(
            PriorityState {
                priority,
                sub_order: self.next_sub_order(),
                stream: 0,
            },
            job,
        );
        if let Err(error) = task.queue() {
            task.cancel();
            return Err(error);
        }
        Ok(task)
    }

    pub fn shutdown(&self) -> bool {
        !std::mem::replace(
            &mut self.group.shared.state.lock().unwrap().groups[self.group.id].queues[self.id]
                .shutdown,
            true,
        )
    }

    pub fn halt(&self) {
        let mut state = self.group.shared.state.lock().unwrap();
        let group = &mut state.groups[self.group.id];
        group.queues[self.id].halted = true;
        group.attached.remove(&self.id);
    }

    pub fn is_active(&self) -> bool {
        let state = self.group.shared.state.lock().unwrap();
        let queue = &state.groups[self.group.id].queues[self.id];
        if queue.halted {
            queue.running != 0
        } else {
            !queue.shutdown || queue.scheduled != queue.executed
        }
    }

    pub fn is_shutdown(&self) -> bool {
        self.group.shared.state.lock().unwrap().groups[self.group.id].queues[self.id].shutdown
    }

    pub fn task_counts(&self) -> (u64, u64) {
        let state = self.group.shared.state.lock().unwrap();
        let queue = &state.groups[self.group.id].queues[self.id];
        (queue.scheduled, queue.executed)
    }

    pub fn execute_task(&self) -> bool {
        let shared = &self.group.shared;
        let task = {
            let mut state = shared.state.lock().unwrap();
            let group = &mut state.groups[self.group.id];
            group.queues[self.id]
                .ready
                .first()
                .copied()
                .and_then(|key| group.claim(key.3, shared.order_by_stream))
        };
        execute_claim(shared, self.group.id, task)
    }
}

impl PrioritisedTask {
    pub fn queue(&self) -> Result<bool, PoolClosed> {
        let shared = &self.queue.group.shared;
        let mut state = shared.state.lock().unwrap();
        let group = &mut state.groups[self.queue.group.id];
        let Some(task) = group.tasks.get_mut(&self.id) else {
            return Ok(false);
        };
        if task.queued {
            return Ok(false);
        }
        let queue = &mut group.queues[task.queue];
        if queue.shutdown {
            return Err(PoolClosed);
        }
        task.queued = true;
        queue
            .ready
            .insert(queue_key(task.order, shared.order_by_stream, self.id));
        queue.scheduled += 1;
        shared.changed.notify_one();
        Ok(true)
    }

    pub fn is_queued(&self) -> bool {
        self.queue.group.shared.state.lock().unwrap().groups[self.queue.group.id]
            .tasks
            .get(&self.id)
            .is_some_and(|entry| entry.queued)
    }

    pub fn priority_state(&self) -> Option<PriorityState> {
        self.queue.group.shared.state.lock().unwrap().groups[self.queue.group.id]
            .tasks
            .get(&self.id)
            .map(|entry| entry.order)
    }

    fn update_order(&self, update: impl FnOnce(&mut PriorityState)) -> bool {
        let shared = &self.queue.group.shared;
        let mut state = shared.state.lock().unwrap();
        let group = &mut state.groups[self.queue.group.id];
        let Some(entry) = group.tasks.get_mut(&self.id) else {
            return false;
        };
        let previous = entry.order;
        update(&mut entry.order);
        if previous == entry.order {
            return false;
        }
        if entry.queued {
            let ready = &mut group.queues[entry.queue].ready;
            ready.remove(&queue_key(previous, shared.order_by_stream, self.id));
            ready.insert(queue_key(entry.order, shared.order_by_stream, self.id));
        }
        true
    }

    pub fn set_priority_state(&self, order: PriorityState) -> bool {
        self.update_order(|state| *state = order)
    }

    pub fn set_priority(&self, priority: Priority) -> bool {
        self.update_order(|order| order.priority = priority)
    }

    pub fn raise_priority(&self, priority: Priority) -> bool {
        self.update_order(|order| order.priority = order.priority.min(priority))
    }

    pub fn lower_priority(&self, priority: Priority) -> bool {
        self.update_order(|order| order.priority = order.priority.max(priority))
    }

    pub fn set_sub_order(&self, sub_order: i64) -> bool {
        self.update_order(|order| order.sub_order = sub_order)
    }

    pub fn raise_sub_order(&self, sub_order: i64) -> bool {
        self.update_order(|order| order.sub_order = order.sub_order.max(sub_order))
    }

    pub fn lower_sub_order(&self, sub_order: i64) -> bool {
        self.update_order(|order| order.sub_order = order.sub_order.min(sub_order))
    }

    pub fn set_stream(&self, stream: i64) -> bool {
        self.update_order(|order| order.stream = stream)
    }

    pub fn cancel(&self) -> bool {
        let entry = {
            let mut state = self.queue.group.shared.state.lock().unwrap();
            let group = &mut state.groups[self.queue.group.id];
            let entry = group.remove(self.id, self.queue.group.shared.order_by_stream);
            if entry.as_ref().is_some_and(|task| task.queued) {
                group.queues[self.queue.id].executed += 1;
            }
            entry
        };
        entry.is_some()
    }

    pub fn execute(&self) -> bool {
        let shared = &self.queue.group.shared;
        let group = self.queue.group.id;
        let task =
            shared.state.lock().unwrap().groups[group].claim(self.id, shared.order_by_stream);
        execute_claim(shared, group, task)
    }
}

fn execute_claim(shared: &Shared, group: usize, task: Option<Entry>) -> bool {
    let Some(task) = task else { return false };
    if let Err(payload) = execute(shared, group, task) {
        std::panic::resume_unwind(payload);
    }
    true
}

fn execute(shared: &Shared, group: usize, task: Entry) -> thread::Result<()> {
    let result = catch_unwind(AssertUnwindSafe(task.job));
    let mut state = shared.state.lock().unwrap();
    let queue = &mut state.groups[group].queues[task.queue];
    queue.running -= 1;
    if task.queued {
        queue.executed += 1;
    }
    result
}

fn worker(shared: &Shared, retire: &AtomicBool) {
    let mut state = shared.state.lock().unwrap();
    loop {
        if retire.load(Relaxed) || state.lifecycle == Lifecycle::Halted {
            break;
        }
        let group = state
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| group.has_any_tasks())
            .min_by(|(_, left), (_, right)| {
                left.active_workers
                    .cmp(&right.active_workers)
                    .then_with(|| {
                        left.last_retrieved
                            .wrapping_sub(right.last_retrieved)
                            .cmp(&0)
                    })
            })
            .map(|(id, _)| id);
        let Some(group) = group else {
            if state.lifecycle == Lifecycle::Draining {
                break;
            }
            state = shared.changed.wait(state).unwrap();
            continue;
        };
        state.groups[group].last_retrieved = state.sequence;
        state.sequence = state.sequence.wrapping_add(1);
        state.groups[group].active_workers += 1;
        let started = Instant::now();
        loop {
            if retire.load(Relaxed) || state.lifecycle == Lifecycle::Halted {
                break;
            }
            let available = &mut state.groups[group];
            let Some(id) = available.best() else {
                break;
            };
            let task = available.claim(id, shared.order_by_stream).unwrap();
            drop(state);
            let _ = execute(shared, group, task);
            state = shared.state.lock().unwrap();
            if shared.time_slice.is_zero() || started.elapsed() > shared.time_slice {
                break;
            }
        }
        state.groups[group].active_workers -= 1;
    }
    state.live -= 1;
    shared.changed.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn ticks_use_wrapping_deadlines_and_stable_ids() {
        struct Counter(u64);
        impl TickTask<u32> for Counter {
            fn run_tick(tick: &mut SchedulableTick<u32, Self>) -> bool {
                tick.scheduled_start = tick.scheduled_start.wrapping_add(50);
                true
            }
            fn has_tasks(&self) -> bool {
                self.0 > 0
            }
            fn run_tasks(&mut self, can_continue: &mut dyn FnMut() -> bool) -> bool {
                while self.0 > 0 && can_continue() {
                    self.0 -= 1;
                }
                true
            }
        }
        let mut a = SchedulableTick::new(Counter(1));
        let mut b = SchedulableTick::new(Counter(0));
        a.scheduled_start = i64::MAX - 2;
        b.scheduled_start = i64::MIN + 2;
        assert_eq!(a.compare_start(&b), Ordering::Less);
        assert_eq!(a.compare_insertion(&b), Ordering::Less);
        assert!(a.set_state(1));
        assert!(!a.set_state(2));
        assert!(a.has_tasks());
        assert!(a.run_tasks(|| true));
        assert!(!a.has_tasks());
        assert!(a.run_tick());
        assert_eq!(a.compare_start(&b), Ordering::Greater);
    }

    #[test]
    fn workers_balance_live_groups_and_reindex_mutations() {
        let mut pool = BalancedPrioritisedThreadPool::new(DEFAULT_GROUP_TIME_SLICE, 0);
        let a = pool.create_group().unwrap();
        let qa = a.create_executor().unwrap();
        let qb = pool.create_group().unwrap().create_executor().unwrap();
        let (started, ready) = std::sync::mpsc::channel();
        let (release_a, wait_a) = std::sync::mpsc::channel();
        let first_started = started.clone();
        qa.queue_task(Priority::Highest, move || {
            first_started.send("a").unwrap();
            wait_a.recv_timeout(Duration::from_secs(5)).unwrap();
        })
        .unwrap();
        let later_started = started.clone();
        let later = qa
            .queue_task(Priority::Idle, move || {
                later_started.send("later").unwrap();
            })
            .unwrap();
        assert!(later.raise_priority(Priority::High));
        assert!(!later.raise_priority(Priority::Normal));
        assert!(later.raise_sub_order(2));
        assert!(later.lower_sub_order(-1));
        assert!(!later.set_stream(0));
        qb.queue_task(Priority::Idle, move || started.send("b").unwrap())
            .unwrap();
        pool.adjust_thread_count(1).unwrap();
        assert_eq!(ready.recv_timeout(Duration::from_secs(5)).unwrap(), "a");
        assert_eq!(qa.task_counts(), (2, 0));
        pool.adjust_thread_count(2).unwrap();
        assert_eq!(ready.recv_timeout(Duration::from_secs(5)).unwrap(), "b");
        release_a.send(()).unwrap();
        assert_eq!(ready.recv_timeout(Duration::from_secs(5)).unwrap(), "later");
        pool.shutdown(true);
        assert_eq!(qa.task_counts(), (2, 2));
    }

    #[test]
    fn groups_rotate_and_stream_orders_inside_priority() {
        let mut pool = BalancedPrioritisedThreadPool::new(Duration::ZERO, FLAG_ORDER_BY_STREAM);
        let a = pool.create_group().unwrap();
        let qa = a.create_executor().unwrap();
        let qa2 = a.create_executor().unwrap();
        let qb = pool.create_group().unwrap().create_executor().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        for (queue, priority, stream, label) in [
            (&qa, Priority::High, 9, "later-stream"),
            (&qa2, Priority::Normal, 0, "normal"),
            (&qa2, Priority::High, 2, "first-stream"),
            (&qb, Priority::Idle, 0, "other-group"),
        ] {
            let tx = tx.clone();
            queue
                .create_task(
                    PriorityState {
                        priority,
                        stream,
                        sub_order: queue.next_sub_order(),
                    },
                    move || tx.send(label).unwrap(),
                )
                .queue()
                .unwrap();
        }
        let cancelled = qa
            .queue_task(Priority::Highest, || panic!("cancelled"))
            .unwrap();
        assert!(cancelled.cancel());
        assert!(!cancelled.execute());
        pool.adjust_thread_count(1).unwrap();
        pool.shutdown(true);
        drop(tx);
        assert_eq!(
            rx.iter().collect::<Vec<_>>(),
            ["first-stream", "other-group", "normal", "later-stream"]
        );
        assert_eq!(qa.task_counts(), (2, 2));
        assert!(!qa.is_active());
        assert!(pool.create_group().is_err());
    }

    #[test]
    fn tick_callbacks_preserve_state_and_control_rescheduling() {
        struct Tick {
            remaining: u8,
        }
        impl TickTask<&'static str> for Tick {
            fn run_tick(tick: &mut SchedulableTick<&'static str, Self>) -> bool {
                assert_eq!(tick.state(), Some(&"scheduled"));
                tick.set_scheduled_start(tick.scheduled_start().wrapping_add(2));
                false
            }

            fn has_tasks(&self) -> bool {
                self.remaining != 0
            }

            fn run_tasks(&mut self, can_continue: &mut dyn FnMut() -> bool) -> bool {
                while self.has_tasks() && can_continue() {
                    self.remaining -= 1;
                }
                self.has_tasks()
            }
        }

        let mut tick = SchedulableTick::new(Tick { remaining: 2 });
        let mut other = SchedulableTick::<(), _>::new(());
        assert_ne!(tick.id(), other.id());
        assert_eq!(tick.state(), None);
        assert_eq!(tick.scheduled_start(), DEADLINE_NOT_SET);
        assert_eq!(tick.last_queue_insertion, DEADLINE_NOT_SET);
        assert!(tick.set_state("scheduled"));
        assert!(!tick.set_state("replaced"));
        assert!(tick.run_tasks(|| false));
        assert_eq!(tick.task().remaining, 2);
        assert!(!tick.run_tasks(|| true));
        assert!(!tick.has_tasks());
        tick.set_scheduled_start(i64::MAX);
        assert!(!tick.run_tick());
        assert_eq!(tick.scheduled_start(), i64::MIN + 1);

        let mut later = SchedulableTick::new(Tick { remaining: 0 });
        later.set_scheduled_start(i64::MAX);
        assert_eq!(tick.compare_start(&later), Ordering::Greater);
        tick.last_queue_insertion = i64::MIN + 1;
        later.last_queue_insertion = i64::MAX;
        assert_eq!(tick.compare_insertion(&later), Ordering::Less);
        later.set_scheduled_start(tick.scheduled_start());
        later.last_queue_insertion = tick.last_queue_insertion;
        assert_eq!(tick.compare_start(&later), Ordering::Less);
        assert_eq!(tick.compare_insertion(&later), Ordering::Less);
        assert!(other.set_state(()));
    }

    #[test]
    fn tick_ids_are_unique_across_threads() {
        let ids = thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        (0..256)
                            .map(|_| SchedulableTick::<(), _>::new(()).id())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap())
                .collect::<BTreeSet<_>>()
        });
        assert_eq!(ids.len(), 1024);
    }

    #[test]
    fn halt_keeps_detached_queues_available_for_manual_execution() {
        let mut pool = BalancedPrioritisedThreadPool::new(DEFAULT_GROUP_TIME_SLICE, 0);
        let group = pool.create_group().unwrap();
        let attached = group.create_executor().unwrap();
        let detached = group.create_executor().unwrap();
        let (started, ready) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        attached
            .queue_task(Priority::Normal, move || {
                started.send(()).unwrap();
                wait.recv_timeout(WAIT).unwrap();
            })
            .unwrap();
        pool.adjust_thread_count(1).unwrap();
        ready.recv_timeout(WAIT).unwrap();
        let pending = attached.queue_task(Priority::Normal, || {}).unwrap();
        detached.halt();
        let detached_task = detached.queue_task(Priority::Blocking, || {}).unwrap();
        assert!(group.has_any_tasks());
        assert!(!detached.is_active());
        assert_eq!(pool.join(None), Err(PoolClosed));
        pool.halt(false);
        assert!(!attached.is_shutdown());
        assert!(group.create_executor().is_err());
        assert_eq!(pool.join(Some(Duration::from_millis(1))), Ok(false));
        release.send(()).unwrap();
        assert_eq!(pool.join(Some(Duration::ZERO)), Ok(true));
        assert_eq!(pool.core_thread_count(), 1);
        assert_eq!(pool.alive_thread_count(), 0);
        assert!(pending.is_queued());
        pool.shutdown(true);
        assert!(attached.is_shutdown());
        assert!(!detached.is_shutdown());
        assert!(group.execute_task());
        assert!(!group.has_any_tasks());
        assert!(!group.execute_task());
        assert!(detached_task.is_queued());
        assert!(detached.execute_task());
        assert_eq!(attached.task_counts(), (2, 2));
        assert_eq!(detached.task_counts(), (1, 1));
    }

    #[test]
    fn retired_worker_finishes_its_claim_before_replacement_drains_queue() {
        let mut pool = BalancedPrioritisedThreadPool::new(DEFAULT_GROUP_TIME_SLICE, 0);
        let queue = pool.create_group().unwrap().create_executor().unwrap();
        let (started, ready) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        pool.adjust_thread_count(1).unwrap();
        queue
            .queue_task(Priority::Normal, move || {
                started.send(()).unwrap();
                wait.recv_timeout(WAIT).unwrap();
            })
            .unwrap();
        ready.recv_timeout(WAIT).unwrap();
        pool.adjust_thread_count(0).unwrap();
        assert_eq!(pool.core_thread_count(), 0);
        assert_eq!(pool.alive_thread_count(), 1);
        let (ran, done) = mpsc::channel();
        let pending = queue
            .queue_task(Priority::Normal, move || ran.send(()).unwrap())
            .unwrap();
        assert!(pending.is_queued());
        pool.adjust_thread_count(1).unwrap();
        done.recv_timeout(WAIT).unwrap();
        assert_eq!(pool.alive_thread_count(), 2);
        release.send(()).unwrap();
        pool.shutdown(true);
        assert_eq!(pool.core_thread_count(), 1);
        assert_eq!(pool.alive_thread_count(), 0);
        assert_eq!(queue.task_counts(), (2, 2));
    }

    #[test]
    fn group_stream_order_compares_only_queue_heads() {
        let pool = BalancedPrioritisedThreadPool::new(Duration::ZERO, FLAG_ORDER_BY_STREAM);
        let group = pool.create_group().unwrap();
        let first = group.create_executor().unwrap();
        let second = group.create_executor().unwrap();
        let (ran, order) = mpsc::channel();
        for (queue, priority, stream, label) in [
            (&first, Priority::Blocking, 9, "blocking"),
            (&first, Priority::High, -1, "hidden"),
            (&second, Priority::Idle, 2, "idle"),
        ] {
            let ran = ran.clone();
            queue
                .create_task(
                    PriorityState {
                        priority,
                        stream,
                        sub_order: 0,
                    },
                    move || ran.send(label).unwrap(),
                )
                .queue()
                .unwrap();
        }
        assert_eq!(
            group
                .peek_task()
                .unwrap()
                .priority_state()
                .unwrap()
                .priority,
            Priority::Idle
        );
        assert!(group.execute_task());
        assert!(group.execute_task());
        assert!(group.execute_task());
        assert!(!group.execute_task());
        assert_eq!(
            order.try_iter().collect::<Vec<_>>(),
            ["idle", "blocking", "hidden"]
        );
    }

    #[test]
    fn group_prunes_drained_shutdown_queues_and_keeps_equal_head_order() {
        let pool = BalancedPrioritisedThreadPool::new(Duration::ZERO, 0);
        let group = pool.create_group().unwrap();
        let first = group.create_executor().unwrap();
        let second = group.create_executor().unwrap();
        let (ran, order) = mpsc::channel();
        for (queue, stream, label) in [(&second, -10, "second"), (&first, 10, "first")] {
            let ran = ran.clone();
            queue
                .create_task(
                    PriorityState {
                        stream,
                        ..PriorityState::default()
                    },
                    move || ran.send(label).unwrap(),
                )
                .queue()
                .unwrap();
            assert!(queue.shutdown());
            assert!(queue.is_active());
        }
        assert!(group.execute_task());
        assert!(!first.is_active());
        assert!(second.is_active());
        assert!(group.execute_task());
        assert!(group.peek_task().is_none());
        assert!(
            group.shared.state.lock().unwrap().groups[group.id]
                .attached
                .is_empty()
        );
        assert_eq!(order.try_iter().collect::<Vec<_>>(), ["first", "second"]);
    }

    #[test]
    fn completed_handles_are_terminal_and_unqueued_execution_is_uncounted() {
        let pool = BalancedPrioritisedThreadPool::new(Duration::ZERO, 0);
        let sequence = Arc::new(AtomicI64::new(i64::MAX));
        let group = pool.create_group_with_sub_order(sequence.clone()).unwrap();
        let first = group.create_executor().unwrap();
        let second = pool
            .create_group_with_sub_order(sequence)
            .unwrap()
            .create_executor()
            .unwrap();
        assert_eq!(first.next_sub_order(), i64::MAX);
        assert_eq!(second.next_sub_order(), i64::MIN);

        let cancelled = first
            .queue_task(Priority::Normal, || panic!("cancelled"))
            .unwrap();
        assert_eq!(cancelled.queue(), Ok(false));
        assert!(cancelled.cancel());
        assert_eq!(cancelled.queue(), Ok(false));
        assert!(!cancelled.cancel());
        assert!(!cancelled.execute());
        assert!(!cancelled.set_priority(Priority::High));
        assert_eq!(cancelled.priority_state(), None);

        let activity = first.clone();
        let direct = first.create_task(PriorityState::default(), move || {
            assert!(!activity.is_active());
            activity.halt();
            assert!(activity.is_active());
        });
        assert!(first.shutdown());
        assert!(!first.shutdown());
        assert_eq!(direct.queue(), Err(PoolClosed));
        assert!(direct.execute());
        assert_eq!(direct.queue(), Ok(false));
        assert!(!first.is_active());
        assert_eq!(first.task_counts(), (1, 1));

        let fresh = second.queue_task(Priority::Normal, || {}).unwrap();
        assert!(fresh.execute());
        assert_eq!(fresh.queue(), Ok(false));
        assert_eq!(second.task_counts(), (1, 1));
    }

    #[test]
    fn workers_survive_task_panics_and_accept_nested_submissions() {
        let mut pool = BalancedPrioritisedThreadPool::new(DEFAULT_GROUP_TIME_SLICE, 0);
        let queue = pool.create_group().unwrap().create_executor().unwrap();
        let nested = queue.clone();
        let (ran, done) = mpsc::channel();
        queue
            .queue_task(Priority::Normal, move || {
                nested
                    .queue_task(Priority::Normal, move || ran.send(()).unwrap())
                    .unwrap();
                panic!("worker must keep draining");
            })
            .unwrap();
        pool.adjust_thread_count(1).unwrap();
        done.recv_timeout(WAIT).unwrap();
        pool.shutdown(true);
        assert_eq!(queue.task_counts(), (2, 2));
    }
}
