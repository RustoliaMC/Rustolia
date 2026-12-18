//! Task scheduling and owner-thread event loops.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::{self, Thread};
use std::time::Duration;

pub type Task = Box<dyn FnOnce() + Send + 'static>;
pub type Dispatch = Arc<dyn Fn(Task) -> Result<(), Task> + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScheduleError {
    Closed,
    Rejected,
    InvalidPriority,
}

pub trait TaskScheduler {
    fn name(&self) -> &str;
    fn schedule(&self, task: Task) -> Result<(), ScheduleError>;
    fn close(&self) {}
    fn schedule_with_result<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Result<mpsc::Receiver<thread::Result<T>>, ScheduleError> {
        let (send, receive) = mpsc::channel();
        self.schedule(Box::new(move || {
            let _ = send.send(catch_unwind(AssertUnwindSafe(task)));
        }))?;
        Ok(receive)
    }
}

pub struct ExecutorScheduler {
    name: String,
    dispatch: Dispatch,
}

impl ExecutorScheduler {
    pub fn new(name: impl Into<String>, dispatch: Dispatch) -> Self {
        Self {
            name: name.into(),
            dispatch,
        }
    }
}

impl TaskScheduler for ExecutorScheduler {
    fn name(&self) -> &str {
        &self.name
    }
    fn schedule(&self, task: Task) -> Result<(), ScheduleError> {
        (self.dispatch)(task).map_err(|_| ScheduleError::Rejected)
    }
}

