//! Submit work to the runtime's actual Folia queues.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use rustolia::{
    craftbukkit_core::scheduler::{CraftScheduler, SchedulerError, SchedulerMode},
    paper_api_surfaces::threadedregions::scheduler::{ChunkTarget, Plugin, ScheduleError},
    paper_components_moonrise::moonrise::chunk_coordinate,
    region::ChunkPos,
    scheduler::{ScheduleError as NativeError, TickWorld},
    task::TaskHandle,
};

pub(super) fn world(dimension: i32) -> Option<Arc<TickWorld>> {
    crate::plugins::scheduler(dimension)
}

const TICK_HISTORY: usize = 100;

#[derive(Default)]
pub(crate) struct ServerTickSamples(Mutex<VecDeque<u64>>);

impl ServerTickSamples {
    pub(crate) fn start(live: &Arc<crate::live::LiveAccess>) -> Arc<Self> {
        let samples = Arc::new(Self::default());
        let session = Arc::downgrade(live);
        let history = Arc::downgrade(&samples);
        let _ = live
            .world
            .scheduler()
            .schedule_global(1, Some(1), move |task, _| {
                let (Some(live), Some(history)) = (session.upgrade(), history.upgrade()) else {
                    task.cancel();
                    return;
                };
                // The scheduler exposes the five-second mean for each region.
                // Sample the busiest region once per global tick, in nanoseconds.
                let nanos = (server_mspt(&live) * 1e6).round() as u64;
                if let Ok(mut ticks) = history.0.lock() {
                    if ticks.len() == TICK_HISTORY {
                        ticks.pop_front();
                    }
                    ticks.push_back(nanos);
                }
            });
        samples
    }

    pub(crate) fn words(&self) -> Option<[u64; TICK_HISTORY]> {
        let ticks = self.0.lock().ok()?;
        let mut result = [0; TICK_HISTORY];
        for (slot, &sample) in result.iter_mut().zip(ticks.iter()) {
            *slot = sample;
        }
        Some(result)
    }
}

fn schedulers(live: &crate::live::LiveAccess) -> impl Iterator<Item = Arc<TickWorld>> + '_ {
    (0..3).filter_map(move |dimension| Some(live.dimension(dimension)?.scheduler()))
}

fn server_mspt(live: &crate::live::LiveAccess) -> f64 {
    schedulers(live).fold(0.0, |mspt, world| {
        world
            .region_ids()
            .into_iter()
            .filter_map(|id| world.region_report(id, 5))
            .fold(mspt, |max, report| max.max(report.mspt))
    })
}

fn server_tps(live: &crate::live::LiveAccess) -> [f64; 3] {
    let windows = [60, 300, 900];
    schedulers(live).fold([20.0; 3], |mut tps, world| {
        for id in world.region_ids() {
            for (value, seconds) in tps.iter_mut().zip(windows) {
                if let Some(report) = world.region_report(id, seconds)
                    && report.tps.is_finite()
                {
                    *value = f64::min(*value, report.tps.max(0.0));
                }
            }
        }
        tps
    })
}

pub(crate) fn tick_metrics(kind: i32, visit: super::containers::VisitWord) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let bytes: Vec<_> = match kind {
        0 => server_tps(&live)
            .into_iter()
            .flat_map(f64::to_be_bytes)
            .collect(),
        1 => server_mspt(&live).to_be_bytes().to_vec(),
        2 => crate::plugins::server_tick_samples()?
            .words()?
            .into_iter()
            .flat_map(u64::to_be_bytes)
            .collect(),
        _ => return None,
    };
    super::visit_bytes(&bytes, visit)
}

pub fn chunk_at(x: f64, z: f64) -> Option<ChunkPos> {
    (x.is_finite() && z.is_finite())
        .then(|| ChunkPos::new(chunk_coordinate(x), chunk_coordinate(z)))
}

pub fn owns(dimension: i32, chunk: ChunkPos) -> bool {
    world(dimension).is_some_and(|world| world.owns(chunk))
}

pub fn owns_global() -> bool {
    (0..3).any(|dimension| world(dimension).is_some_and(|world| world.owns_global()))
}

pub fn is_tick_thread() -> bool {
    (0..3).any(|dimension| {
        world(dimension)
            .is_some_and(|world| world.owns_global() || world.local_data_owner().is_some())
    })
}

