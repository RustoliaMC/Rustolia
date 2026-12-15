use super::super::math::Position;
use super::super::{Key, Location};
use super::task::{RetiredCallback, TaskScope};
use super::{AffinityError, Plugin, ScheduleError, ScheduledTask, TaskCallback, recover};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, Weak};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkTarget {
    pub world: Key,
    pub x: i32,
    pub z: i32,
}

impl ChunkTarget {
    pub fn from_location(location: &Location) -> Self {
        let (x, z) = location.position.to_block().chunk();
        Self {
            world: location.world.clone(),
            x,
            z,
        }
    }
}

impl From<&Location> for ChunkTarget {
    fn from(location: &Location) -> Self {
        Self::from_location(location)
    }
}

struct Pending {
    task: ScheduledTask,
    remaining: u64,
    period: Option<u64>,
}

type Runnable = Box<dyn FnOnce() + Send + 'static>;

enum Incoming {
    Immediate(Runnable),
    Scheduled(Pending),
}

#[derive(Default)]
struct RegionWork {
    owner: Option<RegionId>,
    inbound: Vec<Incoming>,
    scheduled: Vec<Pending>,
}

struct EntityWork {
    owner: Option<RegionId>,
    retired: bool,
    scheduled: Vec<Pending>,
    ready: VecDeque<Pending>,
}

#[derive(Default)]
struct Queues {
    global: Vec<Pending>,
    active: BTreeSet<TickContext>,
    closed: bool,
    chunks: BTreeMap<ChunkTarget, RegionWork>,
    entities: BTreeMap<EntityId, EntityWork>,
}

type Shared = Mutex<Queues>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TickContext {
    Global,
    Region(RegionId),
}

thread_local! {
    static CURRENT: Cell<Option<(*const Shared, TickContext)>> = const { Cell::new(None) };
}

struct ActiveTick<'a> {
    queues: &'a Shared,
    context: TickContext,
}

impl Drop for ActiveTick<'_> {
    fn drop(&mut self) {
        CURRENT.set(None);
        recover(self.queues.lock()).active.remove(&self.context);
    }
}

/// Drives synchronous tasks on the caller's thread. The host calls each tick
/// and retirement entry point while it owns the corresponding Folia region.
/// Ownership changes preserve remaining delays and may suspend entity ticks.
#[derive(Default)]
pub struct TickDriver {
    queues: Arc<Shared>,
}

#[derive(Clone)]
pub struct GlobalRegionScheduler(Weak<Shared>);

#[derive(Clone)]
pub struct RegionScheduler(Weak<Shared>);

#[derive(Clone)]
pub struct EntityScheduler {
    queues: Weak<Shared>,
    entity: EntityId,
}

fn next_tick(pending: &mut Vec<Pending>) -> Vec<Pending> {
    let mut ready = Vec::new();
    let mut waiting = Vec::new();
    for mut entry in pending.drain(..) {
        if entry.task.is_cancelled() {
            continue;
        }
        entry.remaining -= 1;
        if entry.remaining == 0 {
            ready.push(entry);
        } else {
            waiting.push(entry);
        }
    }
    *pending = waiting;
    ready
}

fn repeat(entry: Pending, scope: TaskScope) -> Option<Pending> {
    if entry.task.invoke(false, scope) {
        return entry.period.map(|remaining| Pending { remaining, ..entry });
    }
    None
}