pub trait StrictQueue<T> {
    fn push(&mut self, value: T) -> Result<(), T>;
    fn pop(&mut self) -> Option<T>;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<T> StrictQueue<T> for VecDeque<T> {
    fn push(&mut self, value: T) -> Result<(), T> {
        self.push_back(value);
        Ok(())
    }
    fn pop(&mut self) -> Option<T> {
        self.pop_front()
    }
    fn len(&self) -> usize {
        self.len()
    }
}

pub struct RunnableWithPriority<T> {
    pub priority: usize,
    pub task: T,
}
pub struct FixedPriorityQueue<T> {
    queues: Vec<VecDeque<T>>,
    len: usize,
}

impl<T> FixedPriorityQueue<T> {
    pub fn new(priorities: usize) -> Self {
        Self {
            queues: (0..priorities).map(|_| VecDeque::new()).collect(),
            len: 0,
        }
    }
}

impl<T> StrictQueue<RunnableWithPriority<T>> for FixedPriorityQueue<T> {
    fn push(&mut self, value: RunnableWithPriority<T>) -> Result<(), RunnableWithPriority<T>> {
        let Some(queue) = self.queues.get_mut(value.priority) else {
            return Err(value);
        };
        queue.push_back(value.task);
        self.len += 1;
        Ok(())
    }
    fn pop(&mut self) -> Option<RunnableWithPriority<T>> {
        let (priority, task) = self
            .queues
            .iter_mut()
            .enumerate()
            .find_map(|(priority, queue)| Some((priority, queue.pop_front()?)))?;
        self.len -= 1;
        Some(RunnableWithPriority { priority, task })
    }
    fn len(&self) -> usize {
        self.len
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Sleeping,
    Scheduled,
    Running,
    Closed,
}
struct ExecutorState {
    status: Status,
    queue: FixedPriorityQueue<Task>,
}
struct ExecutorInner {
    name: String,
    dispatch: Dispatch,
    state: Mutex<ExecutorState>,
}

#[derive(Clone)]
pub struct AbstractConsecutiveExecutor {
    inner: Arc<ExecutorInner>,
}

thread_local! {
    static INLINE_DISPATCH: RefCell<Option<VecDeque<Task>>> = const { RefCell::new(None) };
}

/// Avoid recursive dispatch when the backing executor invokes tasks inline.
fn run_dispatch(task: Task) {
    let first = INLINE_DISPATCH.with(|state| {
        let mut state = state.borrow_mut();
        let first = state.is_none();
        state.get_or_insert_with(VecDeque::new).push_back(task);
        first
    });
    if !first {
        return;
    }
    loop {
        let task = INLINE_DISPATCH.with(|state| state.borrow_mut().as_mut()?.pop_front());
        let Some(task) = task else {
            break;
        };
        // A panic in a scheduler or its task must leave the trampoline usable.
        let _ = catch_unwind(AssertUnwindSafe(task));
    }
    INLINE_DISPATCH.with(|state| *state.borrow_mut() = None);
}

impl AbstractConsecutiveExecutor {
    pub fn new(name: impl Into<String>, priorities: usize, dispatch: Dispatch) -> Self {
        Self {
            inner: Arc::new(ExecutorInner {
                name: name.into(),
                dispatch,
                state: Mutex::new(ExecutorState {
                    status: Status::Sleeping,
                    queue: FixedPriorityQueue::new(priorities),
                }),
            }),
        }
    }
    pub fn name(&self) -> &str {
        &self.inner.name
    }
    pub fn size(&self) -> usize {
        lock(&self.inner.state).queue.len()
    }
    pub fn has_work(&self) -> bool {
        let state = lock(&self.inner.state);
        matches!(state.status, Status::Scheduled | Status::Running) && !state.queue.is_empty()
    }
    pub fn close(&self) {
        let mut state = lock(&self.inner.state);
        state.status = Status::Closed;
        // Drop captures after unlocking; their destructors can call the scheduler.
        let pending = std::mem::replace(&mut state.queue, FixedPriorityQueue::new(0));
        drop(state);
        drop(pending);
    }
    pub fn schedule(&self, priority: usize, task: Task) -> Result<(), ScheduleError> {
        {
            let mut state = lock(&self.inner.state);
            if state.status == Status::Closed {
                return Err(ScheduleError::Closed);
            }
            if let Err(unsupported) = state.queue.push(RunnableWithPriority { priority, task }) {
                drop(state);
                drop(unsupported);
                return Err(ScheduleError::InvalidPriority);
            }
        }
        self.register()
    }
    fn register(&self) -> Result<(), ScheduleError> {
        {
            let mut state = lock(&self.inner.state);
            if state.status != Status::Sleeping || state.queue.is_empty() {
                return Ok(());
            }
            state.status = Status::Scheduled;
        }
        let executor = self.clone();
        let work: Task = Box::new(move || {
            run_dispatch(Box::new(move || executor.run(false)));
        });
        let dispatch = &self.inner.dispatch;
        let result = catch_unwind(AssertUnwindSafe(|| {
            dispatch(work).or_else(|work| dispatch(work))
        }));
        if matches!(result, Ok(Ok(()))) {
            return Ok(());
        }
        let mut state = lock(&self.inner.state);
        if state.status == Status::Scheduled {
            state.status = Status::Sleeping;
        }
        Err(ScheduleError::Rejected)
    }
    pub fn run_all(&self) {
        self.run(true);
    }
    fn run(&self, all: bool) {
        {
            let mut state = lock(&self.inner.state);
            if !(state.status == Status::Scheduled || (all && state.status == Status::Sleeping)) {
                return;
            }
            state.status = Status::Running;
        }
        loop {
            let task = {
                let mut state = lock(&self.inner.state);
                if state.status != Status::Running {
                    return;
                }
                state.queue.pop()
            };
            if let Some(task) = task {
                let _ = catch_unwind(AssertUnwindSafe(task.task));
            } else {
                break;
            }
            if !all {
                break;
            }
        }
        {
            let mut state = lock(&self.inner.state);
            if state.status == Status::Running {
                state.status = Status::Sleeping;
            }
        }
        let _ = self.register();
    }
}

#[derive(Clone)]
pub struct ConsecutiveExecutor(AbstractConsecutiveExecutor);
impl ConsecutiveExecutor {
    pub fn new(name: impl Into<String>, dispatch: Dispatch) -> Self {
        Self(AbstractConsecutiveExecutor::new(name, 1, dispatch))
    }
    pub fn run_all(&self) {
        self.0.run_all();
    }
    pub fn size(&self) -> usize {
        self.0.size()
    }
    pub fn has_work(&self) -> bool {
        self.0.has_work()
    }
}
impl TaskScheduler for ConsecutiveExecutor {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn schedule(&self, task: Task) -> Result<(), ScheduleError> {
        self.0.schedule(0, task)
    }
    fn close(&self) {
        self.0.close();
    }
}

#[derive(Clone)]
pub struct PriorityConsecutiveExecutor(AbstractConsecutiveExecutor);
impl PriorityConsecutiveExecutor {
    pub fn new(name: impl Into<String>, priorities: usize, dispatch: Dispatch) -> Self {
        Self(AbstractConsecutiveExecutor::new(name, priorities, dispatch))
    }
    pub fn schedule_with_priority(&self, priority: usize, task: Task) -> Result<(), ScheduleError> {
        self.0.schedule(priority, task)
    }
    pub fn run_all(&self) {
        self.0.run_all();
    }
    pub fn size(&self) -> usize {
        self.0.size()
    }
    pub fn has_work(&self) -> bool {
        self.0.has_work()
    }
}
impl TaskScheduler for PriorityConsecutiveExecutor {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn schedule(&self, task: Task) -> Result<(), ScheduleError> {
        self.0.schedule(0, task)
    }
    fn close(&self) {
        self.0.close();
    }
}

struct CountGuard<'a>(&'a AtomicUsize);
impl<'a> CountGuard<'a> {
    fn enter(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}
impl Drop for CountGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct BlockableEventLoop<T = Task> {
    name: String,
    owner: Thread,
    queue: Mutex<VecDeque<T>>,
    blocking: AtomicUsize,
    running: AtomicUsize,
    reentrant: bool,
    run: fn(T),
    should_run: fn(&T) -> bool,
    propagates_crashes: bool,
}

static DELAYED_CRASHES: Mutex<Vec<String>> = Mutex::new(Vec::new());

impl<T> BlockableEventLoop<T> {
    pub const BLOCK_TIME: Duration = Duration::from_nanos(100_000);
    pub fn new(
        name: impl Into<String>,
        owner: Thread,
        run: fn(T),
        should_run: fn(&T) -> bool,
    ) -> Self {
        Self {
            name: name.into(),
            owner,
            queue: Mutex::new(VecDeque::new()),
            blocking: AtomicUsize::new(0),
            running: AtomicUsize::new(0),
            reentrant: false,
            run,
            should_run,
            propagates_crashes: false,
        }
    }
    pub fn with_crash_propagation(mut self) -> Self {
        self.propagates_crashes = true;
        self
    }
    pub fn delay_crash(message: String) {
        *lock(&DELAYED_CRASHES) = vec![message];
    }
    pub fn relay_delay_crash(message: String) {
        lock(&DELAYED_CRASHES).push(message);
    }
    pub fn is_same_thread(&self) -> bool {
        thread::current().id() == self.owner.id()
    }
    pub fn running_task(&self) -> bool {
        self.running.load(Ordering::Relaxed) != 0
    }
    pub fn pending_tasks_count(&self) -> usize {
        lock(&self.queue).len()
    }
    pub fn enqueue(&self, task: T) {
        lock(&self.queue).push_back(task);
        self.owner.unpark();
    }
    fn run_task(&self, task: T) {
        let _guard = CountGuard::enter(&self.running);
        let _ = catch_unwind(AssertUnwindSafe(|| (self.run)(task)));
    }
    pub fn execute(&self, task: T) {
        if !self.is_same_thread() || (self.reentrant && self.running_task()) {
            self.enqueue(task);
        } else {
            self.run_task(task);
        }
    }
    pub fn drop_all_tasks(&self) {
        let pending = std::mem::take(&mut *lock(&self.queue));
        drop(pending);
    }
    pub fn run_task_if(&self, predicate: impl FnOnce(&T) -> bool) -> bool {
        if !self.is_same_thread() {
            return false;
        }
        // Remove the candidate while checking it so user code runs outside the lock.
        let task = lock(&self.queue).pop_front();
        let Some(task) = task else {
            return false;
        };
        match catch_unwind(AssertUnwindSafe(|| predicate(&task))) {
            Ok(true) => {
                self.run_task(task);
                true
            }
            Ok(false) => {
                lock(&self.queue).push_front(task);
                false
            }
            Err(panic) => {
                lock(&self.queue).push_front(task);
                std::panic::resume_unwind(panic);
            }
        }
    }
    pub fn poll_task(&self) -> bool {
        if self.propagates_crashes {
            let crash = lock(&DELAYED_CRASHES).first().cloned();
            if let Some(crash) = crash {
                panic!("{crash}");
            }
        }
        self.run_task_if(|task| {
            self.blocking.load(Ordering::Relaxed) != 0 || (self.should_run)(task)
        })
    }
    pub fn run_all_tasks(&self) {
        while self.poll_task() {}
    }
    pub fn execute_all_recent_internal_tasks(&self) -> bool {
        let mut ran = false;
        for _ in 0..self.pending_tasks_count() {
            if !self.run_task_if(|_| true) {
                break;
            }
            ran = true;
        }
        ran
    }
    pub fn managed_block(&self, mut condition: impl FnMut() -> bool) {
        let _guard = CountGuard::enter(&self.blocking);
        while !condition() {
            if !self.poll_task() {
                thread::yield_now();
                thread::park_timeout(Self::BLOCK_TIME);
            }
        }
    }
}
impl BlockableEventLoop {
    pub fn submit<R: Send + 'static>(
        &self,
        task: impl FnOnce() -> R + Send + 'static,
    ) -> mpsc::Receiver<thread::Result<R>> {
        let (send, receive) = mpsc::channel();
        if self.is_same_thread() && !(self.reentrant && self.running_task()) {
            let _ = send.send(catch_unwind(AssertUnwindSafe(task)));
        } else {
            self.enqueue(Box::new(move || {
                let _ = send.send(catch_unwind(AssertUnwindSafe(task)));
            }));
        }
        receive
    }

