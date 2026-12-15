//! Balanced chunk worker pools and their shared priority streams.

use super::super::lock;
use std::collections::BTreeMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Blocking,
    Highest,
    Higher,
    High,
    Normal,
    Low,
    Lower,
    Lowest,
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriorityState {
    pub priority: Priority,
    pub sub_order: i64,
    pub stream: i64,
}

type Action = Box<dyn FnOnce() + Send + 'static>;
impl PriorityState {
    fn order(self) -> (Priority, i64) {
        (self.priority, self.sub_order)
    }
}

type TaskKey = ((Priority, i64), u64);
type TaskCell = Arc<Mutex<TaskState>>;
type SharedQueue = Arc<Mutex<Queue>>;
type Work = (SharedQueue, Action, bool);

struct TaskState {
    order: PriorityState,
    action: Option<Action>,
    queued: bool,
}

#[derive(Default)]
struct Queue {
    tasks: BTreeMap<TaskKey, TaskCell>,
    halted: bool,
    shutdown: bool,
    scheduled: u64,
    executed: u64,
    running: usize,
    next_task: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Lifecycle {
    #[default]
    Open,
    Drain,
    Halt,
}

#[derive(Default)]
struct PoolState {
    queues: Vec<SharedQueue>,
    core: Vec<(u64, ThreadId)>,
    alive: BTreeMap<u64, ThreadId>,
    next_worker: u64,
    lifecycle: Lifecycle,
}

struct Pool {
    state: Mutex<PoolState>,
    changed: Condvar,
    sub_order: AtomicI64,
    time_slice: Duration,
}

#[derive(Clone)]
pub struct StreamGroup(Arc<Pool>);

impl StreamGroup {
    pub fn create_executor(&self) -> Option<ChunkSystemExecutor> {
        let mut pool = lock(&self.0.state);
        if pool.lifecycle != Lifecycle::Open {
            return None;
        }
        let queue = Arc::new(Mutex::new(Queue::default()));
        pool.queues.push(queue.clone());
        Some(ChunkSystemExecutor {
            pool: self.0.clone(),
            queue,
        })
    }

    pub fn shares_stream_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn has_any_tasks(&self) -> bool {
        lock(&self.0.state)
            .queues
            .iter()
            .any(|queue| !lock(queue).tasks.is_empty())
    }

    pub fn peek_task(&self) -> Option<ChunkTask> {
        let mut pool = lock(&self.0.state);
        prune_drained_queues(&mut pool);
        let queue = next_queue(&pool)?;
        let state = lock(queue);
        let (&(_, id), task) = state.tasks.first_key_value()?;
        Some(ChunkTask {
            executor: ChunkSystemExecutor {
                pool: self.0.clone(),
                queue: queue.clone(),
            },
            id,
            state: task.clone(),
        })
    }

    pub fn execute_task(&self) -> bool {
        let work = take_next(&mut lock(&self.0.state));
        if let Some(work) = work {
            run(work);
            return true;
        }
        false
    }
}

fn take_next(pool: &mut PoolState) -> Option<Work> {
    prune_drained_queues(pool);
    let selected = next_queue(pool)?;
    let (action, queued) = take_first(&mut lock(selected))?;
    Some((selected.clone(), action, queued))
}

fn prune_drained_queues(pool: &mut PoolState) {
    pool.queues.retain(|queue| {
        let queue = lock(queue);
        !(queue.shutdown && queue.scheduled == queue.executed)
    });
}

fn next_queue(pool: &PoolState) -> Option<&SharedQueue> {
    pool.queues
        .iter()
        .filter_map(|queue| {
            let state = lock(queue);
            state
                .tasks
                .first_key_value()
                .map(|(&(key, _), _)| (key, queue))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, queue)| queue)
}

fn take_first(queue: &mut Queue) -> Option<(Action, bool)> {
    let (_, task) = queue.tasks.pop_first()?;
    claim(queue, &mut lock(&task))
}

fn claim(queue: &mut Queue, task: &mut TaskState) -> Option<(Action, bool)> {
    let action = task.action.take()?;
    let queued = std::mem::take(&mut task.queued);
    queue.running += 1;
    Some((action, queued))
}

struct Running(SharedQueue, bool);

impl Drop for Running {
    fn drop(&mut self) {
        let mut queue = lock(&self.0);
        queue.running -= 1;
        if self.1 {
            queue.executed = queue.executed.wrapping_add(1);
        }
    }
}

fn run((queue, action, queued): Work) {
    let _running = Running(queue, queued);
    action();
}

#[derive(Clone)]
pub struct ChunkSystemExecutor {
    pool: Arc<Pool>,
    queue: SharedQueue,
}

impl ChunkSystemExecutor {
    /// Detaches the queue. Its retained task handles and direct execution remain usable.
    pub fn halt(&self) {
        let mut state = lock(&self.pool.state);
        lock(&self.queue).halted = true;
        state
            .queues
            .retain(|queue| !Arc::ptr_eq(queue, &self.queue));
    }

