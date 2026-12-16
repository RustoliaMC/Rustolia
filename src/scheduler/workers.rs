mod executor;
mod live;
mod overload;
pub(super) mod policy;
mod telemetry;

use super::work::WorldTask;
use super::*;
use crate::global::{GlobalQueue, GlobalTick};
use crate::queue::QueueKind;
pub use executor::Executor;
use executor::WorkerPool;
pub use policy::SchedulerPolicy;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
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

#[derive(Clone, Copy)]
struct TickSample {
    time_ns: i64,
    completed: u64,
}

enum Job {
    Global(GlobalClock),
    Region(Box<Handle>),
    Intermediate(Box<Handle>),
    World(GlobalClock, WorldTask),
}

struct Batch {
    world: Scheduler,
    // Kept only for a live host after joining the last worker. No task,
    // queue or callback survives in this map.
    shutdown_ticks: Option<HashMap<RegionId, i64>>,
    shutdown_region: Option<(thread::ThreadId, RegionId)>,
    global: Option<GlobalClock>,
    stats: RuntimeStats,
    worker_target: usize,
    tps_start: TickSample,
    tps_next: TickSample,
    stopped: bool,
    result: thread::Result<()>,
}

impl Batch {
    fn stop(&mut self, result: thread::Result<()>) {
        self.stopped = true;
        if self.result.is_ok() {
            self.result = result;
        }
    }

    // A global handle being ticked is absent from this choice until release.
    fn earliest(&self) -> Option<(i64, Option<RegionId>)> {
        let region = self.world.ready.first().map(|&(time, id)| (time, Some(id)));
        let global = self
            .global
            .as_ref()
            .map(|clock| (clock.schedule.next, None));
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
        Job::Region(handle)
    }

    fn claim_region(&mut self, id: RegionId) -> Box<Handle> {
        let world = &mut self.world;
        assert!(world.regions.begin_tick(id).expect("ready region"));
        let handle = world.retire(id);
        world.in_flight.insert(
            id,
            InFlight {
                thread: thread::current().id(),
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

/// Live submissions and observations for one world. Each topology update
/// finishes before returning. An observed ID may retire before the next call.
pub struct TickWorld {
    batch: Mutex<Batch>,
    policy: SchedulerPolicy,
    pool: Option<Mutex<WorkerPool>>,
    tick_updates: std::sync::atomic::AtomicU64,
    extended_reports: std::sync::atomic::AtomicBool,
    changed: Condvar,
    pub(super) epoch: Instant,
    pub(super) overloaded_log_millis: i64,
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
        let start = TickSample {
            time_ns: nanos(world.epoch),
            completed: 0,
        };
        let clock = limit.map(|_| GlobalClock {
            schedule: Schedule::new(start.time_ns, world.rate),
            state: TickState::default(),
        });
        let queue_limit = limit.map_or(usize::MAX, NonZeroUsize::get);
        Self {
            epoch: world.epoch,
            policy: SchedulerPolicy::Edf,
            pool: None,
            overloaded_log_millis: world.overloaded_log_millis,
            live_overloaded_log_millis: AtomicI64::new(world.overloaded_log_millis),
            changed: Condvar::new(),
            queue_limit,
            global: clock
                .as_ref()
                .map(|c| (GlobalQueue::new(queue_limit), c.state.sender())),
            tick_updates: std::sync::atomic::AtomicU64::new(0),
            extended_reports: std::sync::atomic::AtomicBool::new(false),
            batch: Mutex::new(Batch {
                world,
                shutdown_ticks: None,
                shutdown_region: None,
                global: clock,
                stats: RuntimeStats::default(),
                worker_target: 0,
                tps_start: start,
                tps_next: start,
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
        while !batch.stopped && !retiring.load(Ordering::Relaxed) {
            let next = batch.earliest();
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
            if let Some(work) = batch.intermediate() {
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

    fn intermediate(&self, mut handle: Box<Handle>) {
        let start = nanos(self.epoch);
        // TickRegions.runRegionTasks alternates the two queues. Release the
        // claim after one pair so the next due deadline always wins.
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut scope = QueueScope {
                live: self,
                data: &mut handle.data,
            };
            handle
                .queue
                .execute_scoped(QueueKind::Tick, Some(&mut scope));
            if !self.run_world_task() {
                handle
                    .queue
                    .execute_scoped(QueueKind::Chunk, Some(&mut scope));
            }
        }));
        let elapsed = nanos(self.epoch) - start;
        handle.timings.lock().unwrap().intermediate_ns += elapsed;
        let mut batch = self.lock();
        batch.world.release(handle, None);
        if result.is_err() {
            batch.stop(result);
        }
    }

    fn region_tick(
        &self,
        mut handle: Box<Handle>,
        rate: TickRate,
        visit: &(impl Fn(Tick, &Self, RegionDataMut<'_>) + ?Sized),
    ) {
        let mut results = TickResults::default();
        let result = catch_unwind(AssertUnwindSafe(|| {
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
            if threshold == self.overloaded_log_millis {
                handle.tick(self, rate, visit, &mut results);
            } else {
                handle.tick_with_live_threshold(self, rate, threshold, visit, &mut results);
            }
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
        let _owner = GlobalOwner(GLOBAL_OWNER.replace(std::ptr::from_ref(self)));
        self.global.as_ref().unwrap().0.run_due(tick);
        visit(tick, self);
        let end = nanos(self.epoch);
        let periods = clock.schedule.advance(start, end, control.interval_ns);
        clock.state.tick_end(end);
        let mut batch = self.lock();
        if tick.runs_game_elements {
            batch.stats.game_time = batch.stats.game_time.wrapping_add(periods);
        }
        batch.stats.global_ticks += 1;
        // Two alternating baselines keep roughly 5–10 seconds of history
        // without storing individual ticks or reading another clock.
        if end - batch.tps_next.time_ns >= 5_000_000_000 {
            batch.tps_start = batch.tps_next;
            batch.tps_next = TickSample {
                time_ns: end,
                completed: batch.stats.global_ticks,
            };
        }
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
                        task();
                        self.lock().global = Some(clock);
                    }
                    Job::Global(clock) => self.global_tick(clock, rate, global),
                    Job::Region(handle) => self.region_tick(handle, rate, region),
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
        let retiring = AtomicBool::new(false);
        thread::scope(|scope| {
            for index in 0..workers.get() {
                let (pool, retiring, visit) = (&pool, &retiring, &visit);
                if let Err(error) = thread::Builder::new().spawn_scoped(scope, move || {
                    pool.worker(index, retiring, visit, &|_, _| unreachable!())
                }) {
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
        assert_eq!(batch.earliest(), Some((50, None)));
        let Job::Global(mut clock) = batch.claim(None) else {
            unreachable!()
        };
        assert_eq!(batch.earliest(), Some((50, Some(west))));
        let _west = batch.claim(Some(west));
        assert_eq!(batch.earliest(), Some((80, Some(east))));
        let _east = batch.claim(Some(east));
        assert_eq!(batch.earliest(), None);
        let rate = TickRate::from_config(20_000_000.0).unwrap();
        let control = clock
            .schedule
            .begin(&mut clock.state, 174, rate, pool.overloaded_log_millis);
        assert_eq!(clock.schedule.advance(174, 176, control.interval_ns), 3);
        assert_eq!(clock.schedule.current, 1);
        batch.global = Some(clock);
        assert_eq!(batch.earliest(), Some((200, None)));
    }
}
