//! A single world's independently scheduled regions. Workers take exclusive
//! ownership of their handles for the duration of each tick. Topology changes
//! and submissions are serialized. Tick and task visitors run unlocked. Region
//! data migration runs under the topology lock.

mod chunks;
mod migration;
pub use chunks::ChunkState;
pub use migration::RegionMigration;
mod entities;
mod loads;
mod metrics;
pub mod moonrise;
pub mod profiler;
pub(crate) mod trace;
mod work;
pub use loads::ChunkTarget;
mod workers;
use crate::entity::{EntityAction, EntityId};
use crate::holder::HolderManager;
use crate::queue::{QueueScope, RegionQueue};
use entities::Entities;
pub use metrics::RegionMetrics;
pub(crate) use metrics::RegionSamples;
use metrics::Timings;
use work::Work;
use workers::policy::ReadyQueue;
pub use workers::{
    AffinityTuning, CpuAffinityPlan, Executor, GuardError, GuardOutcome, RuntimeStats,
    SchedulerPolicy, TickGuard, TickWorld, resolve_cpu_affinity,
};

use crate::data::{RegionData, RegionDataMut};
use crate::region::{ChunkPos, RegionChange, RegionError, RegionId, RegionState, Regionizer};
use crate::task::{ScheduledTask, TaskHandle, TaskQueue};
use crate::tick::{DEFAULT_OVERLOADED_LOG_MILLIS, TickRate, TickSender, TickStart, TickState};
use crate::ticket::TicketManager;
use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroUsize;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct Tick {
    /// Time between the scheduled start and dispatch, clamped to zero.
    pub lateness_ns: i64,
    pub region: RegionId,
    pub number: i64,
    pub runs_game_elements: bool,
    pub sprinting: bool,
    pub start: TickStart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    InvalidDelay,
    InvalidPeriod,
    QueueFull,
    Stopped,
}

impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDelay => f.write_str("delay must be positive"),
            Self::InvalidPeriod => f.write_str("period must be positive"),
            Self::QueueFull => f.write_str("task queue is full"),
            Self::Stopped => f.write_str("executor has stopped"),
        }
    }
}

impl std::error::Error for ScheduleError {}