    pub fn is_active(&self) -> bool {
        let queue = lock(&self.queue);
        if queue.halted {
            queue.running != 0
        } else {
            !queue.shutdown || queue.scheduled != queue.executed
        }
    }

    pub fn shutdown(&self) -> bool {
        !std::mem::replace(&mut lock(&self.queue).shutdown, true)
    }

    pub fn is_shutdown(&self) -> bool {
        lock(&self.queue).shutdown
    }

    pub fn task_counts(&self) -> (u64, u64) {
        let queue = lock(&self.queue);
        (queue.scheduled, queue.executed)
    }

    pub fn generate_next_sub_order(&self) -> i64 {
        self.pool.sub_order.fetch_add(1, Relaxed)
    }

    pub fn create_task(
        &self,
        priority: Priority,
        action: impl FnOnce() + Send + 'static,
    ) -> ChunkTask {
        self.create_ordered_task(
            PriorityState {
                priority,
                sub_order: self.generate_next_sub_order(),
                stream: 0,
            },
            action,
        )
    }

    pub fn create_ordered_task(
        &self,
        order: PriorityState,
        action: impl FnOnce() + Send + 'static,
    ) -> ChunkTask {
        let id = {
            let mut queue = lock(&self.queue);
            let id = queue.next_task;
            queue.next_task = id.wrapping_add(1);
            id
        };
        ChunkTask {
            executor: self.clone(),
            id,
            state: Arc::new(Mutex::new(TaskState {
                order,
                action: Some(Box::new(action)),
                queued: false,
            })),
        }
    }

    pub fn queue_task(
        &self,
        priority: Priority,
        action: impl FnOnce() + Send + 'static,
    ) -> Option<ChunkTask> {
        let task = self.create_task(priority, action);
        task.queue().then_some(task)
    }

    pub fn execute_task(&self) -> bool {
        let action = {
            let _pool = lock(&self.pool.state);
            take_first(&mut lock(&self.queue))
        };
        if let Some((action, queued)) = action {
            run((self.queue.clone(), action, queued));
            return true;
        }
        false
    }
}

#[derive(Clone)]
pub struct ChunkTask {
    executor: ChunkSystemExecutor,
    id: u64,
    state: TaskCell,
}

impl ChunkTask {
    pub fn executor(&self) -> &ChunkSystemExecutor {
        &self.executor
    }

    pub fn queue(&self) -> bool {
        {
            let _pool = lock(&self.executor.pool.state);
            let mut queue = lock(&self.executor.queue);
            let mut task = lock(&self.state);
            if queue.shutdown || task.queued || task.action.is_none() {
                return false;
            }
            queue
                .tasks
                .insert((task.order.order(), self.id), self.state.clone());
            task.queued = true;
            queue.scheduled = queue.scheduled.wrapping_add(1);
        }
        self.executor.pool.changed.notify_one();
        true
    }

    pub fn is_queued(&self) -> bool {
        lock(&self.state).queued
    }

    pub fn priority_state(&self) -> Option<PriorityState> {
        let task = lock(&self.state);
        task.action.as_ref().map(|_| task.order)
    }

