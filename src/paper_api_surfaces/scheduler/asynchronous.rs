use super::task::TaskScope;
use super::{Plugin, ScheduleError, ScheduledTask, TaskCallback, recover};
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    Nanoseconds,
    Microseconds,
    Milliseconds,
    Seconds,
    Minutes,
    Hours,
    Days,
}

impl TimeUnit {
    fn duration(self, value: i64) -> Duration {
        let nanos = match self {
            Self::Nanoseconds => 1,
            Self::Microseconds => 1_000,
            Self::Milliseconds => 1_000_000,
            Self::Seconds => 1_000_000_000,
            Self::Minutes => 60_000_000_000,
            Self::Hours => 3_600_000_000_000,
            Self::Days => 86_400_000_000_000,
        };
        Duration::from_nanos(value.saturating_mul(nanos) as u64)
    }
}

struct TimedTask {
    handle: ScheduledTask,
    deadline: Instant,
    period: Option<Duration>,
}

#[derive(Default)]
struct TimerState {
    closed: bool,
    next_id: u64,
    tasks: BTreeMap<u64, TimedTask>,
    waiting: BTreeMap<(Instant, u64), ()>,
}

#[derive(Default)]
struct Timer {
    state: Mutex<TimerState>,
    changed: Condvar,
}

impl Timer {
    fn remove(&self, id: u64) {
        let removed = {
            let mut state = recover(self.state.lock());
            let task = state.tasks.remove(&id);
            if let Some(task) = &task {
                state.waiting.remove(&(task.deadline, id));
                self.changed.notify_one();
            }
            task
        };
        drop(removed);
    }

    fn dispatch(self: Arc<Self>) {
        while let Some((id, task)) = self.next_task() {
            let timer = self.clone();
            let recovery = task.clone();
            let worker = thread::Builder::new()
                .name("paper-async-task".into())
                .spawn(move || {
                    if task.invoke(false, TaskScope::Unrestricted) && timer.repeat(id) {
                        return;
                    }
                    timer.remove(id);
                });
            if worker.is_err() {
                recovery.cancel();
                self.remove(id);
            }
        }
    }

    fn next_task(&self) -> Option<(u64, ScheduledTask)> {
        let mut state = recover(self.state.lock());
        while !state.closed {
            let Some((&(deadline, id), _)) = state.waiting.first_key_value() else {
                state = recover(self.changed.wait(state));
                continue;
            };
            let delay = deadline.saturating_duration_since(Instant::now());
            if !delay.is_zero() {
                (state, _) = recover(
                    self.changed
                        .wait_timeout(state, delay.min(Duration::from_secs(86_400))),
                );
                continue;
            }
            state.waiting.remove(&(deadline, id));
            if let Some(task) = state.tasks.get(&id) {
                return Some((id, task.handle.clone()));
            }
        }
        None
    }

    fn repeat(&self, id: u64) -> bool {
        let mut state = recover(self.state.lock());
        let Some(task) = state.tasks.get_mut(&id) else {
            return false;
        };
        let Some(next) = task
            .period
            .and_then(|period| task.deadline.checked_add(period))
        else {
            let task = task.handle.clone();
            drop(state);
            task.cancel();
            return false;
        };
        // Canvas runs a missed occurrence as soon as possible, then measures the
        // next period from that rescheduled occurrence.
        let deadline = next.max(Instant::now());
        task.deadline = deadline;
        state.waiting.insert((deadline, id), ());
        self.changed.notify_one();
        true
    }
}

#[derive(Default)]
struct AsyncRuntime {
    timer: Mutex<Option<Arc<Timer>>>,
}

impl Drop for AsyncRuntime {
    fn drop(&mut self) {
        let timer = recover(self.timer.get_mut()).take();
        if let Some(timer) = timer {
            let tasks = {
                let mut state = recover(timer.state.lock());
                state.closed = true;
                state.waiting.clear();
                timer.changed.notify_one();
                std::mem::take(&mut state.tasks)
            };
            for task in tasks.into_values() {
                task.handle.cancel();
            }
        }
    }
}

