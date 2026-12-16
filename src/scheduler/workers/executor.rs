use super::*;
use crate::tick::Action;
use std::io;
use std::sync::{Arc, TryLockError, Weak};
use std::thread::JoinHandle;

/// Owns the worker threads. Retain this on the supervising thread and give
/// producers the cloneable handle. Dropping the executor requests stop and joins.
#[must_use]
pub struct Executor {
    live: Arc<TickWorld>,
    finished: bool,
}

type RegionVisitor = dyn Fn(Tick, &TickWorld, RegionDataMut<'_>) + Send + Sync;
type GlobalVisitor = dyn Fn(GlobalTick, &TickWorld) + Send + Sync;

struct Visitors {
    region: Box<RegionVisitor>,
    global: Box<GlobalVisitor>,
}

pub(super) struct Worker {
    retiring: Arc<AtomicBool>,
    pub(super) thread: JoinHandle<()>,
}

pub(super) struct WorkerPool {
    host: Weak<TickWorld>,
    visitors: Weak<Visitors>,
    pub(super) active: Vec<Worker>,
    retiring: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    fn retire_from(&mut self, target: usize) {
        for worker in self.active.drain(target..) {
            worker.retiring.store(true, Ordering::Relaxed);
            self.retiring.push(worker.thread);
        }
    }

    fn reap(&mut self) {
        let mut index = 0;
        while index < self.retiring.len() {
            if self.retiring[index].is_finished() {
                let _ = self.retiring.swap_remove(index).join();
            } else {
                index += 1;
            }
        }
    }
}

pub(crate) struct RuntimeSnapshot {
    pub stats: RuntimeStats,
    pub workers: usize,
    pub regions: usize,
    pub pending: usize,
    pub target_tps: f32,
    pub global_tps: Option<f64>,
    pub global_frozen: bool,
    pub global_sprinting: bool,
    pub stopped: bool,
}

impl Scheduler {
    /// Run until a stop request or a failing visitor. The limit applies
    /// separately to the global queue and to location tasks across this world.
    pub fn start(
        self,
        workers: NonZeroUsize,
        queue_limit: NonZeroUsize,
        region: impl Fn(Tick, &TickWorld, RegionDataMut<'_>) + Send + Sync + 'static,
        global: impl Fn(GlobalTick, &TickWorld) + Send + Sync + 'static,
    ) -> io::Result<Executor> {
        Executor::start_with_policy(
            self,
            workers,
            queue_limit,
            SchedulerPolicy::Edf,
            region,
            global,
        )
    }
}

impl TickWorld {
    pub fn policy(&self) -> SchedulerPolicy {
        self.policy
    }

    /// Number of slots available to claim new ticks. Retiring workers may
    /// still own their last claim until its callback returns.
    pub fn worker_count(&self) -> usize {
        self.lock().worker_target
    }

    /// Change the number of slots without waiting for any in-flight tick.
    /// A failed grow leaves the previous worker count in effect.
    pub fn resize_workers(&self, workers: NonZeroUsize) -> io::Result<()> {
        let pool = self
            .pool
            .as_ref()
            .ok_or_else(|| io::Error::other("scoped executor"))?;
        let mut pool = pool.lock().unwrap();
        pool.reap();
        let mut batch = self
            .batch
            .lock()
            .map_err(|_| io::Error::other("region scheduler poisoned"))?;
        if batch.stopped {
            return Err(io::Error::other("region executor stopped"));
        }

        let target = workers.get();
        let previous = pool.active.len();
        if target < previous {
            pool.retire_from(target);
        }
        for index in previous..target {
            let live = pool.host.upgrade().expect("live executor");
            let Some(callbacks) = pool.visitors.upgrade() else {
                pool.retire_from(previous);
                self.changed.notify_all();
                return Err(io::Error::other("region executor stopped"));
            };
            let retiring = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&retiring);
            match thread::Builder::new()
                .name(format!("Folia Region Scheduler Thread #{}", index + 1))
                .spawn(move || live.worker(index, &flag, &*callbacks.region, &*callbacks.global))
            {
                Ok(thread) => pool.active.push(Worker { retiring, thread }),
                Err(error) => {
                    pool.retire_from(previous);
                    self.changed.notify_all();
                    return Err(error);
                }
            }
        }
        if previous != target {
            batch.world.ready.configure(self.policy, target);
            batch.worker_target = target;
            self.changed.notify_all();
        }
        Ok(())
    }

    /// Canvas's server target selects the global handle and all current
    /// regions, including handles temporarily claimed by a worker.
    pub(crate) fn post_console(&self, action: Action, include_regions: bool) -> io::Result<()> {
        let batch = self
            .batch
            .lock()
            .map_err(|_| io::Error::other("region scheduler poisoned"))?;
        if batch.stopped {
            return Err(io::Error::other("region executor stopped"));
        }
        let mut targets = Vec::new();
        if include_regions {
            let world = &batch.world;
            targets.reserve(world.regions.region_ids().len());
            targets.extend(world.handles.values().map(|h| h.state.sender()));
            targets.extend(world.in_flight.values().map(|claim| claim.control.clone()));
        }
        drop(batch);
        let (_, global) = self
            .global
            .as_ref()
            .ok_or_else(|| io::Error::other("no global tick handle"))?;
        global.post_console(action).map_err(io::Error::other)?;
        for target in targets {
            // A merge or split may have retired the original handle.
            let _ = target.post_console(action);
        }
        Ok(())
    }
}

impl Executor {
    pub fn start_with_policy(
        mut world: Scheduler,
        workers: NonZeroUsize,
        queue_limit: NonZeroUsize,
        policy: impl Into<SchedulerPolicy>,
        region: impl Fn(Tick, &TickWorld, RegionDataMut<'_>) + Send + Sync + 'static,
        global: impl Fn(GlobalTick, &TickWorld) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        world.drain_work_releases();
        if world.pending_tasks > queue_limit.get() || world.work.pending > queue_limit.get() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "queued tasks exceed executor capacity",
            ));
        }
        world.prepare(None);
        let visitors = Arc::new(Visitors {
            region: Box::new(region),
            global: Box::new(global),
        });
        let live = Arc::new_cyclic(|host| {
            let mut live = TickWorld::new(world, Some(queue_limit));
            live.policy = policy.into();
            live.pool = Some(Mutex::new(WorkerPool {
                host: host.clone(),
                visitors: Arc::downgrade(&visitors),
                active: Vec::new(),
                retiring: Vec::new(),
            }));
            live
        });
        let executor = Self {
            live,
            finished: false,
        };
        executor.resize(workers)?;
        drop(visitors);
        Ok(executor)
    }

    pub fn resize(&self, workers: NonZeroUsize) -> io::Result<()> {
        self.live.resize_workers(workers)
    }

    pub fn handle(&self) -> Arc<TickWorld> {
        Arc::clone(&self.live)
    }

    pub(crate) fn post_console(&self, action: Action, include_regions: bool) -> io::Result<()> {
        self.live.post_console(action, include_regions)
    }

    /// Report terminal states without joining workers or waiting on topology
    /// changes. A busy worker or a late tick is not evidence of failure.
    pub fn check_health(&self) -> io::Result<()> {
        match self.live.batch.try_lock() {
            Ok(batch) if batch.result.is_err() => Err(io::Error::other("region worker failed")),
            Ok(batch) if batch.stopped => Err(io::Error::other("region executor stopped")),
            Err(TryLockError::Poisoned(_)) => Err(io::Error::other("region scheduler poisoned")),
            _ => Ok(()),
        }
    }

    pub(crate) fn snapshot(&self) -> Option<RuntimeSnapshot> {
        self.live.runtime_snapshot()
    }

    pub fn request_stop(&self) {
        self.live.request_stop();
    }

    /// Wait for a visitor or another thread to request stop. A failed tick
    /// propagates its panic payload after the other workers finish.
    pub fn join(mut self) -> thread::Result<RuntimeStats> {
        self.finish()
    }

    pub fn shutdown(self) -> thread::Result<RuntimeStats> {
        self.request_stop();
        self.join()
    }

    fn finish(&mut self) -> thread::Result<RuntimeStats> {
        {
            // Wait before taking the pool so resize remains available to
            // producers until the stop request has actually been made.
            let mut batch = self.live.batch.lock().unwrap_or_else(|e| e.into_inner());
            while !batch.stopped {
                batch = self
                    .live
                    .changed
                    .wait(batch)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
        let threads = {
            let mut pool = self.live.pool.as_ref().unwrap().lock().unwrap();
            pool.retire_from(0);
            std::mem::take(&mut pool.retiring)
        };
        for worker in threads {
            if let Err(error) = worker.join() {
                self.live
                    .batch
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .stop(Err(error));
                self.live.changed.notify_all();
            }
        }
        // A callback may capture the live handle. Break those cycles and drop
        // all captures without holding either queue's mutex.
        self.live.global.as_ref().unwrap().0.close();
        let mut batch = self.live.batch.lock().unwrap_or_else(|e| e.into_inner());
        batch.worker_target = 0;
        let mut world = std::mem::take(&mut batch.world);
        if self
            .live
            .extended_reports
            .load(std::sync::atomic::Ordering::Acquire)
            && batch.result.is_ok()
            && world.in_flight.is_empty()
        {
            // Canvas runs plugin disable with a synchronous shutdown context.
            // Preserve the last topology and migration records, never handles
            // holding a queue or references back into the live server.
            batch.shutdown_ticks = Some(
                world
                    .handles
                    .iter()
                    .map(|(&id, handle)| (id, handle.schedule.current))
                    .collect(),
            );
            std::mem::swap(&mut world.regions, &mut batch.world.regions);
            std::mem::swap(&mut world.migration, &mut batch.world.migration);
            batch.world.rate = world.rate;
        }
        batch.global = None;
        let result = std::mem::replace(&mut batch.result, Ok(())).map(|_| batch.stats);
        drop(batch);
        drop(world);
        self.finished = true;
        result
    }
}

impl TickWorld {
    pub(in crate::scheduler) fn runtime_snapshot(&self) -> Option<RuntimeSnapshot> {
        // Don't wait for topology edits or traverse individual region queues.
        let (queue, global) = self.global.as_ref()?;
        let batch = self.batch.try_lock().ok()?;
        let mut snapshot = batch.runtime_snapshot(nanos(self.epoch), global);
        drop(batch);
        // Global tasks have a separate queue lock. Count occupied slots,
        // including repeaters, without nesting the locks.
        snapshot.pending += queue.pending();
        Some(snapshot)
    }
}

impl Batch {
    pub(super) fn runtime_snapshot(&self, now: i64, global: &TickSender) -> RuntimeSnapshot {
        let world = &self.world;
        let elapsed = now - self.tps_start.time_ns;
        let completed = self.stats.global_ticks - self.tps_start.completed;
        RuntimeSnapshot {
            stats: self.stats,
            workers: self.worker_target,
            regions: world.regions.region_ids().len(),
            pending: world.pending_tasks + world.work.pending + world.work.world.len(),
            target_tps: world.rate.tps(),
            global_tps: (elapsed >= 1_000_000_000).then(|| completed as f64 * 1e9 / elapsed as f64),
            global_frozen: global.is_frozen(),
            global_sprinting: global.is_sprinting(),
            stopped: self.stopped,
        }
    }
}

impl Drop for Executor {
    fn drop(&mut self) {
        if !self.finished {
            self.request_stop();
            let _ = self.finish();
        }
    }
}
