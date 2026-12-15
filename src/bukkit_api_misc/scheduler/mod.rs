//! `org.bukkit.scheduler` task contracts.
//!
//! [`BukkitTask`] and [`BukkitWorker`] are plain value objects. The
//! [`BukkitScheduler`] interface is reproduced for completeness, and
//! [`BukkitRunnable`] faithfully reproduces the Java single-schedule guard: a
//! runnable can only be scheduled once, and id/cancellation queries require it
//! to already be scheduled.

/// A scheduled task handle (`BukkitTask`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BukkitTask {
    task_id: i32,
    owner: String,
    sync: bool,
    cancelled: bool,
}

impl BukkitTask {
    /// Create a task with the given id, owner plugin name and sync flag.
    pub fn new(task_id: i32, owner: String, sync: bool) -> Self {
        BukkitTask {
            task_id,
            owner,
            sync,
            cancelled: false,
        }
    }

    pub fn task_id(&self) -> i32 {
        self.task_id
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn is_sync(&self) -> bool {
        self.sync
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }
}

/// An in-flight async worker (`BukkitWorker`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BukkitWorker {
    task_id: i32,
    owner: String,
    thread: String,
}

impl BukkitWorker {
    /// Create a worker with the given task id, owner and thread name.
    pub fn new(task_id: i32, owner: String, thread: String) -> Self {
        BukkitWorker {
            task_id,
            owner,
            thread,
        }
    }

    pub fn task_id(&self) -> i32 {
        self.task_id
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn thread(&self) -> &str {
        &self.thread
    }
}

/// The scheduler service (`BukkitScheduler`). Task scheduling is host-supplied;
/// the interface mirrors the Paper methods with data-level parameters.
pub trait BukkitScheduler {
    /// `runTask`: schedule `task` on the next tick.
    fn run_task(&mut self, plugin: &str, task: RunnableTask) -> BukkitTask;
    /// `runTaskLater`: schedule after `delay` ticks.
    fn run_task_later(&mut self, plugin: &str, task: RunnableTask, delay: i64) -> BukkitTask;
    /// `runTaskTimer`: schedule with `delay` and repeating `period`.
    fn run_task_timer(
        &mut self,
        plugin: &str,
        task: RunnableTask,
        delay: i64,
        period: i64,
    ) -> BukkitTask;
    /// `cancelTask`: cancel a task by id.
    fn cancel_task(&mut self, task_id: i32);
    /// `cancelTasks`: cancel all tasks for `plugin`.
    fn cancel_tasks(&mut self, plugin: &str);
}

/// The runnable payload scheduled through [`BukkitScheduler`]: a tag naming the
/// work and an optional period marker used by the runnable guard messages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunnableTask {
    pub id: i32,
    pub sync: bool,
}

/// `BukkitRunnable`: a self-scheduling runnable with a single-schedule guard.
#[derive(Clone, Debug, Default)]
pub struct BukkitRunnable {
    task: Option<BukkitTask>,
}

impl BukkitRunnable {
    pub fn new() -> Self {
        BukkitRunnable { task: None }
    }

    /// `getTaskId`: the id of the scheduled task.
    pub fn task_id(&self) -> Result<i32, RunnableError> {
        self.task
            .as_ref()
            .map(BukkitTask::task_id)
            .ok_or(RunnableError::NotScheduled)
    }

    /// `isCancelled`: whether the scheduled task was cancelled.
    pub fn is_cancelled(&self) -> Result<bool, RunnableError> {
        self.task
            .as_ref()
            .map(BukkitTask::is_cancelled)
            .ok_or(RunnableError::NotScheduled)
    }

    /// `cancel`: cancel the scheduled task through the scheduler.
    pub fn cancel(&mut self, scheduler: &mut dyn BukkitScheduler) -> Result<(), RunnableError> {
        let id = self.task_id()?;
        scheduler.cancel_task(id);
        if let Some(task) = self.task.as_mut() {
            task.cancel();
        }
        Ok(())
    }

    /// Schedule `runnable` with `scheduler`, enforcing the single-schedule
    /// guard (`runTask` and friends). The closure picks the scheduler method so
    /// sync/async/late/timer variants all funnel through here.
    pub fn setup<F>(
        &mut self,
        scheduler: &mut dyn BukkitScheduler,
        plugin: &str,
        f: F,
    ) -> BukkitTask
    where
        F: FnOnce(&mut dyn BukkitScheduler, &str, RunnableTask) -> BukkitTask,
    {
        self.check_not_yet_scheduled();
        let task = f(scheduler, plugin, RunnableTask { id: 0, sync: true });
        self.task = Some(task.clone());
        task
    }

    fn check_not_yet_scheduled(&self) {
        if let Some(task) = &self.task {
            panic!("Already scheduled as {}", task.task_id());
        }
    }
}

/// Errors from the [`BukkitRunnable`] guard (Java throws `IllegalStateException`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunnableError {
    NotScheduled,
}