    pub fn execute_blocking(&self, task: Task) -> thread::Result<()> {
        if self.is_same_thread() {
            return catch_unwind(AssertUnwindSafe(task));
        }
        self.submit(task)
            .recv()
            .unwrap_or_else(|error| Err(Box::new(error)))
    }
}

impl TaskScheduler for BlockableEventLoop {
    fn name(&self) -> &str {
        &self.name
    }
    fn schedule(&self, task: Task) -> Result<(), ScheduleError> {
        self.enqueue(task);
        Ok(())
    }
}

pub struct ReentrantBlockableEventLoop<T = Task>(BlockableEventLoop<T>);
impl<T> ReentrantBlockableEventLoop<T> {
    pub fn new(mut base: BlockableEventLoop<T>) -> Self {
        base.reentrant = true;
        Self(base)
    }
}
impl<T> std::ops::Deref for ReentrantBlockableEventLoop<T> {
    type Target = BlockableEventLoop<T>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl TaskScheduler for ReentrantBlockableEventLoop {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn schedule(&self, task: Task) -> Result<(), ScheduleError> {
        self.0.schedule(task)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransformError {
    Rejected,
    WorkerPanicked,
}

pub type TransformResult<K, V> = mpsc::Receiver<Result<HashMap<K, V>, TransformError>>;

pub fn parallel_map_transform<K, U, V>(
    input: HashMap<K, U>,
    max_tasks: usize,
    dispatch: &Dispatch,
    operation: impl Fn(&K, U) -> Option<V> + Send + Sync + 'static,
) -> TransformResult<K, V>
where
    K: Eq + Hash + Send + 'static,
    U: Send + 'static,
    V: Send + 'static,
{
    let (send, receive) = mpsc::channel();
    let total = input.len();
    if total == 0 {
        let _ = send.send(Ok(HashMap::new()));
        return receive;
    }
    let count = max_tasks.clamp(1, total);
    let length = total.div_ceil(count);
    let full = if total.is_multiple_of(count) {
        count
    } else {
        total % count
    };
    let state = Arc::new(Mutex::new((count, Ok(HashMap::with_capacity(total)))));
    let operation = Arc::new(operation);
    let mut input = input.into_iter();
    for index in 0..count {
        let size = length - usize::from(index >= full);
        let batch: Vec<_> = input.by_ref().take(size).collect();
        let state = Arc::clone(&state);
        let operation = Arc::clone(&operation);
        let done = send.clone();
        let task = Box::new(move || {
            let batch = catch_unwind(AssertUnwindSafe(|| {
                batch
                    .into_iter()
                    .filter_map(|(key, value)| operation(&key, value).map(|output| (key, output)))
                    .collect::<Vec<_>>()
            }));
            let mut state = lock(&state);
            match batch {
                Ok(batch) => {
                    if let Ok(map) = &mut state.1 {
                        map.extend(batch);
                    }
                }
                Err(_) => state.1 = Err(TransformError::WorkerPanicked),
            }
            state.0 -= 1;
            if state.0 == 0 {
                let output = std::mem::replace(&mut state.1, Ok(HashMap::new()));
                let _ = done.send(output);
            }
        });
        if dispatch(task).is_err() {
            let _ = send.send(Err(TransformError::Rejected));
            break;
        }
    }
    receive
}

pub trait TaskChainer {
    fn append<T: Send + 'static>(
        &self,
        preparation: mpsc::Receiver<Result<T, PreparationError>>,
        task: impl FnOnce(T) + Send + 'static,
    ) -> Result<(), ScheduleError>;

    fn append_task(&self, task: Task) -> Result<(), ScheduleError> {
        let (ready, preparation) = mpsc::channel();
        let _ = ready.send(Ok(()));
        self.append(preparation, move |()| task())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreparationError {
    Failed,
    Cancelled,
}

pub struct FutureChain {
    dispatch: Dispatch,
    cancelled: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    previous: Mutex<Option<mpsc::Receiver<()>>>,
}
impl FutureChain {
    pub fn new(dispatch: Dispatch) -> Self {
        Self {
            dispatch,
            cancelled: Arc::new(AtomicBool::new(false)),
            closed: Arc::new(AtomicBool::new(false)),
            previous: Mutex::new(None),
        }
    }
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }
}
impl TaskChainer for FutureChain {
    fn append<T: Send + 'static>(
        &self,
        preparation: mpsc::Receiver<Result<T, PreparationError>>,
        task: impl FnOnce(T) + Send + 'static,
    ) -> Result<(), ScheduleError> {
        let mut tail = lock(&self.previous);
        let (done, next) = mpsc::channel();
        let previous = tail.replace(next);
        let cancelled = Arc::clone(&self.cancelled);
        let closed = Arc::clone(&self.closed);
        let dispatch = Arc::clone(&self.dispatch);
        thread::Builder::new()
            .spawn(move || {
                if let Some(previous) = previous {
                    let _ = previous.recv();
                }
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                match preparation.recv() {
                    Ok(Ok(value)) => {
                        let _ = dispatch(Box::new(move || {
                            let _done = done;
                            if !closed.load(Ordering::Acquire) {
                                let _ = catch_unwind(AssertUnwindSafe(|| task(value)));
                            }
                        }));
                    }
                    Ok(Err(PreparationError::Cancelled)) => {
                        cancelled.store(true, Ordering::Release);
                    }
                    _ => {}
                }
            })
            .map_err(|_| ScheduleError::Rejected)?;
        Ok(())
    }
}

pub struct ImmediateChainer(pub Dispatch);
impl TaskChainer for ImmediateChainer {
    fn append<T: Send + 'static>(
        &self,
        preparation: mpsc::Receiver<Result<T, PreparationError>>,
        task: impl FnOnce(T) + Send + 'static,
    ) -> Result<(), ScheduleError> {
        let dispatch = Arc::clone(&self.0);
        thread::Builder::new()
            .spawn(move || {
                if let Ok(Ok(value)) = preparation.recv() {
                    let _ = dispatch(Box::new(move || {
                        let _ = catch_unwind(AssertUnwindSafe(|| task(value)));
                    }));
                }
            })
            .map_err(|_| ScheduleError::Rejected)?;
        Ok(())
    }
}

struct WorkerState {
    queue: VecDeque<Task>,
    closed: bool,
    active: usize,
    idle: usize,
}

struct WorkerShared {
    state: Mutex<WorkerState>,
    notify: std::sync::Condvar,
    next_worker: AtomicUsize,
    name: String,
}

#[derive(Clone, Copy)]
enum PoolMode {
    Direct,
    Fixed,
    Cached(Duration),
}

/// Named workers with FIFO submission and cooperative shutdown.
pub struct WorkerPool {
    shared: Arc<WorkerShared>,
    mode: PoolMode,
}

impl WorkerPool {
    fn new(name: impl Into<String>, mode: PoolMode) -> Self {
        Self {
            shared: Arc::new(WorkerShared {
                state: Mutex::new(WorkerState {
                    queue: VecDeque::new(),
                    closed: false,
                    active: 0,
                    idle: 0,
                }),
                notify: std::sync::Condvar::new(),
                next_worker: AtomicUsize::new(1),
                name: name.into(),
            }),
            mode,
        }
    }