    pub fn cancel(&self) -> bool {
        let action = {
            let _pool = lock(&self.executor.pool.state);
            let mut queue = lock(&self.executor.queue);
            let mut task = lock(&self.state);
            if task.queued {
                queue.tasks.remove(&(task.order.order(), self.id));
                task.queued = false;
                queue.executed = queue.executed.wrapping_add(1);
            }
            task.action.take()
        };
        action.is_some()
    }

    pub fn execute(&self) -> bool {
        let action = {
            let _pool = lock(&self.executor.pool.state);
            let mut queue = lock(&self.executor.queue);
            let mut task = lock(&self.state);
            if task.queued {
                queue.tasks.remove(&(task.order.order(), self.id));
            }
            claim(&mut queue, &mut task)
        };
        if let Some((action, queued)) = action {
            run((self.executor.queue.clone(), action, queued));
            return true;
        }
        false
    }

    fn update(&self, update: impl FnOnce(PriorityState) -> PriorityState) -> bool {
        let _pool = lock(&self.executor.pool.state);
        let mut queue = lock(&self.executor.queue);
        let mut task = lock(&self.state);
        if task.action.is_none() {
            return false;
        }
        let new = update(task.order);
        if new == task.order {
            return false;
        }
        if task.queued && new.order() != task.order.order() {
            queue.tasks.remove(&(task.order.order(), self.id));
            queue
                .tasks
                .insert((new.order(), self.id), self.state.clone());
        }
        task.order = new;
        true
    }

    pub fn set_priority_state(&self, order: PriorityState) -> bool {
        self.update(|_| order)
    }

    pub fn set_priority(&self, priority: Priority) -> bool {
        self.update(|order| PriorityState { priority, ..order })
    }

    pub fn raise_priority(&self, priority: Priority) -> bool {
        self.update(|order| PriorityState {
            priority: order.priority.min(priority),
            ..order
        })
    }

    pub fn lower_priority(&self, priority: Priority) -> bool {
        self.update(|order| PriorityState {
            priority: order.priority.max(priority),
            ..order
        })
    }

    pub fn set_sub_order(&self, sub_order: i64) -> bool {
        self.update(|order| PriorityState { sub_order, ..order })
    }

    pub fn raise_sub_order(&self, sub_order: i64) -> bool {
        self.update(|order| PriorityState {
            sub_order: order.sub_order.max(sub_order),
            ..order
        })
    }

    pub fn lower_sub_order(&self, sub_order: i64) -> bool {
        self.update(|order| PriorityState {
            sub_order: order.sub_order.min(sub_order),
            ..order
        })
    }

    pub fn set_stream(&self, stream: i64) -> bool {
        self.update(|order| PriorityState { stream, ..order })
    }
}

pub type ChunkWorker = Box<dyn FnOnce() + Send + 'static>;
type ThreadFactory =
    dyn Fn(String, ChunkWorker) -> io::Result<thread::JoinHandle<()>> + Send + Sync;

pub struct BalancedChunkSystem {
    stream: StreamGroup,
    name: String,
    thread_factory: Box<ThreadFactory>,
}

impl BalancedChunkSystem {
    pub fn new(time_slice: Duration, workers: usize, name: impl Into<String>) -> io::Result<Self> {
        Self::with_thread_factory(time_slice, workers, name, |name, run| {
            thread::Builder::new().name(name).spawn(run)
        })
    }

    /// The factory starts the supplied worker on a new thread and returns its handle.
    pub fn with_thread_factory(
        time_slice: Duration,
        workers: usize,
        name: impl Into<String>,
        factory: impl Fn(String, ChunkWorker) -> io::Result<thread::JoinHandle<()>>
        + Send
        + Sync
        + 'static,
    ) -> io::Result<Self> {
        let system = Self {
            stream: StreamGroup(Arc::new(Pool {
                state: Mutex::default(),
                changed: Condvar::new(),
                sub_order: AtomicI64::new(0),
                time_slice,
            })),
            name: name.into(),
            thread_factory: Box::new(factory),
        };
        system.adjust_thread_count(workers)?;
        Ok(system)
    }

    pub fn create_chunk_ordered_stream_group(&self) -> Option<StreamGroup> {
        (lock(&self.stream.0.state).lifecycle == Lifecycle::Open).then(|| self.stream.clone())
    }