impl TickDriver {
    fn enter_tick(&self, context: TickContext) -> Result<ActiveTick<'_>, AffinityError> {
        if CURRENT.get().is_some() || !recover(self.queues.lock()).active.insert(context) {
            return Err(AffinityError::AlreadyTicking);
        }
        CURRENT.set(Some((Arc::as_ptr(&self.queues), context)));
        Ok(ActiveTick {
            queues: &self.queues,
            context,
        })
    }

    pub fn global_scheduler(&self) -> GlobalRegionScheduler {
        GlobalRegionScheduler(Arc::downgrade(&self.queues))
    }
    pub fn region_scheduler(&self) -> RegionScheduler {
        RegionScheduler(Arc::downgrade(&self.queues))
    }

    /// Updates a chunk's current owner. Use the new owner on region merges and splits.
    pub fn set_chunk_owner(&mut self, chunk: ChunkTarget, owner: Option<RegionId>) {
        recover(self.queues.lock())
            .chunks
            .entry(chunk)
            .or_default()
            .owner = owner;
    }

    /// Locations with work that the host should keep available for region ticks.
    pub fn pending_chunks(&self) -> Vec<ChunkTarget> {
        recover(self.queues.lock())
            .chunks
            .iter()
            .filter(|(_, work)| {
                work.inbound.iter().any(|entry| match entry {
                    Incoming::Immediate(_) => true,
                    Incoming::Scheduled(entry) => !entry.task.is_cancelled(),
                }) || work
                    .scheduled
                    .iter()
                    .any(|entry| !entry.task.is_cancelled())
            })
            .map(|(chunk, _)| chunk.clone())
            .collect()
    }

    /// Registers a fresh entity identity or updates the owner of an existing
    /// entity. Passing no owner suspends its scheduler during migration.
    pub fn set_entity_owner(
        &mut self,
        entity: EntityId,
        owner: Option<RegionId>,
    ) -> Result<EntityScheduler, AffinityError> {
        let mut queues = recover(self.queues.lock());
        let work = queues.entities.entry(entity).or_insert_with(|| EntityWork {
            owner,
            retired: false,
            scheduled: Vec::new(),
            ready: VecDeque::new(),
        });
        if work.retired {
            return Err(AffinityError::RetiredEntity);
        }
        work.owner = owner;
        Ok(EntityScheduler {
            queues: Arc::downgrade(&self.queues),
            entity,
        })
    }

    /// Calls retirement callbacks in the entity's last owning region.
    pub fn retire_entity(
        &mut self,
        owner: RegionId,
        entity: EntityId,
    ) -> Result<(), AffinityError> {
        let _active = self.enter_tick(TickContext::Region(owner))?;
        retire(&self.queues, owner, entity)
    }

    pub fn tick_global(&self) -> Result<(), AffinityError> {
        let _active = self.enter_tick(TickContext::Global)?;
        let ready = next_tick(&mut recover(self.queues.lock()).global);
        for entry in ready {
            if let Some(entry) = repeat(entry, TaskScope::Unrestricted) {
                recover(self.queues.lock()).global.push(entry);
            }
        }
        Ok(())
    }

    /// Drains region work first, then advances location timers, then entity timers.
    /// A location is ticked only by its current owner. Entity timers advance only
    /// while that entity is attached to the region.
    pub fn tick_region(&self, region: RegionId) -> Result<(), AffinityError> {
        let _active = self.enter_tick(TickContext::Region(region))?;
        let inbound: Vec<_> = recover(self.queues.lock())
            .chunks
            .iter_mut()
            .filter(|(_, work)| work.owner == Some(region))
            .flat_map(|(chunk, work)| {
                std::mem::take(&mut work.inbound)
                    .into_iter()
                    .map(|entry| (chunk.clone(), entry))
            })
            .collect();
        for (chunk, entry) in inbound {
            match entry {
                Incoming::Immediate(run) => {
                    let _ = catch_unwind(AssertUnwindSafe(run));
                }
                Incoming::Scheduled(entry) => {
                    if let Some(work) = recover(self.queues.lock()).chunks.get_mut(&chunk) {
                        work.scheduled.push(entry);
                    }
                }
            }
        }

        let ready: Vec<_> = recover(self.queues.lock())
            .chunks
            .iter_mut()
            .filter(|(_, work)| work.owner == Some(region))
            .flat_map(|(chunk, work)| {
                next_tick(&mut work.scheduled)
                    .into_iter()
                    .map(|entry| (chunk.clone(), entry))
            })
            .collect();
        for (chunk, entry) in ready {
            if let Some(entry) = repeat(entry, TaskScope::Location)
                && let Some(work) = recover(self.queues.lock()).chunks.get_mut(&chunk)
            {
                work.scheduled.push(entry);
            }
        }

        let entities: Vec<_> = recover(self.queues.lock())
            .entities
            .iter()
            .filter_map(|(&entity, work)| (work.owner == Some(region)).then_some(entity))
            .collect();
        for entity in entities {
            {
                let mut queues = recover(self.queues.lock());
                let Some(work) = queues
                    .entities
                    .get_mut(&entity)
                    .filter(|work| !work.retired)
                else {
                    continue;
                };
                work.ready = next_tick(&mut work.scheduled).into();
            }
            loop {
                let entry = recover(self.queues.lock())
                    .entities
                    .get_mut(&entity)
                    .and_then(|work| work.ready.pop_front());
                let Some(entry) = entry else {
                    break;
                };
                if let Some(entry) = repeat(entry, TaskScope::Entity) {
                    let mut queues = recover(self.queues.lock());
                    if let Some(work) = queues
                        .entities
                        .get_mut(&entity)
                        .filter(|work| !work.retired)
                    {
                        work.scheduled.push(entry);
                    } else {
                        drop(queues);
                        entry.task.cancel();
                    }
                }
            }
        }
        Ok(())
    }
}

