//! Legacy Bukkit tick scheduler and its Folia submission guard.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FoliaUnsupported;

impl std::fmt::Display for FoliaUnsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unsupported in region threading")
    }
}

impl std::error::Error for FoliaUnsupported {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchedulerError {
    UnsupportedOperation(FoliaUnsupported),
    DisabledPlugin,
    InvalidDelay,
    TaskPanicked,
    Cancelled,
    TimedOut,
    WorkerUnavailable,
    Exhausted,
}

impl std::fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedOperation(error) => error.fmt(f),
            Self::DisabledPlugin => f.write_str("Plugin attempted to register task while disabled"),
            Self::InvalidDelay => f.write_str("Task delay exceeds the scheduler tick range"),
            Self::TaskPanicked => f.write_str("Task panicked"),
            Self::Cancelled => f.write_str("Task was cancelled"),
            Self::TimedOut => f.write_str("Timed out waiting for task"),
            Self::WorkerUnavailable => f.write_str("Could not create an asynchronous worker"),
            Self::Exhausted => f.write_str("Scheduler task IDs are exhausted"),
        }
    }
}

impl std::error::Error for SchedulerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::UnsupportedOperation(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchedulerMode {
    Global,
    Regionized,
}

#[derive(Clone, Debug)]
pub struct CraftTask {
    pub id: u64,
    pub plugin: String,
    pub synchronous: bool,
    pub next_tick: u64,
    pub period: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct CraftAsyncDebugger {
    pub expires: u64,
    pub task: CraftTask,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftAsyncTask {
    pub id: u64,
    pub plugin: String,
    pub worker: ThreadId,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

enum FutureState<T> {
    Pending,
    Running,
    Complete(Result<Arc<T>, SchedulerError>),
}

struct FutureCell<T> {
    state: Mutex<FutureState<T>>,
    complete: Condvar,
}

pub struct CraftFuture<T>(Arc<FutureCell<T>>);

impl<T> Clone for CraftFuture<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> CraftFuture<T> {
    fn pending() -> Self {
        Self(Arc::new(FutureCell {
            state: Mutex::new(FutureState::Pending),
            complete: Condvar::new(),
        }))
    }

    pub fn cancel(&self) -> bool {
        let mut state = lock(&self.0.state);
        if !matches!(*state, FutureState::Pending) {
            return false;
        }
        *state = FutureState::Complete(Err(SchedulerError::Cancelled));
        self.0.complete.notify_all();
        true
    }

    pub fn is_done(&self) -> bool {
        matches!(*lock(&self.0.state), FutureState::Complete(_))
    }

    pub fn get(&self, timeout: Option<Duration>) -> Result<Arc<T>, SchedulerError> {
        let pending = |state: &mut FutureState<T>| !matches!(*state, FutureState::Complete(_));
        let state = lock(&self.0.state);
        let state = if let Some(timeout) = timeout {
            self.0
                .complete
                .wait_timeout_while(state, timeout, pending)
                .unwrap_or_else(|error| error.into_inner())
                .0
        } else {
            self.0
                .complete
                .wait_while(state, pending)
                .unwrap_or_else(|error| error.into_inner())
        };
        match &*state {
            FutureState::Complete(result) => result.clone(),
            _ => Err(SchedulerError::TimedOut),
        }
    }

    fn run(&self, callable: impl FnOnce() -> T) {
        {
            let mut state = lock(&self.0.state);
            if !matches!(*state, FutureState::Pending) {
                return;
            }
            *state = FutureState::Running;
        }
        let result = catch_unwind(AssertUnwindSafe(callable))
            .map(Arc::new)
            .map_err(|_| SchedulerError::TaskPanicked);
        *lock(&self.0.state) = FutureState::Complete(result);
        self.0.complete.notify_all();
    }
}

type Callback = Arc<dyn Fn(u64) + Send + Sync>;
type Cancel = Box<dyn Fn() + Send>;
type AsyncResult = (u64, Result<(), SchedulerError>);

struct Scheduled {
    task: CraftTask,
    callback: Callback,
    cancel: Option<Cancel>,
}

#[derive(Default)]
pub struct CraftAsyncScheduler {
    workers: Vec<(CraftAsyncTask, JoinHandle<AsyncResult>)>,
    recent: VecDeque<CraftAsyncDebugger>,
}

impl CraftAsyncScheduler {
    fn dispatch(
        &mut self,
        task: &CraftTask,
        callback: Callback,
        now: u64,
    ) -> Result<(), SchedulerError> {
        let id = task.id;
        let worker = thread::Builder::new()
            .name(format!("Bukkit async task {id}"))
            .spawn(move || (id, invoke(&callback, id)))
            .map_err(|_| SchedulerError::WorkerUnavailable)?;
        self.workers.push((
            CraftAsyncTask {
                id,
                plugin: task.plugin.clone(),
                worker: worker.thread().id(),
            },
            worker,
        ));
        self.recent.push_back(CraftAsyncDebugger {
            expires: now.saturating_add(30),
            task: task.clone(),
        });
        Ok(())
    }

    pub fn workers(&self) -> impl Iterator<Item = &CraftAsyncTask> {
        self.workers
            .iter()
            .filter(|(_, worker)| !worker.is_finished())
            .map(|(task, _)| task)
    }

    pub fn recent(&self) -> impl Iterator<Item = &CraftAsyncDebugger> {
        self.recent.iter()
    }

    fn reap(&mut self, now: u64) -> Vec<AsyncResult> {
        self.recent.retain(|entry| entry.expires >= now);
        let mut results = Vec::new();
        let mut index = 0;
        while index < self.workers.len() {
            if self.workers[index].1.is_finished() {
                let (task, worker) = self.workers.swap_remove(index);
                results.push(
                    worker
                        .join()
                        .unwrap_or((task.id, Err(SchedulerError::TaskPanicked))),
                );
            } else {
                index += 1;
            }
        }
        results
    }
}

fn invoke(callback: &Callback, id: u64) -> Result<(), SchedulerError> {
    catch_unwind(AssertUnwindSafe(|| callback(id))).map_err(|_| SchedulerError::TaskPanicked)
}

pub struct CraftScheduler {
    mode: SchedulerMode,
    now: u64,
    next_id: u64,
    queued: BTreeMap<(u64, u64), Scheduled>,
    disabled: BTreeSet<String>,
    asynchronous: CraftAsyncScheduler,
}

impl CraftScheduler {
    pub fn new(mode: SchedulerMode) -> Self {
        Self {
            mode,
            now: 0,
            next_id: 1,
            queued: BTreeMap::new(),
            disabled: BTreeSet::new(),
            asynchronous: CraftAsyncScheduler::default(),
        }
    }

    pub fn guard(&self) -> Result<(), SchedulerError> {
        if self.mode == SchedulerMode::Regionized {
            return Err(SchedulerError::UnsupportedOperation(FoliaUnsupported));
        }
        Ok(())
    }

    pub fn schedule(
        &mut self,
        plugin: &str,
        sync: bool,
        delay: i64,
        period: i64,
        callback: impl Fn(u64) + Send + Sync + 'static,
    ) -> Result<u64, SchedulerError> {
        self.submit(plugin, sync, delay, period, Arc::new(callback), None)
    }

    pub fn call_sync_method<T: Send + Sync + 'static>(
        &mut self,
        plugin: &str,
        callback: impl FnOnce() -> T + Send + 'static,
    ) -> Result<CraftFuture<T>, SchedulerError> {
        let future = CraftFuture::pending();
        let callable = Mutex::new(Some(callback));
        let run = future.clone();
        let cancel = future.clone();
        self.submit(
            plugin,
            true,
            0,
            -1,
            Arc::new(move |_| {
                if let Some(callable) = lock(&callable).take() {
                    run.run(callable);
                }
            }),
            Some(Box::new(move || {
                cancel.cancel();
            })),
        )?;
        Ok(future)
    }

    fn submit(
        &mut self,
        plugin: &str,
        sync: bool,
        delay: i64,
        period: i64,
        callback: Callback,
        cancel: Option<Cancel>,
    ) -> Result<u64, SchedulerError> {
        if self.disabled.contains(plugin) {
            return Err(SchedulerError::DisabledPlugin);
        }
        self.guard()?;
        let next_tick = self
            .now
            .checked_add(delay.max(0) as u64)
            .ok_or(SchedulerError::InvalidDelay)?;
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(SchedulerError::Exhausted)?;
        let period = match period {
            0 => Some(1),
            1.. => Some(period as u64),
            _ => None,
        };
        let task = CraftTask {
            id,
            plugin: plugin.into(),
            synchronous: sync,
            next_tick,
            period,
        };
        self.queued.insert(
            (next_tick, id),
            Scheduled {
                task,
                callback,
                cancel,
            },
        );
        Ok(id)
    }

    pub fn cancel_task(&mut self, id: u64) -> bool {
        let key = self.queued.keys().find(|key| key.1 == id).copied();
        if let Some(scheduled) = key.and_then(|key| self.queued.remove(&key)) {
            if let Some(cancel) = scheduled.cancel {
                cancel();
            }
            return true;
        }
        false
    }

    pub fn cancel_tasks(&mut self, owner: &str) {
        self.queued.retain(|_, scheduled| {
            if scheduled.task.plugin != owner {
                return true;
            }
            if let Some(cancel) = scheduled.cancel.take() {
                cancel();
            }
            false
        });
    }

    pub fn disable_plugin(&mut self, owner: &str) {
        self.disabled.insert(owner.into());
        self.cancel_tasks(owner);
    }

    pub fn enable_plugin(&mut self, owner: &str) {
        self.disabled.remove(owner);
    }

    pub fn pending_tasks(&self) -> impl Iterator<Item = &CraftTask> {
        self.queued.values().map(|scheduled| &scheduled.task)
    }

    pub fn is_queued(&self, id: u64) -> bool {
        self.pending_tasks().any(|task| task.id == id)
    }

    pub fn asynchronous(&self) -> &CraftAsyncScheduler {
        &self.asynchronous
    }

    pub fn heartbeat(&mut self, tick: u64) -> Vec<AsyncResult> {
        self.now = self.now.max(tick);
        let mut results = self.asynchronous.reap(self.now);
        while self
            .queued
            .first_key_value()
            .is_some_and(|(key, _)| key.0 <= self.now)
        {
            let Some((_, mut scheduled)) = self.queued.pop_first() else {
                break;
            };
            let task = &mut scheduled.task;
            if task.synchronous {
                results.push((task.id, invoke(&scheduled.callback, task.id)));
            } else if let Err(error) =
                self.asynchronous
                    .dispatch(task, scheduled.callback.clone(), self.now)
            {
                results.push((task.id, Err(error)));
            }
            if let Some(next) = task.period.and_then(|period| self.now.checked_add(period)) {
                task.next_tick = next;
                self.queued.insert((next, task.id), scheduled);
            }
        }
        results
    }
}

impl Drop for CraftScheduler {
    fn drop(&mut self) {
        for scheduled in self.queued.values_mut() {
            if let Some(cancel) = scheduled.cancel.take() {
                cancel();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folia_rejects_every_submission_without_enqueuing() {
        let mut scheduler = CraftScheduler::new(SchedulerMode::Regionized);
        let unsupported = SchedulerError::UnsupportedOperation(FoliaUnsupported);
        assert_eq!(unsupported.to_string(), "Unsupported in region threading");
        for sync in [true, false] {
            assert_eq!(
                scheduler.schedule("plugin", sync, -1, 0, |_| panic!()),
                Err(unsupported)
            );
        }
        assert_eq!(
            scheduler.call_sync_method("plugin", || 42).err(),
            Some(unsupported)
        );
        assert_eq!(scheduler.pending_tasks().count(), 0);
    }

    #[test]
    fn heartbeat_runs_due_tasks_fifo_and_reschedules() {
        let mut scheduler = CraftScheduler::new(SchedulerMode::Global);
        let first = scheduler.schedule("p", true, 2, 0, |_| {}).unwrap();
        let second = scheduler.schedule("p", true, 2, -1, |_| {}).unwrap();
        assert!(scheduler.heartbeat(1).is_empty());
        assert_eq!(scheduler.heartbeat(2), [(first, Ok(())), (second, Ok(()))]);
        assert_eq!(scheduler.heartbeat(10), [(first, Ok(()))]);
        assert!(scheduler.cancel_task(first));
        assert!(scheduler.heartbeat(11).is_empty());
    }

    #[test]
    fn async_worker_runs_off_the_heartbeat_thread_and_cancel_stops_repeats() {
        let owner = thread::current().id();
        let (send, receive) = std::sync::mpsc::channel();
        let mut scheduler = CraftScheduler::new(SchedulerMode::Global);
        let id = scheduler
            .schedule("plugin", false, 0, 1, move |id| {
                send.send((id, thread::current().id())).unwrap();
            })
            .unwrap();
        scheduler.heartbeat(0);
        let (received, worker) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(received, id);
        assert_ne!(worker, owner);
        assert!(scheduler.is_queued(id));
        scheduler.cancel_tasks("plugin");
        assert!(!scheduler.is_queued(id));
        scheduler.heartbeat(1);
        assert!(receive.try_recv().is_err());
    }

    #[test]
    fn future_completes_or_is_cancelled_with_its_owner() {
        let mut scheduler = CraftScheduler::new(SchedulerMode::Global);
        let value = scheduler.call_sync_method("p", || 42).unwrap();
        assert_eq!(
            value.get(Some(Duration::ZERO)),
            Err(SchedulerError::TimedOut)
        );
        scheduler.heartbeat(0);
        assert_eq!(*value.get(None).unwrap(), 42);
        let cancelled = scheduler.call_sync_method("p", || panic!()).unwrap();
        scheduler.disable_plugin("p");
        assert_eq!(cancelled.get(None), Err(SchedulerError::Cancelled));
    }
}