    pub fn adjust_thread_count(&self, workers: usize) -> io::Result<()> {
        let pool = &self.stream.0;
        let mut state = lock(&pool.state);
        if state.lifecycle != Lifecycle::Open {
            return Ok(());
        }
        state.core.truncate(workers);
        while state.core.len() < workers {
            let id = state.next_worker;
            let worker_pool = pool.clone();
            let worker = (self.thread_factory)(
                format!("{} #{id}", self.name),
                Box::new(move || worker_loop(worker_pool, id)),
            )?;
            let thread = worker.thread().id();
            state.next_worker = id.wrapping_add(1);
            state.core.push((id, thread));
            state.alive.insert(id, thread);
        }
        pool.changed.notify_all();
        Ok(())
    }

    pub fn core_threads(&self) -> Vec<ThreadId> {
        lock(&self.stream.0.state)
            .core
            .iter()
            .map(|&(_, thread)| thread)
            .collect()
    }

    pub fn alive_threads(&self) -> Vec<ThreadId> {
        lock(&self.stream.0.state).alive.values().copied().collect()
    }

    fn stop(&self, mode: Lifecycle, shutdown_queues: bool) {
        let pool = &self.stream.0;
        let mut state = lock(&pool.state);
        if state.lifecycle != Lifecycle::Halt {
            state.lifecycle = mode;
        }
        if shutdown_queues {
            for queue in &state.queues {
                lock(queue).shutdown = true;
            }
        }
        pool.changed.notify_all();
    }

    pub fn halt(&self, shutdown_queues: bool) {
        self.stop(Lifecycle::Halt, shutdown_queues);
    }

    pub fn shutdown(&self, wait: bool) {
        self.stop(Lifecycle::Drain, true);
        if wait {
            self.join(None);
        }
    }

    /// Returns false if the deadline expires, the pool is open, or the caller is a pool worker.
    pub fn join(&self, timeout: Option<Duration>) -> bool {
        let pool = &self.stream.0;
        let state = lock(&pool.state);
        if state.lifecycle == Lifecycle::Open
            || state.alive.values().any(|id| *id == thread::current().id())
        {
            return false;
        }
        let waiting = |state: &mut PoolState| !state.alive.is_empty();
        let state = match timeout {
            Some(duration) => {
                pool.changed
                    .wait_timeout_while(state, duration, waiting)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            None => pool
                .changed
                .wait_while(state, waiting)
                .unwrap_or_else(PoisonError::into_inner),
        };
        state.alive.is_empty()
    }
}

impl Drop for BalancedChunkSystem {
    fn drop(&mut self) {
        self.halt(true);
    }
}

fn worker_loop(pool: Arc<Pool>, id: u64) {
    let mut slice = Instant::now();
    loop {
        let work = {
            let mut state = lock(&pool.state);
            loop {
                let core = state.core.iter().any(|&(worker, _)| worker == id);
                if core && state.lifecycle != Lifecycle::Halt {
                    if let Some(work) = take_next(&mut state) {
                        break work;
                    }
                    if state.lifecycle == Lifecycle::Open {
                        state = pool
                            .changed
                            .wait(state)
                            .unwrap_or_else(PoisonError::into_inner);
                        slice = Instant::now();
                        continue;
                    }
                }
                state.alive.remove(&id);
                pool.changed.notify_all();
                return;
            }
        };
        let _ = catch_unwind(AssertUnwindSafe(|| run(work)));
        if slice.elapsed() >= pool.time_slice {
            thread::yield_now();
            slice = Instant::now();
        }
    }
}

/// Canvas uses independent worker and I/O pools, each with one shared stream.
pub struct ChunkSystemPools {
    pub worker: BalancedChunkSystem,
    pub io: BalancedChunkSystem,
}

impl ChunkSystemPools {
    /// Applies Moonrise's configured CPU and I/O allocation before starting both pools.
    pub fn from_config(
        cores: usize,
        configured_workers: usize,
        default_override: Option<usize>,
        configured_io: usize,
    ) -> io::Result<Self> {
        let half = cores / 2;
        let default = match half {
            0..=3 => 1,
            4 => 2,
            _ => half / 2,
        };
        let workers = if configured_workers == 0 {
            default_override.unwrap_or(default)
        } else {
            configured_workers
        };
        Self::new(workers, configured_io)
    }