    pub fn fixed(name: impl Into<String>, threads: usize) -> std::io::Result<Self> {
        let mode = if threads == 0 {
            PoolMode::Direct
        } else {
            PoolMode::Fixed
        };
        let pool = Self::new(name, mode);
        {
            let mut state = lock(&pool.shared.state);
            for _ in 0..threads {
                Self::spawn(&pool.shared, pool.mode, &mut state)?;
            }
        }
        Ok(pool)
    }

    pub fn cached(name: impl Into<String>, keep_alive: Duration) -> Self {
        Self::new(name, PoolMode::Cached(keep_alive))
    }

    fn spawn(
        shared: &Arc<WorkerShared>,
        mode: PoolMode,
        state: &mut WorkerState,
    ) -> std::io::Result<()> {
        let number = shared.next_worker.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}{number}", shared.name);
        let shared = Arc::clone(shared);
        thread::Builder::new().name(name).spawn(move || {
            loop {
                let task = {
                    let mut state = lock(&shared.state);
                    loop {
                        if let Some(task) = state.queue.pop_front() {
                            break task;
                        }
                        if state.closed {
                            state.active -= 1;
                            shared.notify.notify_all();
                            return;
                        }
                        state.idle += 1;
                        let mut expired = false;
                        match mode {
                            PoolMode::Cached(duration) => {
                                let (guard, wait) = shared
                                    .notify
                                    .wait_timeout(state, duration)
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                state = guard;
                                expired = wait.timed_out();
                            }
                            _ => {
                                state = shared
                                    .notify
                                    .wait(state)
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                            }
                        }
                        state.idle -= 1;
                        if expired && state.queue.is_empty() {
                            state.active -= 1;
                            shared.notify.notify_all();
                            return;
                        }
                    }
                };
                let _ = catch_unwind(AssertUnwindSafe(task));
            }
        })?;
        state.active += 1;
        Ok(())
    }