fn retire(queues: &Shared, owner: RegionId, entity: EntityId) -> Result<(), AffinityError> {
    let (ready, scheduled) = {
        let mut queues = recover(queues.lock());
        let work = queues
            .entities
            .get_mut(&entity)
            .ok_or(AffinityError::UnknownEntity)?;
        if work.retired {
            return Err(AffinityError::RetiredEntity);
        }
        if work.owner != Some(owner) {
            return Err(AffinityError::WrongRegion);
        }
        work.retired = true;
        work.owner = None;
        (
            std::mem::take(&mut work.ready),
            std::mem::take(&mut work.scheduled),
        )
    };
    for entry in ready.into_iter().chain(scheduled) {
        entry.task.invoke(true, TaskScope::Entity);
    }
    Ok(())
}

impl Drop for TickDriver {
    fn drop(&mut self) {
        let queues = {
            let mut locked = recover(self.queues.lock());
            std::mem::replace(
                &mut *locked,
                Queues {
                    closed: true,
                    ..Queues::default()
                },
            )
        };
        let entries = queues
            .global
            .into_iter()
            .chain(queues.chunks.into_values().flat_map(|work| {
                work.scheduled
                    .into_iter()
                    .chain(work.inbound.into_iter().filter_map(|entry| match entry {
                        Incoming::Scheduled(entry) => Some(entry),
                        Incoming::Immediate(_) => None,
                    }))
            }))
            .chain(
                queues
                    .entities
                    .into_values()
                    .flat_map(|work| work.scheduled),
            );
        for entry in entries {
            entry.task.cancel();
        }
    }
}

fn pending(
    plugin: &Plugin,
    run: TaskCallback,
    retired: Option<RetiredCallback>,
    delay: i64,
    period: Option<i64>,
    require_enabled: bool,
) -> Result<Pending, ScheduleError> {
    if delay < 1 {
        return Err(ScheduleError::InvalidDelay);
    }
    if period.is_some_and(|period| period < 1) {
        return Err(ScheduleError::InvalidPeriod);
    }
    if require_enabled && !plugin.is_enabled() {
        return Err(ScheduleError::PluginDisabled);
    }
    Ok(Pending {
        task: ScheduledTask::new(plugin.clone(), period.is_some(), run, retired),
        remaining: delay as u64,
        period: period.map(|value| value as u64),
    })
}

