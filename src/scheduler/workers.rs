mod executor;
mod guard;
mod live;
mod overload;
pub(super) mod policy;
mod telemetry;
mod watchdog;

use super::profiler::{TickPhase, TickPhaseTracker};
use super::work::WorldTask;
use super::*;
use crate::global::{GlobalQueue, GlobalTick};
use crate::moonrise_paper::runtime::FoliaWatchdogThread;
use crate::queue::QueueKind;
pub use executor::Executor;
use executor::WorkerPool;
pub use guard::{GuardError, GuardOutcome, TickGuard};
pub use policy::{AffinityTuning, CpuAffinityPlan, SchedulerPolicy, resolve_cpu_affinity};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::Duration;

/// Counters for completed dispatches since the executor was started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuntimeStats {
    pub global_ticks: u64,
    pub region_ticks: u64,
    /// Elapsed global periods, excluding ticks with game elements frozen.
    pub game_time: i64,
}

struct GlobalClock {
    schedule: Schedule,
    state: TickState,
}

enum Job {
    Global(GlobalClock),
    Region(Box<Handle>, Option<ChunkPos>),
    Intermediate(Box<Handle>),
    World(GlobalClock, WorldTask),
}

struct Batch {
    world: Scheduler,
    saving_regions: std::collections::HashSet<RegionId>,
    watchdog_stopped: Arc<AtomicBool>,
    // Kept only for a live host after joining the last worker. No task,
    // queue or callback survives in this map.
    shutdown_ticks: Option<HashMap<RegionId, i64>>,
    shutdown_region: Option<(thread::ThreadId, RegionId)>,
    global: Option<GlobalClock>,
    stats: RuntimeStats,
    worker_target: usize,
    // Published on completion so readers retain the history while a worker owns the clock.
    global_timings: metrics::TickTimes,
    stopped: bool,
    result: thread::Result<()>,
}

impl Batch {
    fn stop(&mut self, result: thread::Result<()>) {
        self.watchdog_stopped.store(true, Ordering::Release);
        self.stopped = true;
        if self.result.is_ok() {
            self.result = result;
        }
    }

    // A global handle being ticked is absent from this choice until release.
    fn earliest(&self, worker: usize) -> Option<(i64, Option<RegionId>)> {
        let region = self
            .world
            .ready
            .next_deadline(worker, self.world.rate.interval_ns())
            .map(|(time, id)| (time, Some(id)));
        let global = self
            .global
            .as_ref()
            .map(|clock| (clock.schedule.next, None));
        region.into_iter().chain(global).min()
    }

    fn next_tick_deadline(&self) -> Option<i64> {
        let region = self.world.ready.first().map(|&(time, _)| time);
        let global = self.global.as_ref().map(|clock| clock.schedule.next);
        region.into_iter().chain(global).min()
    }

    fn claim(&mut self, target: Option<RegionId>) -> Job {
        let Some(id) = target else {
            return Job::Global(self.global.take().unwrap());
        };
        let mut handle = self.claim_region(id);
        if let Some(ticket) = self.world.save_tickets.remove(&id) {
            let _ = ticket.send(());
        }
        if let Some(left) = &mut handle.remaining {
            *left -= 1;
        }
        Job::Region(handle, self.world.regions.center_chunk(id))
    }

    fn claim_region(&mut self, id: RegionId) -> Box<Handle> {
        let world = &mut self.world;
        assert!(world.regions.begin_tick(id).expect("ready region"));
        let handle = world.retire(id);
        world.in_flight.insert(
            id,
            InFlight {
                thread: Some(thread::current().id()),
                deadline: handle.schedule.next,
                entities: Entities::default(),
                players: handle.entities.players,
                timings: handle.timings.clone(),
                queue: handle.queue.clone(),
                tasks: handle.tasks.clone(),
                control: handle.state.sender(),
            },
        );
        handle
    }

    fn intermediate(&mut self) -> Option<Job> {
        if self.global.is_some()
            && let Some(task) = self.world.work.world.pop_front()
        {
            return Some(Job::World(self.global.take().unwrap(), task));
        }
        let id = self.world.work.first()?;
        Some(Job::Intermediate(self.claim_region(id)))
    }
}

/// Keep an idle destination stable while publishing an entity relocation.
pub(crate) struct EntityDestination<'a> {
    world: &'a TickWorld,
    handle: Option<Box<Handle>>,
}

