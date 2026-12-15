//! Delayed global callbacks from Paper's FoliaGlobalRegionScheduler.
//!
//! The global tick owner drains the due queue before advancing game clocks,
//! including while frozen. Other threads can post work during those callbacks.

use crate::scheduler::{ScheduleError, validate_timing};
use crate::task::{ExecutionState, ScheduledTask, TaskHandle};
use crate::tick::TickStart;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug)]
pub struct GlobalTick {
    pub number: i64,
    pub runs_game_elements: bool,
    pub sprinting: bool,
    pub start: TickStart,
}

#[derive(Default)]
struct Queue {
    tick: i64,
    ticking: bool,
    closed: bool,
    pending: usize,
    deadlines: BTreeMap<i64, VecDeque<ScheduledTask<GlobalTick>>>,
}

impl Queue {
    fn push(&mut self, delay: i64, task: ScheduledTask<GlobalTick>) {
        self.deadlines
            .entry(self.tick.wrapping_add(delay))
            .or_default()
            .push_back(task);
    }

    fn pop_due(&mut self) -> Option<ScheduledTask<GlobalTick>> {
        let due = self.deadlines.get_mut(&self.tick)?;
        let task = due.pop_front()?;
        if due.is_empty() {
            self.deadlines.remove(&self.tick);
        }
        if !task.is_repeating() {
            self.pending -= 1;
        }
        Some(task)
    }
}

/// Shared producer and single global tick owner. Close explicitly on shutdown
/// to release callbacks that capture their own submission handle.
#[derive(Clone)]
pub struct GlobalQueue {
    inner: Arc<Mutex<Queue>>,
    limit: usize,
}

impl Default for GlobalQueue {
    fn default() -> Self {
        Self::new(usize::MAX)
    }
}

impl GlobalQueue {
    pub fn new(limit: usize) -> Self {
        Self {
            inner: Arc::default(),
            limit,
        }
    }

    pub fn current_tick(&self) -> i64 {
        self.inner.lock().unwrap().tick
    }

    /// Occupied slots include running repeaters and cancelled entries awaiting
    /// their deadline. A running one-shot releases its slot before the callback.
    pub fn pending(&self) -> usize {
        self.inner.lock().unwrap().pending
    }

    pub fn add(
        &self,
        delay: i64,
        period: Option<i64>,
        callback: impl FnMut(&TaskHandle, GlobalTick) + Send + 'static,
    ) -> Result<TaskHandle, ScheduleError> {
        validate_timing(delay, period)?;
        let task = ScheduledTask::new(period, Box::new(callback));
        let mut queue = self.inner.lock().unwrap();
        if queue.closed {
            return Err(ScheduleError::Stopped);
        }
        if queue.pending >= self.limit {
            return Err(ScheduleError::QueueFull);
        }
        let handle = task.handle();
        queue.push(delay, task);
        queue.pending += 1;
        Ok(handle)
    }

    /// Called once per global tick, starting at tick one. Equal deadlines
    /// execute in insertion order. New submissions observe the current tick.
    pub fn run_due(&self, tick: GlobalTick) {
        {
            let mut queue = self.inner.lock().unwrap();
            if queue.closed {
                return;
            }
            if queue.ticking || tick.number != queue.tick.wrapping_add(1) {
                drop(queue);
                panic!("global ticks must run once, in order, on one owner");
            }
            queue.ticking = true;
            queue.tick = tick.number;
        }
        loop {
            let task = {
                let mut queue = self.inner.lock().unwrap();
                let Some(task) = queue.pop_due() else {
                    queue.ticking = false;
                    return;
                };
                task
            };
            // Never hold the queue lock while running or dropping user code.
            let delay = task.run(tick, ExecutionState::Cancelled);
            if task.is_repeating() {
                let mut queue = self.inner.lock().unwrap();
                if queue.closed {
                    return;
                }
                if let Some(delay) = delay {
                    queue.push(delay, task);
                } else {
                    queue.pending -= 1;
                }
            }
        }
    }

