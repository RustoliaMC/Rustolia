use super::*;
use crate::moonrise_paper::runtime::{WatchdogRegion, WatchdogReport};
use std::sync::LazyLock;

static DEFAULT_WORLD: LazyLock<Arc<str>> = LazyLock::new(|| Arc::from("overworld"));

pub(super) struct WatchdogTick<'a>(&'a FoliaWatchdogThread, u64);

impl Drop for WatchdogTick<'_> {
    fn drop(&mut self) {
        self.0.remove_tick(self.1);
    }
}

impl TickWorld {
    pub(crate) fn pause_watchdog_for_plugin_startup(&self) {
        *self.watchdog_ready_at.lock().unwrap() = None;
    }

    pub(crate) fn name_watchdog_world(&self, name: String) {
        let _ = self.watchdog_world_name.set(name.into());
    }

    pub(crate) fn configured_world_name(&self) -> Option<&str> {
        self.watchdog_world_name.get().map(AsRef::as_ref)
    }

    pub(super) fn track_region_tick(
        &self,
        id: RegionId,
        center: Option<ChunkPos>,
    ) -> WatchdogTick<'_> {
        let world = self
            .watchdog_world_name
            .get()
            .unwrap_or(&DEFAULT_WORLD)
            .clone();
        let region = WatchdogRegion { id, world, center };
        assert!(self.watchdog.add_live_tick(id, Some(region)));
        WatchdogTick(&self.watchdog, id)
    }

    pub(super) fn track_global_tick(&self) -> WatchdogTick<'_> {
        let id = u64::MAX;
        assert!(self.watchdog.add_live_tick(id, None));
        WatchdogTick(&self.watchdog, id)
    }

    /// Inspect executing ticks without taking the topology lock.
    pub fn poll_watchdog(&self, now: Instant) -> Vec<WatchdogReport> {
        self.poll_tick_watchdog(&self.watchdog, now)
    }

    pub(in crate::scheduler) fn poll_tick_watchdog(
        &self,
        watchdog: &FoliaWatchdogThread,
        now: Instant,
    ) -> Vec<WatchdogReport> {
        let ready_at = self.watchdog_ready_at.lock().unwrap();
        let reports = watchdog.poll_since(
            now,
            *ready_at,
            self.watchdog_stopped.load(Ordering::Acquire),
        );
        if self.watchdog_stopped.load(Ordering::Acquire) {
            return Vec::new();
        }
        reports
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_rearms_when_plugin_host_observes_its_first_global_tick() {
        let world = TickWorld::new(Scheduler::default(), NonZeroUsize::new(1));
        let id = u64::MAX;
        let start = Instant::now() - Duration::from_secs(60);
        assert!(world.watchdog_ready_at.lock().unwrap().is_some());
        world.pause_watchdog_for_plugin_startup();
        assert!(world.watchdog.add_tick(id, start, None, thread::current()));
        assert!(world.owned_tick_flags(None).is_none());
        assert!(
            world
                .poll_watchdog(Instant::now() + Duration::from_secs(6))
                .is_empty()
        );

        let _owner = GlobalOwner(GLOBAL_OWNER.replace(std::ptr::from_ref(&world)));
        assert!(world.owned_tick_flags(None).is_some());
        let ready = world.watchdog_ready_at.lock().unwrap().unwrap();
        assert!(world.poll_watchdog(ready).is_empty());
        assert!(
            world
                .poll_watchdog(ready + Duration::from_secs(5))
                .is_empty()
        );
        assert_eq!(
            world.poll_watchdog(ready + Duration::from_secs(6))[0].elapsed,
            Duration::from_secs(6)
        );
    }
}
