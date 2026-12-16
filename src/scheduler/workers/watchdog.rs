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
    pub(crate) fn name_watchdog_world(&self, name: String) {
        let _ = self.watchdog_world_name.set(name.into());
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
        let reports = self
            .watchdog
            .poll(now, true, self.watchdog_stopped.load(Ordering::Acquire));
        if self.watchdog_stopped.load(Ordering::Acquire) {
            return Vec::new();
        }
        reports
    }
}