fn once(run: impl FnOnce() + Send + 'static) -> impl FnMut(ScheduledTask) + Send + 'static {
    let mut run = Some(run);
    move |_| {
        if let Some(run) = run.take() {
            run();
        }
    }
}

impl GlobalRegionScheduler {
    pub fn execute(
        &self,
        plugin: &Plugin,
        run: impl FnOnce() + Send + 'static,
    ) -> Result<(), ScheduleError> {
        self.run(plugin, once(run)).map(drop)
    }
    pub fn run(
        &self,
        plugin: &Plugin,
        task: impl FnMut(ScheduledTask) + Send + 'static,
    ) -> Result<ScheduledTask, ScheduleError> {
        self.run_delayed(plugin, task, 1)
    }
    pub fn run_delayed(
        &self,
        plugin: &Plugin,
        task: impl FnMut(ScheduledTask) + Send + 'static,
        delay: i64,
    ) -> Result<ScheduledTask, ScheduleError> {
        self.submit(pending(plugin, Box::new(task), None, delay, None, true)?)
    }
    pub fn run_at_fixed_rate(
        &self,
        plugin: &Plugin,
        task: impl FnMut(ScheduledTask) + Send + 'static,
        initial_delay: i64,
        period: i64,
    ) -> Result<ScheduledTask, ScheduleError> {
        self.submit(pending(
            plugin,
            Box::new(task),
            None,
            initial_delay,
            Some(period),
            true,
        )?)
    }
    fn submit(&self, entry: Pending) -> Result<ScheduledTask, ScheduleError> {
        let queues = self.0.upgrade().ok_or(ScheduleError::RuntimeClosed)?;
        let task = entry.task.clone();
        {
            let mut queues = recover(queues.lock());
            if queues.closed {
                return Err(ScheduleError::RuntimeClosed);
            }
            queues.global.push(entry);
        }
        if !task.owning_plugin().is_enabled() {
            task.cancel();
        }
        Ok(task)
    }
    pub fn cancel_tasks(&self, plugin: &Plugin) {
        if let Some(queues) = self.0.upgrade() {
            let tasks: Vec<_> = recover(queues.lock())
                .global
                .iter()
                .filter(|entry| entry.task.owning_plugin().same_plugin(plugin))
                .map(|entry| entry.task.clone())
                .collect();
            for task in tasks {
                task.cancel();
            }
        }
    }
}

impl RegionScheduler {
    /// Enqueues a raw region task. Like the Canvas region queue, this overload
    /// accepts tasks from disabled plugins and drains before the timed callbacks.
    pub fn execute(
        &self,
        _plugin: &Plugin,
        chunk: impl Into<ChunkTarget>,
        run: impl FnOnce() + Send + 'static,
    ) -> Result<(), ScheduleError> {
        let queues = self.0.upgrade().ok_or(ScheduleError::RuntimeClosed)?;
        let mut queues = recover(queues.lock());
        if queues.closed {
            return Err(ScheduleError::RuntimeClosed);
        }
        queues
            .chunks
            .entry(chunk.into())
            .or_default()
            .inbound
            .push(Incoming::Immediate(Box::new(run)));
        Ok(())
    }
    pub fn run(
        &self,
        plugin: &Plugin,
        chunk: impl Into<ChunkTarget>,
        task: impl FnMut(ScheduledTask) + Send + 'static,
    ) -> Result<ScheduledTask, ScheduleError> {
        self.run_delayed(plugin, chunk, task, 1)
    }
    pub fn run_delayed(
        &self,
        plugin: &Plugin,
        chunk: impl Into<ChunkTarget>,
        task: impl FnMut(ScheduledTask) + Send + 'static,
        delay: i64,
    ) -> Result<ScheduledTask, ScheduleError> {
        self.submit(
            chunk.into(),
            pending(plugin, Box::new(task), None, delay, None, true)?,
        )
    }
    pub fn run_at_fixed_rate(
        &self,
        plugin: &Plugin,
        chunk: impl Into<ChunkTarget>,
        task: impl FnMut(ScheduledTask) + Send + 'static,
        initial_delay: i64,
        period: i64,
    ) -> Result<ScheduledTask, ScheduleError> {
        self.submit(
            chunk.into(),
            pending(
                plugin,
                Box::new(task),
                None,
                initial_delay,
                Some(period),
                true,
            )?,
        )
    }
    fn submit(&self, chunk: ChunkTarget, entry: Pending) -> Result<ScheduledTask, ScheduleError> {
        let queues = self.0.upgrade().ok_or(ScheduleError::RuntimeClosed)?;
        let task = entry.task.clone();
        {
            let mut locked = recover(queues.lock());
            if locked.closed {
                return Err(ScheduleError::RuntimeClosed);
            }
            let work = locked.chunks.entry(chunk).or_default();
            if work.owner.is_some_and(|owner| {
                CURRENT.get() == Some((Arc::as_ptr(&queues), TickContext::Region(owner)))
            }) {
                work.scheduled.push(entry);
            } else {
                work.inbound.push(Incoming::Scheduled(entry));
            }
        }
        if !task.owning_plugin().is_enabled() {
            task.cancel();
        }
        Ok(task)
    }
}

impl EntityScheduler {
    pub fn entity(&self) -> EntityId {
        self.entity
    }

    /// Retires the entity from a callback on its owning region.
    pub fn retire_on_owner(&self) -> Result<(), AffinityError> {
        let queues = self.queues.upgrade().ok_or(AffinityError::UnknownEntity)?;
        let Some((runtime, TickContext::Region(owner))) = CURRENT.get() else {
            return Err(AffinityError::WrongRegion);
        };
        if runtime != Arc::as_ptr(&queues) {
            return Err(AffinityError::WrongRegion);
        }
        retire(&queues, owner, self.entity)
    }

    /// This overload clamps delays below one tick, as Folia's entity queue does.
    pub fn execute(
        &self,
        plugin: &Plugin,
        run: impl FnOnce() + Send + 'static,
        retired: Option<RetiredCallback>,
        delay: i64,
    ) -> Result<bool, ScheduleError> {
        self.submit(
            pending(
                plugin,
                Box::new(once(run)),
                retired,
                delay.max(1),
                None,
                false,
            )?,
            false,
        )
        .map(|task| task.is_some())
    }
    pub fn run(
        &self,
        plugin: &Plugin,
        task: impl FnMut(ScheduledTask) + Send + 'static,
        retired: Option<RetiredCallback>,
    ) -> Result<Option<ScheduledTask>, ScheduleError> {
        self.run_delayed(plugin, task, retired, 1)
    }
    pub fn run_delayed(
        &self,
        plugin: &Plugin,
        task: impl FnMut(ScheduledTask) + Send + 'static,
        retired: Option<RetiredCallback>,
        delay: i64,
    ) -> Result<Option<ScheduledTask>, ScheduleError> {
        self.submit(
            pending(plugin, Box::new(task), retired, delay, None, true)?,
            true,
        )
    }
    pub fn run_at_fixed_rate(
        &self,
        plugin: &Plugin,
        task: impl FnMut(ScheduledTask) + Send + 'static,
        retired: Option<RetiredCallback>,
        initial_delay: i64,
        period: i64,
    ) -> Result<Option<ScheduledTask>, ScheduleError> {
        self.submit(
            pending(
                plugin,
                Box::new(task),
                retired,
                initial_delay,
                Some(period),
                true,
            )?,
            true,
        )
    }
    fn submit(
        &self,
        entry: Pending,
        check_enabled: bool,
    ) -> Result<Option<ScheduledTask>, ScheduleError> {
        let queues = self.queues.upgrade().ok_or(ScheduleError::RuntimeClosed)?;
        let task = entry.task.clone();
        {
            let mut queues = recover(queues.lock());
            if queues.closed {
                return Err(ScheduleError::RuntimeClosed);
            }
            let Some(work) = queues
                .entities
                .get_mut(&self.entity)
                .filter(|work| !work.retired)
            else {
                return Ok(None);
            };
            work.scheduled.push(entry);
        }
        if check_enabled && !task.owning_plugin().is_enabled() {
            task.cancel();
        }
        Ok(Some(task))
    }
}