    pub fn dispatch(&self) -> Dispatch {
        let shared = Arc::clone(&self.shared);
        let mode = self.mode;
        Arc::new(move |task| {
            let mut state = lock(&shared.state);
            if state.closed {
                return Err(task);
            }
            if matches!(mode, PoolMode::Direct) {
                state.active += 1;
                drop(state);
                let result = catch_unwind(AssertUnwindSafe(task));
                lock(&shared.state).active -= 1;
                shared.notify.notify_all();
                if let Err(panic) = result {
                    std::panic::resume_unwind(panic);
                }
                return Ok(());
            }
            if matches!(mode, PoolMode::Cached(_))
                && state.queue.len() >= state.idle
                && Self::spawn(&shared, mode, &mut state).is_err()
                && state.active == 0
            {
                return Err(task);
            }
            state.queue.push_back(task);
            shared.notify.notify_one();
            Ok(())
        })
    }

    pub fn shutdown(&self) {
        lock(&self.shared.state).closed = true;
        self.shared.notify.notify_all();
    }

    pub fn shutdown_and_wait(&self, timeout: Duration) -> bool {
        self.shutdown();
        let state = lock(&self.shared.state);
        let (state, _) = self
            .shared
            .notify
            .wait_timeout_while(state, timeout, |state| state.active > 0)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.active == 0
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.shutdown();
    }
}
