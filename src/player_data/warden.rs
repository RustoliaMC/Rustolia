//! ServerPlayer keeps this tracker when restoring a player after death.
use super::{PlayerData, Tag, child, child_mut, integer, invalid};
use std::io;

const TRACKER: &str = "warden_spawn_tracker";
const SINCE: &str = "ticks_since_last_warning";
const LEVEL: &str = "warning_level";
const COOLDOWN: &str = "cooldown_ticks";

/// Player API access to the live warning tracker. None reads a counter.
#[derive(Clone, Copy, Debug)]
pub enum WardenWarning {
    Cooldown(Option<i32>),
    Since(Option<i32>),
    Level(Option<i32>),
    Increase,
}

impl WardenWarning {
    pub(crate) fn edits(self) -> bool {
        !matches!(
            self,
            Self::Cooldown(None) | Self::Since(None) | Self::Level(None)
        )
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct WardenTracker {
    since: i32,
    level: i32,
    cooldown: i32,
}

impl WardenTracker {
    pub(crate) fn access(&mut self, op: WardenWarning) -> i32 {
        match op {
            WardenWarning::Cooldown(value) => {
                if let Some(n) = value {
                    self.cooldown = n.max(0);
                }
                self.cooldown
            }
            WardenWarning::Since(value) => {
                if let Some(n) = value {
                    self.since = n;
                }
                self.since
            }
            WardenWarning::Level(value) => {
                if let Some(n) = value {
                    self.level = n.clamp(0, 4);
                }
                self.level
            }
            WardenWarning::Increase => {
                if self.cooldown == 0 {
                    self.since = 0;
                    self.cooldown = 200;
                    self.level = self.level.wrapping_add(1).clamp(0, 4);
                }
                self.level
            }
        }
    }

    pub(crate) fn advance(&mut self, elapsed: i64) {
        if elapsed <= 0 {
            return;
        }
        self.cooldown -= elapsed.min(i64::from(self.cooldown)) as i32;
        // The pin tests >= 12000 before incrementing. A reset occupies
        // its own tick, including when catching up after a long pause.
        // CraftPlayer.setWardenTimeSinceLastWarning accepts signed ints.
        let total = i64::from(self.since.min(12_000)).saturating_add(elapsed);
        if total < 0 {
            self.since = total as i32;
            return;
        }
        self.since = (total % 12_001) as i32;
        let decreases = total / 12_001;
        if decreases > 0 {
            let first = (self.level - 1).clamp(0, 4);
            self.level = (first - (decreases - 1).min(4) as i32).max(0);
        }
    }

    pub(crate) fn warn(group: &mut [std::sync::MutexGuard<'_, Self>]) -> Option<i32> {
        if group.iter().any(|tracker| tracker.cooldown > 0) {
            return None;
        }
        let mut highest = **group.iter().max_by_key(|tracker| tracker.level)?;
        highest.access(WardenWarning::Increase);
        for tracker in group {
            **tracker = highest;
        }
        Some(highest.level)
    }
}

impl PlayerData {
    pub(crate) fn warden_tracker(&self) -> io::Result<WardenTracker> {
        let Some(fields) = child(&self.root, TRACKER)? else {
            return Ok(WardenTracker::default());
        };
        let read = |name| {
            let value = integer(fields, name, 0)?;
            if value < 0 {
                return Err(invalid(format!("negative {name} in {TRACKER}")));
            }
            Ok(value)
        };
        Ok(WardenTracker {
            since: read(SINCE)?,
            level: read(LEVEL)?,
            cooldown: read(COOLDOWN)?,
        })
    }

    pub(crate) fn set_warden_tracker(&mut self, tracker: WardenTracker) -> io::Result<()> {
        // Preserve extra fields in a copied player's tracker.
        child(&self.root, TRACKER)?;
        let fields = child_mut(&mut self.root, TRACKER);
        // The on-disk WardenSpawnTracker codec requires NON_NEGATIVE_INT.
        fields.insert(SINCE, Tag::Int(tracker.since.max(0)));
        fields.insert(LEVEL, Tag::Int(tracker.level));
        fields.insert(COOLDOWN, Tag::Int(tracker.cooldown));
        Ok(())
    }
}
