use super::*;
use crate::canvas_runtime::spark::plugin::TpsWindow;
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
    cpu: Option<i32>,
}

pub(super) struct WorkerPool {
    host: Weak<TickWorld>,
    visitors: Weak<Visitors>,
    affinity: AffinityTuning,
    available_cpus: usize,
    pub(super) active: Vec<Worker>,
    retiring: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    fn retire_from(&mut self, target: usize) {
        for worker in self.active.drain(target..) {
            worker.retiring.store(true, Ordering::Release);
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

#[cfg(target_os = "linux")]
fn pin_current_worker(cpu: i32) -> io::Result<()> {
    // Read the worker TID before spawning taskset, where /proc/thread-self
    // would otherwise resolve to the helper itself.
    let thread = std::fs::read_link("/proc/thread-self")?;
    let tid = thread
        .file_name()
        .ok_or_else(|| io::Error::other("missing worker thread ID"))?;
    let result = std::process::Command::new("taskset")
        .args(["-pc", &cpu.to_string()])
        .arg(tid)
        .output()?;
    if result.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            String::from_utf8_lossy(&result.stderr).trim().to_owned(),
        ))
    }
}

pub(crate) struct RuntimeSnapshot {
    pub stats: RuntimeStats,
    pub workers: usize,
    pub regions: usize,
    pub pending: usize,
    pub target_tps: f32,
    pub global_tps: Option<f64>,
    pub global_mspt: Option<f64>,
    pub global_util: Option<f64>,
    pub global_report_5s: Option<RegionMetrics>,
    pub global_report_15s: Option<RegionMetrics>,
    pub global_report_1m: Option<RegionMetrics>,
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