impl Drop for EntityDestination<'_> {
    fn drop(&mut self) {
        let mut batch = self.world.lock();
        batch.world.release(self.handle.take().unwrap(), None);
        drop(batch);
        self.world.changed.notify_all();
    }
}

/// Live submissions and observations for one world. Each topology update
/// finishes before returning. An observed ID may retire before the next call.
pub struct TickWorld {
    batch: Mutex<Batch>,
    pub(crate) entity_counts: OnceLock<Box<dyn Fn() -> HashMap<ChunkPos, usize> + Send + Sync>>,
    pub(crate) phases: Arc<TickPhaseTracker>,
    startup_thread: thread::ThreadId,
    started: AtomicBool,
    watchdog: FoliaWatchdogThread,
    watchdog_ready_at: Mutex<Option<Instant>>,
    watchdog_stopped: Arc<AtomicBool>,
    watchdog_world_name: OnceLock<Arc<str>>,
    policy: SchedulerPolicy,
    run_tasks_buffer_nanos: u64,
    pool: Option<Mutex<WorkerPool>>,
    tick_updates: std::sync::atomic::AtomicU64,
    extended_reports: std::sync::atomic::AtomicBool,
    changed: Condvar,
    pub(super) epoch: Instant,
    live_overloaded_log_millis: AtomicI64,
    queue_limit: usize,
    global: Option<(GlobalQueue, TickSender)>,
}

// Identity only. The address is never dereferenced. The active tick
// borrows this exact world for the lifetime of the guard, including
// callbacks, and unwinding always restores the prior owner.
thread_local! {
    static WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static GLOBAL_OWNER: std::cell::Cell<*const TickWorld> = const { std::cell::Cell::new(std::ptr::null()) };
}

struct GlobalOwner(*const TickWorld);

impl Drop for GlobalOwner {
    fn drop(&mut self) {
        GLOBAL_OWNER.set(self.0);
    }
}

impl TickWorld {
    /// A connection may access another world's destination, but a worker
    /// must never wait synchronously for a different world or region.
    pub(crate) fn is_worker() -> bool {
        WORKER.get()
    }

    /// Whether this thread is currently ticking this world's global region.
    pub fn owns_global(&self) -> bool {
        std::ptr::eq(GLOBAL_OWNER.get(), self)
    }

