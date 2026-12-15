mod asynchronous;
mod task;
mod tick;

pub use asynchronous::{AsyncScheduler, TimeUnit};
pub use task::{
    CancelledState, ExecutionState, Plugin, RetiredCallback, ScheduledTask, TaskCallback,
};
pub use tick::{
    ChunkTarget, EntityId, EntityScheduler, GlobalRegionScheduler, RegionId, RegionScheduler,
    TickDriver,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleError {
    InvalidDelay,
    InvalidPeriod,
    PluginDisabled,
    RuntimeClosed,
    WorkerUnavailable,
    TaskIdExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffinityError {
    UnknownEntity,
    RetiredEntity,
    WrongRegion,
    AlreadyTicking,
}

pub(super) fn recover<T>(result: std::sync::LockResult<T>) -> T {
    result.unwrap_or_else(std::sync::PoisonError::into_inner)
}