    /// Planned CPU for each active worker slot in slot order.
    pub fn worker_cpu_assignments(&self) -> Vec<Option<i32>> {
        self.pool.as_ref().map_or_else(Vec::new, |pool| {
            pool.lock()
                .unwrap()
                .active
                .iter()
                .map(|worker| worker.cpu)
                .collect()
        })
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
        let enable = self.policy == SchedulerPolicy::Affinity && pool.affinity.enable_cpu_affinity;
        if target > previous {
            let plan = resolve_cpu_affinity(
                enable,
                cfg!(target_os = "linux"),
                &pool.affinity.cpu_affinity,
                pool.available_cpus,
                target,
            )?;
            for warning in plan.warnings {
                eprintln!("{warning}");
            }
            for (index, cpu) in plan.assignments.into_iter().enumerate().skip(previous) {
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
                    .spawn(move || {
                        #[cfg(target_os = "linux")]
                        if let Some(cpu) = cpu
                            && let Err(error) = pin_current_worker(cpu)
                        {
                            eprintln!("Unable to bind tick worker {index} to CPU {cpu}: {error}");
                        }
                        live.worker(index, &flag, &*callbacks.region, &*callbacks.global);
                    }) {
                    Ok(thread) => pool.active.push(Worker {
                        retiring,
                        thread,
                        cpu,
                    }),
                    Err(error) => {
                        pool.retire_from(previous);
                        self.changed.notify_all();
                        return Err(error);
                    }
                }
            }
        }
        if target < previous {
            pool.retire_from(target);
        }
        if previous != target {
            batch
                .world
                .ready
                .configure(self.policy, target, pool.affinity.steal_threshold_nanos);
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
        world: Scheduler,
        workers: NonZeroUsize,
        queue_limit: NonZeroUsize,
        policy: impl Into<SchedulerPolicy>,
        region: impl Fn(Tick, &TickWorld, RegionDataMut<'_>) + Send + Sync + 'static,
        global: impl Fn(GlobalTick, &TickWorld) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::start_with_tuning(
            world,
            workers,
            queue_limit,
            policy,
            AffinityTuning::default(),
            region,
            global,
        )
    }

    pub fn start_with_tuning(
        mut world: Scheduler,
        workers: NonZeroUsize,
        queue_limit: NonZeroUsize,
        policy: impl Into<SchedulerPolicy>,
        affinity: AffinityTuning,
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
            live.run_tasks_buffer_nanos = affinity.run_tasks_buffer_nanos;
            live.pool = Some(Mutex::new(WorkerPool {
                host: host.clone(),
                visitors: Arc::downgrade(&visitors),
                affinity,
                available_cpus: thread::available_parallelism().map_or(1, NonZeroUsize::get),
                active: Vec::new(),
                retiring: Vec::new(),
            }));
            live
        });
        let executor = Self {
            live,
            finished: false,
        };
        TickGuard::ensure_global_or_startup(
            &executor.live,
            "Cannot start regions off startup thread",
        )
        .map_err(io::Error::other)?;
        executor.live.started.store(true, Ordering::Release);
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

    pub(crate) fn poll_watchdog(
        &self,
        now: Instant,
    ) -> Vec<crate::moonrise_paper::runtime::WatchdogReport> {
        self.live.poll_watchdog(now)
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
    pub(super) fn can_run_intermediate(
        &self,
        deadline: Option<i64>,
        now: i64,
        rate: TickRate,
    ) -> bool {
        let buffer = match self.policy {
            SchedulerPolicy::Affinity => self
                .run_tasks_buffer_nanos
                .min(policy::affinity_grace(rate.interval_ns())),
            _ => 0,
        };
        deadline.is_none_or(|deadline| deadline > now && deadline.abs_diff(now) > buffer)
    }

    pub(super) fn intermediate(&self, mut handle: Box<Handle>) {
        let deadline = handle.schedule.next;
        let mut start = None;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let id = handle.data.owner();
            let center = {
                let batch = self.lock();
                let now = nanos(self.epoch);
                let next = batch
                    .next_tick_deadline()
                    .map_or(deadline, |other| other.min(deadline));
                if !self.can_run_intermediate(Some(next), now, batch.world.rate) {
                    return;
                }
                start = Some(now);
                batch.world.regions.center_chunk(id)
            };
            let _watchdog = self.track_region_tick(id, center);
            let mut scope = QueueScope {
                live: self,
                data: &mut handle.data,
            };
            handle
                .queue
                .execute_scoped(QueueKind::Tick, Some(&mut scope));
            // A callback may consume the remaining slack or add an earlier tick.
            let world_task = {
                let mut batch = self.lock();
                let next = batch
                    .next_tick_deadline()
                    .map_or(deadline, |other| other.min(deadline));
                if !self.can_run_intermediate(Some(next), nanos(self.epoch), batch.world.rate) {
                    return;
                }
                batch.world.work.world.pop_front()
            };
            if let Some(task) = world_task {
                task();
            } else {
                handle
                    .queue
                    .execute_scoped(QueueKind::Chunk, Some(&mut scope));
            }
        }));
        if let Some(start) = start {
            handle.timings.lock().unwrap().intermediate_ns += nanos(self.epoch) - start;
        }
        let mut batch = self.lock();
        batch.world.release(handle, None);
        if result.is_err() {
            batch.stop(result);
        }
    }

    /// Return the completed global ticks for one of the five history windows.
    pub fn global_report(&self, window: TpsWindow) -> Option<RegionMetrics> {
        let (_, control) = self.global.as_ref()?;
        let batch = self.batch.try_lock().ok()?;
        batch.global_report(nanos(self.epoch), control.is_sprinting(), window)
    }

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
    fn global_report(&self, now: i64, sprinting: bool, window: TpsWindow) -> Option<RegionMetrics> {
        let rate = self.world.rate;
        // Global samples are published only after the tick completes, even
        // while the clock is claimed by a worker.
        let mut report =
            self.global_timings
                .window_report(now, rate, 0, sprinting, window.nanos())?;
        report.tps = report.tps.min(f64::from(rate.tps()));
        Some(report)
    }

    pub(super) fn runtime_snapshot(&self, now: i64, global: &TickSender) -> RuntimeSnapshot {
        let world = &self.world;
        let sprinting = global.is_sprinting();
        let report = |window| self.global_report(now, sprinting, window);
        let global_report_5s = report(TpsWindow::FiveSeconds);
        RuntimeSnapshot {
            stats: self.stats,
            workers: self.worker_target,
            regions: world.regions.region_ids().len(),
            pending: world.pending_tasks + world.work.pending + world.work.world.len(),
            target_tps: world.rate.tps(),
            global_tps: global_report_5s.map(|report| report.tps),
            global_mspt: global_report_5s.map(|report| report.mspt),
            global_util: global_report_5s.map(|report| report.utilisation),
            global_report_5s,
            global_report_15s: report(TpsWindow::TenSeconds),
            global_report_1m: report(TpsWindow::OneMinute),
            global_frozen: global.is_frozen(),
            global_sprinting: sprinting,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::Priority;

    #[test]
    fn global_tps_reports_exact_20_during_idle_sleep_gap() {
        let live = TickWorld::new(Scheduler::default(), Some(NonZeroUsize::MIN));
        let control = &live.global.as_ref().unwrap().1;
        let mut batch = live.lock();
        assert!(batch.runtime_snapshot(0, control).global_tps.is_none());
        const INTERVAL: i64 = 50_000_000;
        const COST: i64 = 120_000;
        for tick in 1..=200 {
            let start = tick * INTERVAL;
            batch.global_timings.begin(start, tick);
            batch.global_timings.finish(start + COST);
            batch.stats.global_ticks += 1;
        }
        let end = 200 * INTERVAL + COST;
        let snapshot = batch.runtime_snapshot(end + 35_000_000, control);
        assert!((snapshot.global_tps.unwrap() - 20.0).abs() < 0.01);
        assert_eq!(snapshot.global_mspt, Some(0.12));
        assert_eq!(snapshot.global_util, Some(0.0024));
        assert_eq!(snapshot.global_report_5s.unwrap().tick, 200);
        assert_eq!(snapshot.global_report_15s.unwrap().tps, 20.0);
        assert_eq!(snapshot.global_report_1m.unwrap().tps, 20.0);
        drop(batch);
        for window in [TpsWindow::FiveMinutes, TpsWindow::FifteenMinutes] {
            assert_eq!(live.global_report(window).unwrap().tps, 20.0);
        }
    }

    #[test]
    fn affinity_buffer_is_rechecked_between_intermediate_callbacks() {
        let mut world = Scheduler::default();
        let chunk = ChunkPos::new(0, 0);
        let id = world.load(chunk).unwrap();
        world.handles.get_mut(&id).unwrap().schedule.next = i64::MAX;
        world.prepare(None);
        let live = Arc::new({
            let mut live = TickWorld::new(world, Some(NonZeroUsize::new(4).unwrap()));
            live.policy = SchedulerPolicy::Affinity;
            live.run_tasks_buffer_nanos = 80_000;
            live
        });
        live.lock().global.as_mut().unwrap().schedule.next = i64::MAX;
        let rate = TickRate::default();
        assert!(live.can_run_intermediate(Some(120_001), 40_000, rate));
        assert!(!live.can_run_intermediate(Some(120_000), 40_000, rate));
        assert!(!live.can_run_intermediate(Some(119_999), 40_000, rate));

        let (send, receive) = std::sync::mpsc::channel();
        let weak = Arc::downgrade(&live);
        let tick_send = send.clone();
        live.queue_task(chunk, QueueKind::Tick, Priority::Normal, move || {
            let live = weak.upgrade().unwrap();
            live.lock().global.as_mut().unwrap().schedule.next = nanos(live.epoch);
            tick_send.send(QueueKind::Tick).unwrap();
        })
        .unwrap();
        live.queue_task(chunk, QueueKind::Chunk, Priority::Normal, move || {
            send.send(QueueKind::Chunk).unwrap();
        })
        .unwrap();

        let handle = live.lock().claim_region(id);
        live.intermediate(handle);
        assert_eq!(receive.try_recv(), Ok(QueueKind::Tick));
        assert_eq!(
            receive.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        );

        live.lock().global.as_mut().unwrap().schedule.next = i64::MAX;
        let handle = live.lock().claim_region(id);
        live.intermediate(handle);
        assert_eq!(receive.try_recv(), Ok(QueueKind::Chunk));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn affinity_executor_records_worker_cpu_and_rejects_insufficient_cores() {
        let affinity = AffinityTuning {
            cpu_affinity: vec![0, -1, 0],
            enable_cpu_affinity: true,
            ..AffinityTuning::default()
        };
        let start = |workers| {
            Executor::start_with_tuning(
                Scheduler::default(),
                NonZeroUsize::new(workers).unwrap(),
                NonZeroUsize::MIN,
                SchedulerPolicy::Affinity,
                affinity.clone(),
                |_, _, _| {},
                |_, _| {},
            )
        };
        let Err(error) = start(2) else {
            panic!("startup accepted more workers than valid CPUs");
        };
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);

        let executor = start(1).unwrap();
        assert_eq!(executor.handle().worker_cpu_assignments(), [Some(0)]);
        assert_eq!(
            executor
                .resize(NonZeroUsize::new(2).unwrap())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(executor.handle().worker_cpu_assignments(), [Some(0)]);
        executor.shutdown().unwrap();
    }
}
