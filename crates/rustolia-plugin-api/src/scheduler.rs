// SPDX-License-Identifier: GPL-3.0-only
//! Tick delays for owner schedulers, milliseconds for the bounded async pool.
use crate::{HostBridge, Result, Uuid};
use std::sync::Arc;
pub type Task = Arc<dyn Fn() + Send + Sync>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Global,
    Region(Uuid, i32, i32),
    Entity(Uuid),
    Async,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub owner: Owner,
    pub delay: u64,
    pub period: Option<u64>,
}
impl Schedule {
    pub fn new(owner: Owner, delay: u64, period: Option<u64>) -> Result<Self> {
        if period == Some(0) {
            return Err("zero task period".into());
        }
        if matches!(owner, Owner::Region(..))
            && period.is_some()
            && (delay == 0
                || delay > i64::MAX as u64
                || period.unwrap_or_default() > i64::MAX as u64)
        {
            return Err("region delay and period must be positive signed tick counts".into());
        }
        Ok(Self {
            owner,
            delay,
            period,
        })
    }
}
/// Dropping a handle leaves the task scheduled.
#[derive(Clone)]
pub struct TaskHandle {
    pub id: u64,
    sync: bool,
    cancel: Arc<dyn Fn() -> bool + Send + Sync>,
}
pub type ScheduledTask = TaskHandle;
impl TaskHandle {
    pub fn new(id: u64, cancel: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self::for_owner(id, Owner::Global, cancel)
    }
    pub fn is_sync(&self) -> bool {
        self.sync
    }
    pub fn for_owner(
        id: u64,
        owner: Owner,
        cancel: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            id,
            sync: owner != Owner::Async,
            cancel: Arc::new(cancel),
        }
    }
    pub fn cancel(&self) -> bool {
        (self.cancel)()
    }
}
pub struct GlobalRegionScheduler<'a>(pub &'a dyn HostBridge);
impl GlobalRegionScheduler<'_> {
    pub fn run(&self, task: impl Fn() + Send + Sync + 'static) -> Result<TaskHandle> {
        self.0
            .schedule(Schedule::new(Owner::Global, 0, None)?, Arc::new(task), None)
    }
    pub fn run_delayed(
        &self,
        delay: u64,
        task: impl Fn() + Send + Sync + 'static,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Global, delay, None)?,
            Arc::new(task),
            None,
        )
    }
    pub fn run_at_fixed_rate(
        &self,
        delay: u64,
        period: u64,
        task: impl Fn() + Send + Sync + 'static,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Global, delay, Some(period))?,
            Arc::new(task),
            None,
        )
    }
}
pub struct RegionScheduler<'a>(pub &'a dyn HostBridge);
impl RegionScheduler<'_> {
    pub fn run(
        &self,
        world: Uuid,
        x: i32,
        z: i32,
        task: impl Fn() + Send + Sync + 'static,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Region(world, x, z), 0, None)?,
            Arc::new(task),
            None,
        )
    }
    pub fn run_delayed(
        &self,
        world: Uuid,
        x: i32,
        z: i32,
        delay: u64,
        task: impl Fn() + Send + Sync + 'static,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Region(world, x, z), delay, None)?,
            Arc::new(task),
            None,
        )
    }
    pub fn run_at_fixed_rate(
        &self,
        world: Uuid,
        x: i32,
        z: i32,
        delay: u64,
        period: u64,
        task: impl Fn() + Send + Sync + 'static,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Region(world, x, z), delay, Some(period))?,
            Arc::new(task),
            None,
        )
    }
}
pub struct EntityScheduler<'a>(pub &'a dyn HostBridge);
impl EntityScheduler<'_> {
    /// Acquire the supplied data lock on the entity owner. Retirement never
    /// runs the task or takes this lock.
    pub fn run_with_lock<T: Send + 'static>(
        &self,
        entity: Uuid,
        lock: Arc<std::sync::Mutex<T>>,
        task: impl Fn(&mut T) + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.run(
            entity,
            move || {
                let mut guard = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                task(&mut *guard)
            },
            retired,
        )
    }
    pub fn run(
        &self,
        entity: Uuid,
        task: impl Fn() + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Entity(entity), 0, None)?,
            Arc::new(task),
            retired,
        )
    }
    pub fn run_delayed(
        &self,
        entity: Uuid,
        delay: u64,
        task: impl Fn() + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Entity(entity), delay, None)?,
            Arc::new(task),
            retired,
        )
    }
    pub fn run_at_fixed_rate(
        &self,
        entity: Uuid,
        delay: u64,
        period: u64,
        task: impl Fn() + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Entity(entity), delay, Some(period))?,
            Arc::new(task),
            retired,
        )
    }
}
/// Scheduler bound to an entity identity, including across region handoffs.
pub struct BoundEntityScheduler<'a>(pub EntityScheduler<'a>, pub Uuid);

impl BoundEntityScheduler<'_> {
    pub fn run_with_lock<T: Send + 'static>(
        &self,
        lock: Arc<std::sync::Mutex<T>>,
        task: impl Fn(&mut T) + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.0.run_with_lock(self.1, lock, task, retired)
    }
    pub fn run(
        &self,
        task: impl Fn() + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.0.run(self.1, task, retired)
    }

    pub fn run_delayed(
        &self,
        delay: u64,
        task: impl Fn() + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.0.run_delayed(self.1, delay, task, retired)
    }

    pub fn run_at_fixed_rate(
        &self,
        delay: u64,
        period: u64,
        task: impl Fn() + Send + Sync + 'static,
        retired: Option<Task>,
    ) -> Result<TaskHandle> {
        self.0
            .run_at_fixed_rate(self.1, delay, period, task, retired)
    }
}

pub struct AsyncScheduler<'a>(pub &'a dyn HostBridge);
impl AsyncScheduler<'_> {
    pub fn run_now(&self, task: impl Fn() + Send + Sync + 'static) -> Result<TaskHandle> {
        self.0
            .schedule(Schedule::new(Owner::Async, 0, None)?, Arc::new(task), None)
    }
    pub fn run_delayed_ms(
        &self,
        delay: u64,
        task: impl Fn() + Send + Sync + 'static,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Async, delay, None)?,
            Arc::new(task),
            None,
        )
    }
    pub fn run_at_fixed_rate_ms(
        &self,
        delay: u64,
        period: u64,
        task: impl Fn() + Send + Sync + 'static,
    ) -> Result<TaskHandle> {
        self.0.schedule(
            Schedule::new(Owner::Async, delay, Some(period))?,
            Arc::new(task),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_boundaries_and_sync() {
        let region = Owner::Region((1, 2), -1, 0);
        for (delay, period) in [(0, 1), (1, 0), (u64::MAX, 1), (1, u64::MAX)] {
            assert!(Schedule::new(region, delay, Some(period)).is_err());
        }
        assert!(Schedule::new(region, 1, Some(i64::MAX as u64)).is_ok());
        assert!(ScheduledTask::for_owner(1, region, || false).is_sync());
        assert!(!ScheduledTask::for_owner(1, Owner::Async, || false).is_sync());
    }
    #[test]
    fn reject_zero_period_for_every_owner() {
        for owner in [
            Owner::Global,
            Owner::Region((1, 2), -3, 4),
            Owner::Entity((5, 6)),
            Owner::Async,
        ] {
            assert!(Schedule::new(owner, 0, Some(0)).is_err());
            assert_eq!(Schedule::new(owner, 0, None).unwrap().owner, owner);
        }
    }
}
