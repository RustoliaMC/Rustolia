//! Submit work to the runtime's actual Folia queues.

use std::sync::Arc;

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