/// A wall-clock scheduler. One timer dispatches ready callbacks to independent
/// background threads. Dropping the last scheduler handle cancels queued work.
#[derive(Clone, Default)]
pub struct AsyncScheduler {
    runtime: Arc<AsyncRuntime>,
}

impl AsyncScheduler {
    pub fn run_now(
        &self,
        plugin: &Plugin,
        run: impl FnMut(ScheduledTask) + Send + 'static,
    ) -> Result<ScheduledTask, ScheduleError> {
        self.schedule(plugin, Duration::ZERO, None, Box::new(run))
    }

    pub fn run_delayed(
        &self,
        plugin: &Plugin,
        run: impl FnMut(ScheduledTask) + Send + 'static,
        delay: i64,
        unit: TimeUnit,
    ) -> Result<ScheduledTask, ScheduleError> {
        if delay < 0 {
            return Err(ScheduleError::InvalidDelay);
        }
        self.schedule(plugin, unit.duration(delay), None, Box::new(run))
    }

    pub fn run_at_fixed_rate(
        &self,
        plugin: &Plugin,
        run: impl FnMut(ScheduledTask) + Send + 'static,
        initial_delay: i64,
        period: i64,
        unit: TimeUnit,
    ) -> Result<ScheduledTask, ScheduleError> {
        if initial_delay < 0 {
            return Err(ScheduleError::InvalidDelay);
        }
        if period <= 0 {
            return Err(ScheduleError::InvalidPeriod);
        }
        self.schedule(
            plugin,
            unit.duration(initial_delay),
            Some(unit.duration(period)),
            Box::new(run),
        )
    }

    fn timer(&self) -> Result<Arc<Timer>, ScheduleError> {
        let mut existing = recover(self.runtime.timer.lock());
        if let Some(timer) = &*existing {
            return Ok(timer.clone());
        }
        let timer = Arc::new(Timer::default());
        let worker = timer.clone();
        thread::Builder::new()
            .name("paper-async-timer".into())
            .spawn(move || worker.dispatch())
            .map_err(|_| ScheduleError::WorkerUnavailable)?;
        *existing = Some(timer.clone());
        Ok(timer)
    }

    fn schedule(
        &self,
        plugin: &Plugin,
        delay: Duration,
        period: Option<Duration>,
        run: TaskCallback,
    ) -> Result<ScheduledTask, ScheduleError> {
        if !plugin.is_enabled() {
            return Err(ScheduleError::PluginDisabled);
        }
        let deadline = Instant::now()
            .checked_add(delay)
            .ok_or(ScheduleError::InvalidDelay)?;
        let timer = self.timer()?;
        let task = {
            let mut state = recover(timer.state.lock());
            let id = state.next_id;
            state.next_id = id.checked_add(1).ok_or(ScheduleError::TaskIdExhausted)?;
            let weak = Arc::downgrade(&timer);
            let task = ScheduledTask::new_async(plugin.clone(), period.is_some(), run, move || {
                if let Some(timer) = weak.upgrade() {
                    timer.remove(id);
                }
            });
            state.tasks.insert(
                id,
                TimedTask {
                    handle: task.clone(),
                    deadline,
                    period,
                },
            );
            state.waiting.insert((deadline, id), ());
            timer.changed.notify_one();
            task
        };
        if !plugin.is_enabled() {
            task.cancel();
        }
        Ok(task)
    }

    pub fn cancel_tasks(&self, plugin: &Plugin) {
        let timer = recover(self.runtime.timer.lock()).clone();
        if let Some(timer) = timer {
            let tasks: Vec<_> = recover(timer.state.lock())
                .tasks
                .values()
                .filter(|task| task.handle.owning_plugin().same_plugin(plugin))
                .map(|task| task.handle.clone())
                .collect();
            for task in tasks {
                task.cancel();
            }
        }
    }
}