pub fn legacy_scheduler_guard() -> Result<(), SchedulerError> {
    CraftScheduler::new(SchedulerMode::Regionized).guard()
}

pub fn schedule_region(
    target: &ChunkTarget,
    plugin: &Plugin,
    delay: i64,
    period: Option<i64>,
    callback: impl FnMut(&TaskHandle, i64) + Send + 'static,
) -> Result<TaskHandle, ScheduleError> {
    let dimension = match (target.world.namespace(), target.world.value()) {
        ("minecraft", "overworld") => 0,
        ("minecraft", "the_nether") => 1,
        ("minecraft", "the_end") => 2,
        _ => return Err(ScheduleError::RuntimeClosed),
    };
    schedule_on(
        world(dimension)
            .ok_or(ScheduleError::RuntimeClosed)?
            .as_ref(),
        ChunkPos::new(target.x, target.z),
        plugin,
        delay,
        period,
        callback,
    )
}

pub(super) fn schedule_on(
    world: &TickWorld,
    chunk: ChunkPos,
    plugin: &Plugin,
    delay: i64,
    period: Option<i64>,
    callback: impl FnMut(&TaskHandle, i64) + Send + 'static,
) -> Result<TaskHandle, ScheduleError> {
    validate(plugin, delay, period)?;
    world
        .schedule(
            chunk,
            delay,
            period,
            guarded(plugin, callback, |tick: rustolia::scheduler::Tick| {
                tick.number
            }),
        )
        .map_err(convert_error)
}

pub fn schedule_global(
    plugin: &Plugin,
    delay: i64,
    period: Option<i64>,
    callback: impl FnMut(&TaskHandle, i64) + Send + 'static,
) -> Result<TaskHandle, ScheduleError> {
    validate(plugin, delay, period)?;
    world(0)
        .ok_or(ScheduleError::RuntimeClosed)?
        .schedule_global(
            delay,
            period,
            guarded(plugin, callback, |tick: rustolia::global::GlobalTick| {
                tick.number
            }),
        )
        .map_err(convert_error)
}

pub fn schedule_entity(
    entity: super::entities::PlayerHandle,
    plugin: &Plugin,
    delay: i64,
    period: Option<i64>,
    callback: impl FnMut(&TaskHandle, i64) + Send + 'static,
    retired: impl FnOnce() + Send + 'static,
) -> Result<TaskHandle, ScheduleError> {
    validate(plugin, delay, period)?;
    let owner = plugin.clone();
    crate::plugins::bridge_entity(entity)
        .ok_or(ScheduleError::RuntimeClosed)?
        .add(
            delay,
            period,
            guarded(plugin, callback, |tick: rustolia::entity::EntityTick| {
                tick.number
            }),
            Some(Box::new(move || {
                if owner.is_enabled() {
                    retired();
                }
            })),
        )
        .map_err(convert_error)
}

fn validate(plugin: &Plugin, delay: i64, period: Option<i64>) -> Result<(), ScheduleError> {
    if !plugin.is_enabled() {
        return Err(ScheduleError::PluginDisabled);
    }
    if delay < 1 {
        return Err(ScheduleError::InvalidDelay);
    }
    if period.is_some_and(|period| period < 1) {
        return Err(ScheduleError::InvalidPeriod);
    }
    Ok(())
}

fn guarded<T>(
    plugin: &Plugin,
    mut callback: impl FnMut(&TaskHandle, i64) + Send + 'static,
    number: impl Fn(T) -> i64 + Send + 'static,
) -> impl FnMut(&TaskHandle, T) + Send + 'static {
    let plugin = plugin.clone();
    move |task, tick| {
        if plugin.is_enabled() {
            callback(task, number(tick));
        } else {
            task.cancel();
        }
    }
}

fn convert_error(error: NativeError) -> ScheduleError {
    match error {
        NativeError::Stopped => ScheduleError::RuntimeClosed,
        NativeError::InvalidDelay => ScheduleError::InvalidDelay,
        NativeError::InvalidPeriod => ScheduleError::InvalidPeriod,
        NativeError::QueueFull => ScheduleError::WorkerUnavailable,
    }
}
