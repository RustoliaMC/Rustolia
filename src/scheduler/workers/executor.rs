use super::*;
use crate::tick::Action;
use std::io;
use std::sync::{Arc, TryLockError};
use std::thread::JoinHandle;

/// Owns the worker threads. Retain this on the supervising thread and give
/// producers the cloneable handle. Dropping the executor requests stop and joins.
#[must_use]
pub struct Executor {
    live: Arc<TickWorld>,
    workers: Vec<JoinHandle<()>>,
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
        mut self,
        workers: NonZeroUsize,
        queue_limit: NonZeroUsize,
        region: impl Fn(Tick, &TickWorld, RegionDataMut<'_>) + Send + Sync + 'static,
        global: impl Fn(GlobalTick, &TickWorld) + Send + Sync + 'static,
    ) -> io::Result<Executor> {
        self.drain_work_releases();
        if self.pending_tasks > queue_limit.get() || self.work.pending > queue_limit.get() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "queued tasks exceed executor capacity",
            ));
        }
        self.prepare(None);
        let mut executor = Executor {
            live: Arc::new(TickWorld::new(self, Some(queue_limit))),
            workers: Vec::new(),
        };
        let visitors = Arc::new((region, global));
        for index in 0..workers.get() {
            let live = executor.handle();
            let callbacks = Arc::clone(&visitors);
            let thread = thread::Builder::new()
                .name(format!("rustolia-tick-{index}"))
                .spawn(move || live.worker(&callbacks.0, &callbacks.1))?;
            executor.workers.push(thread);
        }
        Ok(executor)
    }
}

impl TickWorld {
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
            _ if self.workers.iter().any(JoinHandle::is_finished) => {
                Err(io::Error::other("region worker exited unexpectedly"))
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn snapshot(&self) -> Option<RuntimeSnapshot> {
        // Don't wait for topology edits or traverse individual region queues.
        let (queue, global) = self.live.global.as_ref()?;
        let batch = self.live.batch.try_lock().ok()?;
        let world = &batch.world;
        let elapsed = nanos(self.live.epoch) - batch.tps_start.time_ns;
        let completed = batch.stats.global_ticks - batch.tps_start.completed;
        let mut snapshot = RuntimeSnapshot {
            stats: batch.stats,
            workers: self.workers.len(),
            regions: world.regions.region_ids().len(),
            pending: world.pending_tasks + world.work.pending + world.work.world.len(),
            target_tps: world.rate.tps(),
            global_tps: (elapsed >= 1_000_000_000).then(|| completed as f64 * 1e9 / elapsed as f64),
            global_frozen: global.is_frozen(),
            global_sprinting: global.is_sprinting(),
            stopped: batch.stopped,
        };
        drop(batch);
        // Global tasks have a separate queue lock. Count occupied slots,
        // including repeaters, without nesting the locks.
        snapshot.pending += queue.pending();
        Some(snapshot)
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
        for worker in self.workers.drain(..) {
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
        result
    }
}

impl Drop for Executor {
    fn drop(&mut self) {
        if !self.workers.is_empty() {
            self.request_stop();
            let _ = self.finish();
        }
    }
}
