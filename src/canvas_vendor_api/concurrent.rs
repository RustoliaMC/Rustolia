//! ConcurrentUtil task groups and scheduled tick state.
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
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
    last_retrieved: u64,
    sub_order: Arc<AtomicI64>,
    queues: Vec<QueueState>,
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
    sequence: u64,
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
    workers: Vec<(Arc<std::sync::atomic::AtomicBool>, JoinHandle<()>)>,
    retired: Vec<JoinHandle<()>>,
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
        state.sequence += 1;
        state.groups.push(GroupState {
            active_workers: 0,
            last_retrieved,
            sub_order,
            queues: Vec::new(),
            tasks: BTreeMap::new(),
        });
        Ok(OrderedStreamGroup {
            shared: self.shared.clone(),
            id,
        })
    }

    pub fn adjust_thread_count(&mut self, count: usize) -> io::Result<()> {
        use std::sync::atomic::AtomicBool;
        let mut state = self.shared.state.lock().unwrap();
        if state.lifecycle != Lifecycle::Running {
            return Ok(());
        }
        while self.workers.len() > count {
            let (retire, handle) = self.workers.pop().unwrap();
            retire.store(true, Relaxed);
            self.retired.push(handle);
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
            self.workers.push((retire, handle));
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
            for queue in state.groups.iter_mut().flat_map(|group| &mut group.queues) {
                queue.shutdown = true;
            }
        }
        self.shared.changed.notify_all();
    }

    /// Returns false on timeout. Joining a running pool is an error.
    pub fn join(&mut self, timeout: Option<Duration>) -> Result<bool, PoolClosed> {
        let state = self.shared.state.lock().unwrap();
        if state.lifecycle == Lifecycle::Running {
            return Err(PoolClosed);
        }
        let state = if let Some(timeout) = timeout {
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
        for handle in self
            .retired
            .drain(..)
            .chain(self.workers.drain(..).map(|(_, handle)| handle))
        {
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
    fn best(&self, stream: bool, queue: Option<usize>) -> Option<u64> {
        if let Some(queue) = queue {
            return self.queues[queue].ready.first().map(|key| key.3);
        }
        self.queues
            .iter()
            .filter(|queue| !queue.halted)
            .filter_map(|queue| queue.ready.first())
            // Queue heads use priority first internally. Between queues the
            // optional stream comparator places the stream before priority.
            .min_by_key(|&&(priority, id_stream, sub_order, _)| {
                (if stream { id_stream } else { 0 }, priority, sub_order)
            })
            .map(|key| key.3)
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
    pub fn create_executor(&self) -> Result<Queue, PoolClosed> {
        let mut state = self.shared.state.lock().unwrap();
        if state.lifecycle != Lifecycle::Running {
            return Err(PoolClosed);
        }
        let queues = &mut state.groups[self.id].queues;
        let id = queues.len();
        queues.push(QueueState::default());
        Ok(Queue {
            group: self.clone(),
            id,
        })
    }

    pub fn peek_task(&self) -> Option<PrioritisedTask> {
        let state = self.shared.state.lock().unwrap();
        let id = state.groups[self.id].best(self.shared.order_by_stream, None)?;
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
                .best(self.shared.order_by_stream, None)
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
        state.next_task += 1;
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
        self.group.shared.state.lock().unwrap().groups[self.group.id].queues[self.id].halted = true;
    }

    pub fn is_active(&self) -> bool {
        let state = self.group.shared.state.lock().unwrap();
        let queue = &state.groups[self.group.id].queues[self.id];
        queue.running > 0
            || (!queue.halted && (!queue.shutdown || queue.scheduled != queue.executed))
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
            group
                .best(shared.order_by_stream, Some(self.id))
                .and_then(|id| group.claim(id, shared.order_by_stream))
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

fn worker(shared: &Shared, retire: &std::sync::atomic::AtomicBool) {
    let mut state = shared.state.lock().unwrap();
    loop {
        if retire.load(Relaxed) || state.lifecycle == Lifecycle::Halted {
            break;
        }
        let group = state
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| group.best(shared.order_by_stream, None).is_some())
            .min_by_key(|(_, group)| (group.active_workers, group.last_retrieved))
            .map(|(id, _)| id);
        let Some(group) = group else {
            if state.lifecycle == Lifecycle::Draining {
                break;
            }
            state = shared.changed.wait(state).unwrap();
            continue;
        };
        state.groups[group].last_retrieved = state.sequence;
        state.sequence += 1;
        state.groups[group].active_workers += 1;
        let started = Instant::now();
        loop {
            if retire.load(Relaxed) || state.lifecycle == Lifecycle::Halted {
                break;
            }
            let available = &mut state.groups[group];
            let Some(id) = available.best(shared.order_by_stream, None) else {
                break;
            };
            let task = available.claim(id, shared.order_by_stream).unwrap();
            drop(state);
            let _ = execute(shared, group, task);
            state = shared.state.lock().unwrap();
            if started.elapsed() >= shared.time_slice {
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
}
