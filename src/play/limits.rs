//! Server-wide live limits shared by admission, status and each mounted
//! level. World spawns read whole category limits once per owner pass.
use crate::properties::ServerProperties;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering},
};

pub(super) struct Limits {
    players: AtomicUsize,
    idle_minutes: AtomicI32,
    save_levels: AtomicBool,
    bypass: usize,
    properties: Option<PathBuf>,
    updates: Mutex<()>,
    defaults: [i32; 7],
    pub intervals: [i32; 7],
    categories: [AtomicI32; 7],
}

impl Limits {
    pub fn new(
        max: usize,
        bypass: usize,
        root: Option<&Path>,
        (defaults, intervals): ([i32; 7], [i32; 7]),
    ) -> Self {
        Self {
            players: AtomicUsize::new(max),
            idle_minutes: AtomicI32::new(0),
            save_levels: AtomicBool::new(true),
            bypass,
            properties: root.map(|p| p.join("server.properties")),
            updates: Mutex::new(()),
            defaults,
            intervals,
            categories: defaults.map(AtomicI32::new),
        }
    }

    pub fn init_idle(&self, minutes: i32) {
        self.idle_minutes.store(minutes, Ordering::Release);
    }

    pub fn idle_minutes(&self) -> i32 {
        self.idle_minutes.load(Ordering::Acquire)
    }

    pub fn set_idle(&self, minutes: i32) -> io::Result<()> {
        let _guard = self.updates.lock().unwrap();
        self.persist("player-idle-timeout", minutes.to_string())?;
        self.init_idle(minutes);
        Ok(())
    }

    pub fn autosave(&self) -> bool {
        self.save_levels.load(Ordering::Acquire)
    }

    pub fn change_autosave(&self, enabled: bool) -> bool {
        self.save_levels.swap(enabled, Ordering::AcqRel) != enabled
    }

    pub fn maximum(&self) -> usize {
        self.players.load(Ordering::Relaxed)
    }

    pub fn capacity(&self) -> usize {
        self.maximum().saturating_add(self.bypass)
    }

    pub(super) fn with_player_capacity<T>(&self, use_capacity: impl FnOnce(usize, usize) -> T) -> T {
        let _guard = self.updates.lock().unwrap();
        let maximum = self.maximum();
        use_capacity(maximum, maximum.saturating_add(self.bypass))
    }

    pub fn set_maximum(&self, count: usize, _force_save: bool) -> io::Result<()> {
        let _guard = self.updates.lock().unwrap();
        self.persist("max-players", count.to_string())?;
        self.players.store(count, Ordering::Relaxed);
        Ok(())
    }

    pub fn whitelist(&self, enabled: bool) -> io::Result<()> {
        let _guard = self.updates.lock().unwrap();
        self.persist("white-list", enabled.to_string())
    }

    fn persist(&self, key: &str, value: String) -> io::Result<()> {
        if let Some(path) = &self.properties {
            ServerProperties::load(path)?
                .with_overrides([(key, value)])?
                .store(path)?;
        }
        Ok(())
    }

    pub fn limit(&self, category: usize) -> i32 {
        self.categories[category].load(Ordering::Relaxed)
    }

    pub fn change(&self, category: usize, new: Option<i32>) -> i32 {
        let value = new.unwrap_or(self.defaults[category]);
        self.categories[category].store(value, Ordering::Relaxed);
        value
    }
}

/// World overrides are transient. A negative limit follows the current
/// server limit, including changes issued after this world was mounted.
pub(super) struct WorldLimits {
    server: std::sync::Arc<Limits>,
    limits: [AtomicI32; 7],
    ticks: [AtomicI32; 7],
}

impl WorldLimits {
    pub fn new(server: std::sync::Arc<Limits>) -> Self {
        Self {
            ticks: server.intervals.map(AtomicI32::new),
            limits: std::array::from_fn(|_| AtomicI32::new(-1)),
            server,
        }
    }

    fn limit(&self, i: usize) -> i32 {
        let local = self.limits[i].load(Ordering::Relaxed);
        if local < 0 {
            self.server.limit(i)
        } else {
            local
        }
    }

    pub fn due(&self, i: usize, time: i64) -> usize {
        let interval = i64::from(self.ticks[i].load(Ordering::Relaxed));
        if interval == 0 || time.wrapping_rem(interval) != 0 {
            return 0;
        }
        usize::try_from(self.limit(i)).unwrap_or(0)
    }

    pub fn category(&self, name: &str, interval: bool, update: Option<i32>) -> Option<i32> {
        let i = crate::commands::canvas::CATEGORIES
            .iter()
            .position(|c| c.eq_ignore_ascii_case(name))?;
        let field = if interval {
            &self.ticks[i]
        } else {
            &self.limits[i]
        };
        if let Some(value) = update {
            field.store(value, Ordering::Relaxed);
        }
        Some(if interval {
            field.load(Ordering::Relaxed)
        } else {
            self.limit(i)
        })
    }
}
