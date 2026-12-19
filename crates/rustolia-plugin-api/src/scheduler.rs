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
    cancel: Arc<dyn Fn() -> bool + Send + Sync>,
}
impl TaskHandle {
    pub fn new(id: u64, cancel: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            id,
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
