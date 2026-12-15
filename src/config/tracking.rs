//! Per-world Spigot horizontal ranges and optional Paper vertical ranges.
use super::{Value, invalid};
use std::{io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackingRange {
    pub horizontal: i32,
    pub vertical: Option<i32>,
}

impl TrackingRange {
    const fn new(horizontal: i32) -> Self {
        Self {
            horizontal,
            vertical: None,
        }
    }

    pub(crate) fn contains(self, from: [f64; 3], to: [f64; 3], sent: u8) -> bool {
        if sent == 0 {
            return false;
        }
        let range = f64::from(self.horizontal.min(i32::from(sent) * 16));
        let dx = from[0] - to[0];
        let dz = from[2] - to[2];
        dx * dx + dz * dz <= range * range
            && self
                .vertical
                .is_none_or(|r| (to[1] - from[1]).abs() <= f64::from(r).abs())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackingRanges {
    pub player: TrackingRange,
    pub animal: TrackingRange,
    pub monster: TrackingRange,
    pub misc: TrackingRange,
    pub display: TrackingRange,
    pub other: TrackingRange,
    pub vertical: bool,
}

impl Default for TrackingRanges {
    fn default() -> Self {
        Self {
            player: TrackingRange::new(128),
            animal: TrackingRange::new(96),
            monster: TrackingRange::new(96),
            misc: TrackingRange::new(96),
            display: TrackingRange::new(128),
            other: TrackingRange::new(64),
            vertical: false,
        }
    }
}

impl TrackingRanges {
    fn entries(&mut self) -> [(&'static str, &mut TrackingRange); 6] {
        [
            ("player", &mut self.player),
            ("animal", &mut self.animal),
            ("monster", &mut self.monster),
            ("misc", &mut self.misc),
            ("display", &mut self.display),
            ("other", &mut self.other),
        ]
    }

    pub(super) fn spigot(&mut self, settings: &Value) {
        let section = &settings["entity-tracking-range"];
        for (key, range) in self.entries() {
            let property = match key {
                "player" => "players",
                "animal" => "animals",
                "monster" => "monsters",
                scalar => scalar,
            };
            if let Some(v) = section[property].as_i64() {
                range.horizontal = (v as i32).max(0);
            }
        }
    }

    pub(super) fn paper(&mut self, settings: &Value, path: &Path) -> io::Result<()> {
        let Some(section) = settings.pointer("/entities/tracking-range-y") else {
            return Ok(());
        };
        if let Some(enabled) = section.get("enabled") {
            self.vertical = enabled.as_bool().ok_or_else(|| {
                invalid(format!(
                    "{}: expected a boolean at entities.tracking-range-y.enabled",
                    path.display()
                ))
            })?;
        }
        for (key, range) in self.entries() {
            if let Some(value) = section.get(key) {
                range.vertical = if value.as_str() == Some("default") || value.as_i64() == Some(-1)
                {
                    None
                } else {
                    Some(value.as_i64().and_then(|v| i32::try_from(v).ok()).ok_or_else(|| invalid(format!(
                        "{}: expected an integer or default at entities.tracking-range-y.{key}",path.display())))?)
                };
            }
        }
        Ok(())
    }

    pub(crate) fn scaled(mut self, percent: i32) -> Self {
        let vertical = self.vertical;
        for (_, range) in self.entries() {
            // No observer can receive chunks farther than 32*16 blocks.
            range.horizontal = (i64::from(range.horizontal) * i64::from(percent.clamp(10, 1000))
                / 100)
                .min(512) as i32;
            if !vertical {
                range.vertical = None;
            }
        }
        self
    }
}
