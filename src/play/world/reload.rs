//! A mounted world keeps its startup settings until the first successful
//! reload. Readers pin one immutable snapshot without holding a lock while
//! calling plugins or publishing edits to a region.
use super::{PlaySettings, World};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(in crate::play) struct LiveConfig {
    updated: AtomicBool,
    snapshot: RwLock<Option<Arc<PlaySettings>>>,
}

impl LiveConfig {
    pub(in crate::play) fn publish(&self, settings: PlaySettings) {
        *self.snapshot.write().unwrap() = Some(Arc::new(settings));
        self.updated.store(true, Ordering::Release);
    }

    pub(in crate::play) fn current(&self) -> Option<Arc<PlaySettings>> {
        if !self.updated.load(Ordering::Acquire) {
            return None;
        }
        self.snapshot.read().unwrap().clone()
    }

    pub(in crate::play) fn get<T>(
        &self,
        fallback: T,
        select: impl FnOnce(&PlaySettings) -> T,
    ) -> T {
        if !self.updated.load(Ordering::Acquire) {
            return fallback;
        }
        self.snapshot
            .read()
            .unwrap()
            .as_deref()
            .map_or(fallback, select)
    }
}

impl World {
    pub(in crate::play) fn set_guard_severity(&self, severity: crate::config::GuardSeverity) {
        *self.guard_severity.write().unwrap() = severity;
    }

    pub(in crate::play) fn reload_settings(&self, settings: PlaySettings) {
        if let Some(sim) = self.mobs.get() {
            sim.configure_projectiles(&settings.projectiles);
        }
        self.set_guard_severity(settings.guard_severity);
        self.reload.publish(settings);
    }

    pub(in crate::play) fn combat_settings(&self) -> crate::config::Combat {
        self.reload
            .current()
            .as_deref()
            .map_or(&self.combat, |s| &s.combat)
            .clone()
    }

    pub(in crate::play) fn visual_settings(&self) -> crate::config::Visuals {
        self.reload
            .current()
            .as_deref()
            .map_or(&self.visuals, |s| &s.visuals)
            .clone()
    }

    pub(in crate::play) fn allow_blocked_chests(&self) -> bool {
        self.reload
            .get(self.chests_can_open_with_full_block_above, |s| {
                s.chests_can_open_with_full_block_above
            })
    }
}