pub(crate) fn validate_timing(delay: i64, period: Option<i64>) -> Result<(), ScheduleError> {
    if delay <= 0 {
        return Err(ScheduleError::InvalidDelay);
    }
    if period.is_some_and(|p| p <= 0) {
        return Err(ScheduleError::InvalidPeriod);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Schedule {
    current: i64,
    last_period: i64,
    next: i64,
}

impl Schedule {
    fn new(now: i64, rate: TickRate) -> Self {
        Self {
            current: 0,
            last_period: now,
            next: now.saturating_add(rate.interval_ns()),
        }
    }

    fn begin(
        &mut self,
        state: &mut TickState,
        now: i64,
        rate: TickRate,
        overloaded_log_millis: i64,
    ) -> TickStart {
        let control = state.tick_start(self.current, now, rate, overloaded_log_millis);
        self.current = self.current.wrapping_add(1);
        control
    }

    // TickRegionScheduler.RegionScheduleHandle.runTick and Leafpile Schedule.
    // A slow tick advances the deadline past missed periods, but counts once.
    fn advance(&mut self, start: i64, end: i64, interval: i64) -> i64 {
        let periods = (start.saturating_sub(self.last_period) / interval).max(1);
        self.last_period = self
            .last_period
            .saturating_add(periods.saturating_mul(interval));
        self.next = end.max(self.last_period.saturating_add(interval));
        periods
    }
}

#[derive(Default)]
struct TickResults {
    released: Vec<ChunkPos>,
    entities: Vec<(EntityId, EntityAction)>,
}

struct Handle {
    queue: RegionQueue,
    work_order: Option<u64>,
    entities: Entities,
    timings: Timings,
    next_bar: i64,
    schedule: Schedule,
    state: TickState,
    tasks: TaskQueue,
    data: RegionData,
    remaining: Option<u32>,
}

impl Handle {
    fn new(id: RegionId, now: i64, rate: TickRate, remaining: Option<u32>) -> Self {
        Self {
            schedule: Schedule::new(now, rate),
            data: RegionData::new(id),
            queue: RegionQueue::default(),
            work_order: None,
            entities: Entities::default(),
            timings: Timings::default(),
            next_bar: 0,
            state: TickState::default(),
            tasks: TaskQueue::default(),
            remaining,
        }
    }

    fn merge(&mut self, source: Self, rate: TickRate) {
        let offset = self.schedule.current.wrapping_sub(source.schedule.current);
        self.tasks.merge(source.tasks);
        source.entities.clear_samples();
        self.entities.merge(source.entities);
        self.queue.merge(source.queue);
        self.data.merge(source.data, offset);
        // A newly created transient region has never had an initial start.
        if source.schedule.next != 0 {
            let time = &mut self.schedule;
            time.next = time.next.max(source.schedule.next);
            time.last_period = time.next - rate.interval_ns();
        }
    }

    fn tick(
        &mut self,
        live: &TickWorld,
        rate: TickRate,
        threshold: i64,
        visit: impl Fn(Tick, RegionDataMut<'_>),
        results: &mut TickResults,
    ) {
        let start = nanos(live.epoch);
        trace::start();
        let phases = live.tick_phase_tracker();
        let phase_tick = phases.begin_tick();
        let control = self.schedule.begin(&mut self.state, start, rate, threshold);
        if let Some(missed) = control.overload_ns {
            live.warn_overload(Some(self.data.owner()), missed);
        }
        self.timings
            .lock()
            .unwrap()
            .begin(start, self.schedule.current);
        let tick = Tick {
            lateness_ns: start.saturating_sub(self.schedule.next).max(0),
            region: self.data.owner(),
            number: self.schedule.current,
            runs_game_elements: self.state.runs_game_elements(),
            sprinting: self.state.is_sprinting(),
            start: control,
        };
        // MinecraftServer.tickServer runs these phases even when frozen.
        let tasks_start = nanos(live.epoch);
        self.queue.drain_scoped(
            Some(&mut QueueScope {
                live,
                data: &mut self.data,
            }),
            || live.run_world_task(),
        );
        crate::scheduler::trace::mark("sched_queue");
        results.released = self.tasks.run_due(tick);
        crate::scheduler::trace::mark("sched_tasks");
        let players_ns = self.entities.tick(tick, results);
        crate::scheduler::trace::mark("sched_entities");
        let now = nanos(live.epoch);
        phases.record_phase(profiler::TickPhase::Players, players_ns);
        phases.record_phase(
            profiler::TickPhase::Tasks,
            ((now - tasks_start) as u64).saturating_sub(players_ns),
        );
        let requested = now >= self.next_bar && self.entities.subscribed();
        self.sample_bars(now, rate, requested);
        visit(tick, self.data.view());
        let end = nanos(live.epoch);
        self.schedule.advance(start, end, control.interval_ns);
        self.state.tick_end(end);
        self.timings.lock().unwrap().finish(end);
        phase_tick.finish_region((end - start) as u64);
        trace::finish(tick, end - start);
    }
}

fn nanos(epoch: Instant) -> i64 {
    epoch.elapsed().as_nanos() as i64
}

struct InFlight {
    deadline: i64,
    thread: Option<std::thread::ThreadId>,
    queue: RegionQueue,
    entities: Entities,
    players: usize,
    timings: Timings,
    tasks: TaskQueue,
    control: TickSender,
}

pub struct Scheduler {
    epoch: Instant,
    rate: TickRate,
    overloaded_log_millis: i64,
    regions: Regionizer,
    migration: migration::Migrations,
    // A ticket is consumed once on a full tick, never by intermediate work.
    save_tickets: HashMap<RegionId, std::sync::mpsc::Sender<()>>,
    handles: BTreeMap<RegionId, Box<Handle>>,
    work: Work,
    loads: loads::Loads,
    holders: HolderManager,
    tickets: TicketManager,
    holds: HashMap<(ChunkPos, u64), usize>,
    pending_tasks: usize,
    // A ticking handle lives on its worker. Its claim shares the task queues.
    in_flight: HashMap<RegionId, InFlight>,
    ready: ReadyQueue,
    // None runs continuously. Some(0) leaves the scheduler idle.
    batch_ticks: Option<u32>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new(4, TickRate::default())
    }
}

impl Scheduler {
    pub fn new(grid_exponent: i32, rate: TickRate) -> Self {
        let regions = Regionizer::new(grid_exponent);
        Self {
            epoch: Instant::now(),
            rate,
            overloaded_log_millis: DEFAULT_OVERLOADED_LOG_MILLIS,
            tickets: TicketManager::for_world(&regions),
            holders: HolderManager::for_world(&regions),
            work: Work::default(),
            loads: loads::Loads::default(),
            regions,
            migration: Default::default(),
            save_tickets: HashMap::new(),
            handles: BTreeMap::new(),
            holds: HashMap::new(),
            pending_tasks: 0,
            in_flight: HashMap::new(),
            ready: ReadyQueue::default(),
            batch_ticks: Some(0),
        }
    }

    pub fn regions(&self) -> &Regionizer {
        &self.regions
    }

    pub fn region_data(&self, id: RegionId) -> Option<&RegionData> {
        self.handles.get(&id).map(|handle| &handle.data)
    }

    /// Seed an owner's payload before transferring the world to an executor.
    pub fn region_data_mut(&mut self, id: RegionId) -> Option<RegionDataMut<'_>> {
        self.handles.get_mut(&id).map(|handle| handle.data.view())
    }

    pub fn current_tick(&self, id: RegionId) -> Option<i64> {
        self.handles.get(&id).map(|h| h.schedule.current)
    }

    pub fn set_rate(&mut self, rate: TickRate) {
        self.rate = rate;
    }

    /// Warn on each start this far beyond the previous end plus the normal tick interval.
    pub fn set_overloaded_log_millis(&mut self, millis: i64) -> std::io::Result<()> {
        if millis <= 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "region-scheduler.overloaded-log-millis must be positive",
            ));
        }
        self.overloaded_log_millis = millis;
        Ok(())
    }

    /// Senders target this specific schedule handle. Reacquire after a split
    /// or a merge that retires the handle.
    pub fn control(&self, chunk: ChunkPos) -> Option<TickSender> {
        let id = self.regions.owner(chunk)?;
        match self.in_flight.get(&id) {
            Some(running) => Some(running.control.clone()),
            None => Some(self.handles[&id].state.sender()),
        }
    }

    fn enqueue(&mut self, id: RegionId) {
        if self.batch_ticks != Some(0) && self.regions.state(id) == RegionState::Ready {
            let handle = self.handles.get_mut(&id).unwrap();
            if handle.remaining != Some(0) {
                self.ready.insert((handle.schedule.next, id));
                self.work.activate(handle);
            }
        }
    }

    fn retire(&mut self, id: RegionId) -> Box<Handle> {
        let mut handle = self
            .handles
            .remove(&id)
            .expect("retiring a non-ticking handle");
        self.ready.remove(&(handle.schedule.next, id));
        self.work.deactivate(&mut handle);
        handle
    }

    // Consume events in callback order. A release may merge multiple pending
    // regions before the target becomes inactive, splits or dies.
    fn apply(&mut self, changes: Vec<RegionChange>) {
        for change in changes {
            match change {
                RegionChange::Created(id) => {
                    let mut handle =
                        Handle::new(id, nanos(self.epoch), self.rate, self.batch_ticks);
                    if self.regions.state(id) == RegionState::Transient {
                        handle.schedule.next = 0;
                    }
                    self.handles.insert(id, Box::new(handle));
                    self.enqueue(id);
                }
                RegionChange::Merged { from, into } => {
                    let source = self.retire(from);
                    let target = self.handles.get_mut(&into).unwrap();
                    self.ready.remove(&(target.schedule.next, into));
                    self.save_tickets.remove(&from);
                    self.migration.merge(
                        from,
                        into,
                        target
                            .schedule
                            .current
                            .wrapping_sub(source.schedule.current),
                    );
                    target.merge(*source, self.rate);
                    self.enqueue(into);
                }
                RegionChange::Inactive(id) => {
                    let handle = self.handles.get_mut(&id).unwrap();
                    self.ready.remove(&(handle.schedule.next, id));
                    self.work.deactivate(handle);
                    // TickRegions.onRegionInactive replaces the control handle.
                    handle.state = TickState::default();
                    handle.timings.lock().unwrap().reset();
                }
                RegionChange::Split { from, into } => {
                    let parent = self.retire(from);
                    self.save_tickets.remove(&from);
                    self.migration.split(from, &into, &self.regions);
                    let mut queues = parent.tasks.split(&self.regions, &into);
                    let mut work = parent.queue.split(&self.regions);
                    let mut entities = parent.entities.split(&self.regions);
                    let mut data = parent.data.split(&self.regions, &into);
                    for child in into {
                        self.handles.insert(
                            child,
                            Box::new(Handle {
                                queue: work.remove(&child).unwrap_or_default(),
                                work_order: None,
                                entities: entities.remove(&child).unwrap_or_default(),
                                schedule: parent.schedule,
                                timings: Timings::default(),
                                next_bar: 0,
                                data: data.remove(&child).unwrap(),
                                state: TickState::default(),
                                tasks: queues.remove(&child).unwrap(),
                                remaining: parent.remaining,
                            }),
                        );
                        self.enqueue(child);
                    }
                }
                RegionChange::Destroyed(id) => {
                    self.save_tickets.remove(&id);
                    self.migration.destroy(id);
                    self.retire(id);
                }
            }
        }
    }

    /// Seed a task directly on the owner before starting workers. Model the
    /// REGION_SCHEDULER_API_HOLD ticket by keeping the section origin loaded.
    /// This changes chunk ownership only. There is no world I/O yet.
    pub fn schedule(
        &mut self,
        chunk: ChunkPos,
        delay: i64,
        period: Option<i64>,
        callback: impl FnMut(&TaskHandle, Tick) + Send + 'static,
    ) -> Result<TaskHandle, ScheduleError> {
        validate_timing(delay, period)?;
        let task = ScheduledTask::new(period, Box::new(callback));
        let handle = task.handle();
        let origin = self.regions.section_origin(chunk);
        self.pending_tasks += 1;
        self.install_location(origin, delay, task);
        Ok(handle)
    }

    fn install_location(&mut self, origin: ChunkPos, delay: i64, task: ScheduledTask<Tick>) {
        self.hold(origin, chunks::TASK_HOLD);
        let id = self.regions.owner(origin).unwrap();
        let tasks = match self.in_flight.get(&id) {
            Some(active) => &active.tasks,
            None => &self.handles[&id].tasks,
        };
        let key = ChunkPos::from_packed(self.regions.section_key(origin));
        tasks.insert(key, origin, delay, task);
    }

    fn release(&mut self, mut handle: Box<Handle>, results: Option<TickResults>) {
        let id = handle.data.owner();
        let InFlight { entities, .. } = self.in_flight.remove(&id).unwrap();
        handle.entities.merge(entities);
        let advance = handle.state.runs_game_elements();
        self.handles.insert(id, handle);
        self.drain_work_releases();
        if let Some(results) = results {
            self.transfer_entities(id, results.entities);
            self.release_holds(id, results.released, advance);
        }
        let changes = self.regions.end_tick(id).expect("dispatched region");
        self.apply(changes);
        self.enqueue(id);
    }

    /// Run a bounded number of real-time ticks per region. Split children
    /// inherit the remaining budget. There is no global tick barrier.
    pub fn run_ticks(&mut self, ticks: u32, workers: NonZeroUsize, visit: impl Fn(Tick) + Sync) {
        self.run_ticks_with(ticks, workers, |tick, _| visit(tick));
    }

    /// Allow live topology changes and submissions from a tick callback.
    /// Newly activated independent regions receive a fresh tick budget.
    pub fn run_ticks_with(
        &mut self,
        ticks: u32,
        workers: NonZeroUsize,
        visit: impl Fn(Tick, &TickWorld) + Sync,
    ) {
        self.run_ticks_with_data(ticks, workers, |tick, live, _| visit(tick, live));
    }

    fn prepare(&mut self, budget: Option<u32>) {
        self.drain_work_releases();
        self.batch_ticks = budget;
        for (&id, handle) in &mut self.handles {
            handle.remaining = budget;
            self.ready.insert((handle.schedule.next, id));
            self.work.activate(handle);
        }
    }

    /// The same region data travels with the handle between workers and runs.
    pub fn run_ticks_with_data(
        &mut self,
        ticks: u32,
        workers: NonZeroUsize,
        visit: impl Fn(Tick, &TickWorld, RegionDataMut<'_>) + Sync,
    ) {
        if ticks == 0 || self.handles.is_empty() {
            return;
        }
        self.prepare(Some(ticks));
        let result = TickWorld::run(self, workers, visit);
        self.batch_ticks = Some(0);
        self.ready.clear();
        for handle in self.handles.values_mut() {
            self.work.deactivate(handle);
        }
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_ticks_skip_missed_periods_without_resetting_the_clock() {
        let mut s = Schedule {
            current: 0,
            last_period: 0,
            next: 50,
        };
        s.advance(50, 135, 50);
        assert_eq!(s.next, 135);
        s.advance(135, 140, 50);
        assert_eq!(s.next, 150);
        s.advance(276, 280, 50);
        assert_eq!(s.next, 300);
    }
}