    /// Stop accepting work and cancel queued callbacks. A callback already
    /// taken by the tick owner may finish, but cannot schedule another run.
    pub fn close(&self) {
        let deadlines = {
            let mut queue = self.inner.lock().unwrap();
            queue.closed = true;
            queue.pending = 0;
            std::mem::take(&mut queue.deadlines)
        };
        drop(deadlines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::CancelledState;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    fn frozen_tick(number: i64) -> GlobalTick {
        GlobalTick {
            number,
            runs_game_elements: false,
            sprinting: false,
            start: TickStart {
                interval_ns: 50_000_000,
                broadcast: false,
                overload_ns: None,
            },
        }
    }

    #[test]
    fn frozen_ticks_run_tasks_and_preserve_the_repeater_slot() {
        let queue = GlobalQueue::new(1);
        let inner = queue.clone();
        let (send, receive) = mpsc::channel();
        let handle = queue
            .add(1, Some(2), move |task, tick| {
                let error = inner.add(1, None, |_, _| {}).err();
                send.send((tick.number, tick.runs_game_elements, error))
                    .unwrap();
                if tick.number == 3 {
                    task.cancel();
                }
            })
            .unwrap();
        for n in 1..=5 {
            queue.run_due(frozen_tick(n));
        }
        assert_eq!(
            receive.try_iter().collect::<Vec<_>>(),
            [1, 3].map(|n| (n, false, Some(ScheduleError::QueueFull)))
        );
        assert_eq!(queue.current_tick(), 5);
        assert_eq!(queue.pending(), 0);
        assert_eq!(handle.execution_state(), ExecutionState::Cancelled);
        assert_eq!(handle.cancel(), CancelledState::CancelledAlready);
    }

    #[test]
    fn cancellation_and_external_submission_during_a_global_callback() {
        let queue = GlobalQueue::new(2);
        let timeout = Duration::from_secs(5);
        let (entered, started) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let running = queue
            .add(1, Some(1), move |_, _| {
                entered.send(()).unwrap();
                wait.recv_timeout(timeout).unwrap();
            })
            .unwrap();
        let nested = thread::scope(|scope| {
            scope.spawn(|| queue.run_due(frozen_tick(1)));
            started.recv_timeout(timeout).unwrap();
            assert_eq!(running.cancel(), CancelledState::NextRunsCancelled);
            assert_eq!(running.execution_state(), ExecutionState::CancelledRunning);
            let nested = queue.add(1, None, |_, _| {}).unwrap();
            resume.send(()).unwrap();
            nested
        });
        assert_eq!(running.execution_state(), ExecutionState::Cancelled);
        assert_eq!(nested.execution_state(), ExecutionState::Idle);
        queue.run_due(frozen_tick(2));
        assert_eq!(nested.execution_state(), ExecutionState::Finished);
        assert_eq!(queue.pending(), 0);
    }

    #[test]
    fn close_cancels_queued_callbacks_and_stops_an_active_repeater() {
        let queue = GlobalQueue::default();
        let stop = queue.clone();
        let first = queue.add(1, Some(1), move |_, _| stop.close()).unwrap();
        let second = queue.add(1, None, |_, _| {}).unwrap();
        let future = queue.add(500, None, |_, _| {}).unwrap();
        queue.run_due(frozen_tick(1));
        queue.close();
        assert!(first.is_cancelled());
        assert!(second.is_cancelled());
        assert!(future.is_cancelled());
        assert_eq!(queue.pending(), 0);
        assert_eq!(
            queue.add(1, None, |_, _| {}).err(),
            Some(ScheduleError::Stopped)
        );
    }

    #[test]
    fn invalid_submissions_and_shutdown_drop_captures_outside_the_lock() {
        struct OnDrop(GlobalQueue, mpsc::Sender<usize>);
        impl Drop for OnDrop {
            fn drop(&mut self) {
                self.1.send(self.0.pending()).unwrap();
            }
        }
        let queue = GlobalQueue::new(1);
        let (send, receive) = mpsc::channel();
        let capture = || {
            let on_drop = OnDrop(queue.clone(), send.clone());
            move |_: &TaskHandle, _: GlobalTick| {
                let _ = &on_drop;
            }
        };
        assert_eq!(
            queue.add(0, None, capture()).err(),
            Some(ScheduleError::InvalidDelay)
        );
        assert_eq!(
            queue.add(1, Some(0), capture()).err(),
            Some(ScheduleError::InvalidPeriod)
        );
        queue.add(1, None, capture()).unwrap();
        assert_eq!(
            queue.add(1, None, capture()).err(),
            Some(ScheduleError::QueueFull)
        );
        queue.close();
        assert_eq!(
            queue.add(1, None, capture()).err(),
            Some(ScheduleError::Stopped)
        );
        assert_eq!(receive.try_iter().collect::<Vec<_>>(), [0, 0, 1, 0, 0]);
    }
}