    pub fn new(workers: usize, io_threads: usize) -> io::Result<Self> {
        Ok(Self {
            worker: BalancedChunkSystem::new(Duration::from_millis(1), workers, "ls_wg worker")?,
            io: BalancedChunkSystem::new(
                Duration::from_millis(1),
                io_threads.max(1),
                "ls_wg/io worker",
            )?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_workers_and_stream_partition_match_pool_layout() {
        let pools = ChunkSystemPools::new(0, 0).unwrap();
        assert_eq!(pools.worker.core_threads().len(), 0);
        assert_eq!(pools.io.core_threads().len(), 1);
        let a = pools.worker.create_chunk_ordered_stream_group().unwrap();
        let b = pools.worker.create_chunk_ordered_stream_group().unwrap();
        let io = pools.io.create_chunk_ordered_stream_group().unwrap();
        assert!(a.shares_stream_with(&b));
        assert!(!a.shares_stream_with(&io));
        let output = Arc::new(Mutex::new(Vec::new()));
        let qa = a.create_executor().unwrap();
        let qb = b.create_executor().unwrap();
        for (queue, priority, value) in [
            (&qa, Priority::Normal, 1),
            (&qb, Priority::Highest, 2),
            (&qb, Priority::Normal, 3),
        ] {
            let output = output.clone();
            queue
                .queue_task(priority, move || lock(&output).push(value))
                .unwrap();
        }
        while a.execute_task() {}
        assert_eq!(*lock(&output), [2, 1, 3]);
    }

    #[test]
    fn queue_ties_follow_registration_and_ignore_task_stream_metadata() {
        let pool = BalancedChunkSystem::new(Duration::from_millis(1), 0, "priority-test").unwrap();
        let group = pool.create_chunk_ordered_stream_group().unwrap();
        let first = group.create_executor().unwrap();
        let second = group.create_executor().unwrap();
        let values = Arc::new(Mutex::new(Vec::new()));
        let create = |queue: &ChunkSystemExecutor, value, stream| {
            let values = values.clone();
            queue.create_ordered_task(
                PriorityState {
                    priority: Priority::Normal,
                    sub_order: 5,
                    stream,
                },
                move || lock(&values).push(value),
            )
        };
        let latter = create(&second, 2, -99);
        let earlier = create(&first, 1, 99);
        assert!(latter.queue());
        assert!(earlier.queue());
        assert!(!earlier.set_sub_order(5));
        assert!(earlier.raise_sub_order(6));
        assert!(earlier.lower_sub_order(5));
        assert_eq!(
            group.peek_task().unwrap().priority_state().unwrap().stream,
            99
        );
        while group.execute_task() {}
        assert_eq!(*lock(&values), [1, 2]);
    }

    #[test]
    fn resizing_drains_registered_queues_and_leaves_halted_queues_detached() {
        let pool = BalancedChunkSystem::new(Duration::from_millis(1), 0, "chunk-test").unwrap();
        let stream = pool.create_chunk_ordered_stream_group().unwrap();
        let active = stream.create_executor().unwrap();
        let halted = stream.create_executor().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let task = active
            .queue_task(Priority::Low, move || sender.send(1).unwrap())
            .unwrap();
        assert!(task.raise_priority(Priority::Highest));
        let discarded = active
            .queue_task(Priority::High, || panic!("cancelled"))
            .unwrap();
        assert!(discarded.cancel());
        let detached = halted.queue_task(Priority::Highest, || {}).unwrap();
        halted.halt();
        assert!(!halted.is_active());
        pool.adjust_thread_count(2).unwrap();
        assert_eq!(pool.core_threads().len(), 2);
        pool.adjust_thread_count(1).unwrap();
        pool.shutdown(false);
        assert!(pool.join(Some(Duration::from_secs(5))));
        assert_eq!(receiver.try_recv().unwrap(), 1);
        assert!(detached.is_queued());
        assert!(detached.execute());
        assert!(stream.create_executor().is_none());
        assert!(!active.is_active());
        assert_eq!(active.task_counts(), (2, 2));
    }
}