    fn new(world: Scheduler, limit: Option<NonZeroUsize>) -> Self {
        let start = nanos(world.epoch);
        let mut global_timings = metrics::TickTimes::default();
        global_timings.extend_window();
        let clock = limit.map(|_| GlobalClock {
            schedule: Schedule::new(start, world.rate),
            state: TickState::default(),
        });
        let queue_limit = limit.map_or(usize::MAX, NonZeroUsize::get);
        let watchdog_stopped = Arc::new(AtomicBool::new(false));
        Self {
            phases: Arc::default(),
            entity_counts: OnceLock::new(),
            startup_thread: thread::current().id(),
            started: AtomicBool::new(false),
            epoch: world.epoch,
            policy: SchedulerPolicy::Edf,
            run_tasks_buffer_nanos: 0,
            pool: None,
            live_overloaded_log_millis: AtomicI64::new(world.overloaded_log_millis),
            changed: Condvar::new(),
            queue_limit,
            global: clock
                .as_ref()
                .map(|c| (GlobalQueue::new(queue_limit), c.state.sender())),
            tick_updates: std::sync::atomic::AtomicU64::new(0),
            extended_reports: std::sync::atomic::AtomicBool::new(false),
            watchdog: FoliaWatchdogThread::default(),
            watchdog_ready_at: Mutex::new(Some(Instant::now())),
            watchdog_stopped: watchdog_stopped.clone(),
            watchdog_world_name: OnceLock::new(),
            batch: Mutex::new(Batch {
                world,
                saving_regions: Default::default(),
                watchdog_stopped,
                shutdown_ticks: None,
                shutdown_region: None,
                global: clock,
                stats: RuntimeStats::default(),
                worker_target: 0,
                global_timings,
                stopped: false,
                result: Ok(()),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Batch> {
        self.batch.lock().unwrap()
    }

    /// Wait without polling. All workers reconsider their deadline after a
    /// topology change, a stop request or the return of an in-flight handle.
    fn take(&self, worker: usize, retiring: &AtomicBool) -> Option<(Job, TickRate)> {
        let mut batch = self.lock();
        while !batch.stopped && !retiring.load(Ordering::Acquire) {
            let next = batch.earliest(worker);
            let now = nanos(self.epoch);
            if let Some((deadline, mut target)) = next
                && deadline <= now
            {
                if target.is_some() && self.policy != SchedulerPolicy::Edf {
                    let interval = batch.world.rate.interval_ns();
                    let (region_deadline, id) =
                        batch.world.ready.select(worker, now, interval).unwrap();
                    target = if batch
                        .global
                        .as_ref()
                        .is_some_and(|clock| clock.schedule.next <= region_deadline)
                    {
                        None
                    } else {
                        Some(id)
                    };
                }
                return Some((batch.claim(target), batch.world.rate));
            }
            // A foreign lane's steal time is a wake-up deadline only. Its
            // owner may still start the tick at the original deadline.
            let next_deadline = match self.policy {
                SchedulerPolicy::Affinity => batch.next_tick_deadline(),
                _ => next.map(|(deadline, _)| deadline),
            };
            let rate = batch.world.rate;
            if self.can_run_intermediate(next_deadline, now, rate)
                && let Some(work) = batch.intermediate()
            {
                return Some((work, batch.world.rate));
            }
            let Some((deadline, _)) = next else {
                if self.global.is_none() && batch.world.in_flight.is_empty() {
                    break;
                }
                batch = self.changed.wait(batch).unwrap();
                continue;
            };
            let wait = deadline.saturating_sub(now);
            batch = self
                .changed
                .wait_timeout(batch, Duration::from_nanos(wait as u64))
                .unwrap()
                .0;
        }
        None
    }

    pub(super) fn run_world_task(&self) -> bool {
        let task = self.lock().world.work.world.pop_front();
        if let Some(task) = task {
            task();
            return true;
        }
        false
    }

    fn region_tick(
        &self,
        mut handle: Box<Handle>,
        center: Option<ChunkPos>,
        rate: TickRate,
        visit: &(impl Fn(Tick, &Self, RegionDataMut<'_>) + ?Sized),
    ) {
        let mut results = TickResults::default();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _tick = crate::canvas_runtime::util::TickGuard::enter().expect("region tick scope");
            let region = handle.data.owner();
            TickGuard::ensure_region(self, region, "Cannot run region tick off its owner")
                .unwrap_or_else(|error| panic!("{error}"));
            let _watchdog = self.track_region_tick(region, center);
            if self
                .extended_reports
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                handle.timings.lock().unwrap().extend_window();
            }
            let visit = |tick: Tick, data: RegionDataMut<'_>| {
                if tick.start.broadcast {
                    self.request_tick_update();
                }
                visit(tick, self, data)
            };
            let threshold = self.live_overloaded_log_millis.load(Ordering::Relaxed);
            handle.tick(self, rate, threshold, visit, &mut results);
        }));
        let mut batch = self.lock();
        // Even a failed tick must return its claim and completed task holds.
        batch.world.release(handle, Some(results));
        if result.is_err() {
            batch.stop(result);
        } else {
            batch.stats.region_ticks += 1;
        }
    }

    fn global_tick(
        &self,
        mut clock: GlobalClock,
        rate: TickRate,
        visit: &(impl Fn(GlobalTick, &Self) + ?Sized),
    ) {
        let watchdog = self.track_global_tick();
        let start = nanos(self.epoch);
        let control = clock.schedule.begin(
            &mut clock.state,
            start,
            rate,
            self.live_overloaded_log_millis.load(Ordering::Relaxed),
        );
        if let Some(missed) = control.overload_ns {
            self.warn_overload(None, missed);
        }
        if control.broadcast {
            self.request_tick_update();
        }
        let tick = GlobalTick {
            number: clock.schedule.current,
            runs_game_elements: clock.state.runs_game_elements(),
            sprinting: clock.state.is_sprinting(),
            start: control,
        };
        let _tick = crate::canvas_runtime::util::TickGuard::enter().expect("global tick scope");
        let _owner = GlobalOwner(GLOBAL_OWNER.replace(std::ptr::from_ref(self)));
        TickGuard::ensure_global_or_startup(self, "Cannot run global tick off its owner")
            .unwrap_or_else(|error| panic!("{error}"));
        let phase_tick = self.phases.begin_tick();
        let tasks_start = nanos(self.epoch);
        self.global.as_ref().unwrap().0.run_due(tick);
        visit(tick, self);
        let end = nanos(self.epoch);
        self.phases
            .record_phase(TickPhase::GlobalTasks, (end - tasks_start) as u64);
        phase_tick.finish((end - start) as u64);
        let periods = clock.schedule.advance(start, end, control.interval_ns);
        clock.state.tick_end(end);
        drop(watchdog);
        let mut batch = self.lock();
        if tick.runs_game_elements {
            batch.stats.game_time = batch.stats.game_time.wrapping_add(periods);
        }
        batch.stats.global_ticks += 1;
        batch.global_timings.begin(start, tick.number);
        batch.global_timings.finish(end);
        batch.global = Some(clock);
    }

    fn worker(
        &self,
        worker: usize,
        retiring: &AtomicBool,
        region: &(impl Fn(Tick, &Self, RegionDataMut<'_>) + ?Sized),
        global: &(impl Fn(GlobalTick, &Self) + ?Sized),
    ) {
        WORKER.set(true);
        let result = catch_unwind(AssertUnwindSafe(|| {
            while let Some((job, rate)) = self.take(worker, retiring) {
                match job {
                    Job::Intermediate(handle) => self.intermediate(handle),
                    Job::World(clock, task) => {
                        let watchdog = self.track_global_tick();
                        task();
                        drop(watchdog);
                        self.lock().global = Some(clock);
                    }
                    Job::Global(clock) => self.global_tick(clock, rate, global),
                    Job::Region(handle, center) => self.region_tick(handle, center, rate, region),
                }
                self.changed.notify_all();
            }
        }));
        WORKER.set(false);
        // A failing global visitor or topology invariant must wake sleepers,
        // including workers waiting for a handle that cannot be returned.
        if result.is_err() {
            self.batch
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .stop(result);
            self.changed.notify_all();
        }
    }

    pub(super) fn run(
        world: &mut Scheduler,
        workers: NonZeroUsize,
        visit: impl Fn(Tick, &Self, RegionDataMut<'_>) + Sync,
    ) -> thread::Result<()> {
        let pool = Self::new(std::mem::take(world), None);
        pool.lock().worker_target = workers.get();
        pool.started.store(true, Ordering::Release);
        let retiring = AtomicBool::new(false);
        thread::scope(|scope| {
            for index in 0..workers.get() {
                let (pool, retiring, visit) = (&pool, &retiring, &visit);
                if let Err(error) = thread::Builder::new()
                    .name(format!("Folia Region Scheduler Thread #{}", index + 1))
                    .spawn_scoped(scope, move || {
                        pool.worker(index, retiring, visit, &|_, _| unreachable!())
                    })
                {
                    pool.lock().stop(Err(Box::new(error)));
                    pool.changed.notify_all();
                    break;
                }
            }
        });
        let batch = pool.batch.into_inner().unwrap_or_else(|e| e.into_inner());
        *world = batch.world;
        batch.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_deadlines_select_a_single_owner_even_when_periods_are_missed() {
        let mut world = Scheduler::default();
        let west = world.load(ChunkPos::new(0, 0)).unwrap();
        let east = world.load(ChunkPos::new(96, 0)).unwrap();
        world.handles.get_mut(&west).unwrap().schedule.next = 50;
        world.handles.get_mut(&east).unwrap().schedule.next = 80;
        world.prepare(None);
        let pool = TickWorld::new(world, Some(NonZeroUsize::MIN));
        let mut batch = pool.lock();
        batch.global.as_mut().unwrap().schedule = Schedule {
            current: 0,
            last_period: 0,
            next: 50,
        };
        // Equal timestamps use a stable global-first tie break. Even a late
        // global owner cannot claim a second tick while the first is in flight.
        assert_eq!(batch.earliest(0), Some((50, None)));
        let Job::Global(mut clock) = batch.claim(None) else {
            unreachable!()
        };
        assert_eq!(batch.earliest(0), Some((50, Some(west))));
        let _west = batch.claim(Some(west));
        assert_eq!(batch.earliest(0), Some((80, Some(east))));
        let _east = batch.claim(Some(east));
        assert_eq!(batch.earliest(0), None);
        let rate = TickRate::from_config(20_000_000.0).unwrap();
        let control = clock.schedule.begin(
            &mut clock.state,
            174,
            rate,
            pool.overloaded_log_millis() as i64,
        );
        assert_eq!(clock.schedule.advance(174, 176, control.interval_ns), 3);
        assert_eq!(clock.schedule.current, 1);
        batch.global = Some(clock);
        assert_eq!(batch.earliest(0), Some((200, None)));
    }
}
