use super::super::super::lock;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub type ScheduleHandle = u64;
pub type ChunkCoord = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionHandle {
    pub handle: ScheduleHandle,
    pub scheduled: bool,
}

/// Adapter to the runner's actual scheduler link.
pub trait TickThreadRunner: Send + Sync {
    fn name(&self) -> &str;
    fn is_linked_to(&self, handle: ScheduleHandle) -> bool;
    fn unlink(&self);
    fn link(&self, handle: ScheduleHandle, swapping: bool);
}

pub trait SchedulerCallbacks: Send + Sync {
    fn is_region_profiling(&self) -> bool {
        false
    }
    fn is_profiling_thread(&self, _thread_id: u64, _thread_name: &str) -> bool {
        false
    }
    fn try_transfer_pinning_state(&self, _from: ScheduleHandle, _to: ScheduleHandle) {}
    fn on_region_merge(&self, _from: RegionHandle, _to: RegionHandle) {}
    fn on_region_split(&self, _from: RegionHandle, _into: &HashMap<ChunkCoord, RegionHandle>) {}
    fn on_region_destroy(&self, _region: RegionHandle) {}
    fn on_region_inactive(&self, _region: RegionHandle) {}
}

pub struct NoOpCallbacks;

impl SchedulerCallbacks for NoOpCallbacks {}

struct ProfilingState {
    initial_handle: ScheduleHandle,
    center: Option<ChunkCoord>,
    runner: Arc<dyn TickThreadRunner>,
}

#[derive(Default)]
pub struct AffinitySchedulerCallbacks {
    active: Mutex<Option<ProfilingState>>,
}

impl AffinitySchedulerCallbacks {
    pub fn begin(
        &self,
        handle: ScheduleHandle,
        center: Option<ChunkCoord>,
        runner: Arc<dyn TickThreadRunner>,
    ) -> bool {
        let mut state = lock(&self.active);
        if state.is_some() {
            return false;
        }
        runner.link(handle, false);
        *state = Some(ProfilingState {
            initial_handle: handle,
            center,
            runner,
        });
        true
    }

    /// Returns the runner so the pinner can unlink on the owning tick.
    pub fn end(&self) -> Option<Arc<dyn TickThreadRunner>> {
        lock(&self.active).take().map(|state| state.runner)
    }

    fn transfer(state: &ProfilingState, from: ScheduleHandle, to: ScheduleHandle) {
        if state.initial_handle == from && state.runner.is_linked_to(from) {
            state.runner.unlink();
            state.runner.link(to, true);
        }
    }

    fn destroy_link(&self, region: RegionHandle) {
        if let Some(state) = lock(&self.active).as_ref()
            && region.scheduled
            && state.runner.is_linked_to(region.handle)
        {
            state.runner.unlink();
        }
    }
}

impl SchedulerCallbacks for AffinitySchedulerCallbacks {
    fn is_region_profiling(&self) -> bool {
        lock(&self.active).is_some()
    }

    fn is_profiling_thread(&self, _thread_id: u64, name: &str) -> bool {
        lock(&self.active)
            .as_ref()
            .is_some_and(|state| state.runner.name().eq_ignore_ascii_case(name))
    }

    fn try_transfer_pinning_state(&self, from: ScheduleHandle, to: ScheduleHandle) {
        if let Some(state) = lock(&self.active).as_ref() {
            Self::transfer(state, from, to);
        }
    }

    fn on_region_merge(&self, from: RegionHandle, to: RegionHandle) {
        if from.scheduled {
            self.try_transfer_pinning_state(from.handle, to.handle);
        }
    }

    fn on_region_split(&self, from: RegionHandle, into: &HashMap<ChunkCoord, RegionHandle>) {
        if let Some(state) = lock(&self.active).as_ref()
            && from.scheduled
            && let Some(target) = state.center.and_then(|center| into.get(&center))
        {
            Self::transfer(state, from.handle, target.handle);
        }
    }

    fn on_region_destroy(&self, region: RegionHandle) {
        self.destroy_link(region);
    }

    fn on_region_inactive(&self, region: RegionHandle) {
        self.destroy_link(region);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Runner {
        linked: Mutex<Option<u64>>,
        links: Mutex<Vec<(u64, bool)>>,
    }

    impl TickThreadRunner for Runner {
        fn name(&self) -> &str {
            "Folia Region Scheduler Thread #2"
        }
        fn is_linked_to(&self, handle: ScheduleHandle) -> bool {
            *lock(&self.linked) == Some(handle)
        }
        fn unlink(&self) {
            *lock(&self.linked) = None;
        }
        fn link(&self, handle: ScheduleHandle, swapping: bool) {
            assert!(lock(&self.linked).replace(handle).is_none());
            lock(&self.links).push((handle, swapping));
        }
    }

    fn active(handle: u64) -> RegionHandle {
        RegionHandle {
            handle,
            scheduled: true,
        }
    }

    #[test]
    fn affinity_callbacks_transfer_only_tracked_link_and_unlink_scheduled_handles() {
        let callbacks = AffinitySchedulerCallbacks::default();
        let runner = Arc::new(Runner::default());
        assert!(callbacks.begin(1, Some((3, 4)), runner.clone()));
        assert!(callbacks.is_profiling_thread(900, "folia region scheduler thread #2"));
        callbacks.on_region_merge(active(7), active(8));
        callbacks.on_region_split(
            active(1),
            &HashMap::from([((0, 0), active(9)), ((3, 4), active(2))]),
        );
        assert!(runner.is_linked_to(2));
        // Canvas retains the originally profiled handle in ProfilingState.
        callbacks.on_region_merge(active(2), active(3));
        assert!(runner.is_linked_to(2));
        callbacks.on_region_inactive(RegionHandle {
            handle: 2,
            scheduled: false,
        });
        assert!(runner.is_linked_to(2));
        callbacks.on_region_destroy(active(2));
        assert!(!runner.is_linked_to(2));
        assert_eq!(*lock(&runner.links), [(1, false), (2, true)]);
        assert!(callbacks.end().is_some());
        assert!(!callbacks.is_region_profiling());
    }
}
