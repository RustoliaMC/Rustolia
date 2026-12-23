//! WorldBorder.TYPE projection. Both the transition duration
//! and warning time are in ticks in this data version. The file stores
//! the diameter at save time and the remaining duration of any transition.
use super::{Dimension, invalid, saved};
use crate::nbt::{Compound, Tag};
use crate::protocol::put_varint;
use std::io;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderState {
    pub center_x: f64,
    pub center_z: f64,
    pub damage_per_block: f64,
    pub safe_zone: f64,
    pub warning_blocks: i32,
    pub warning_time: i32,
    pub size: f64,
    pub lerp_time: i64,
    pub lerp_target: f64,
}

impl BorderState {
    pub(crate) fn write(self, fields: &mut Compound) {
        for (field, value) in [
            ("center_x", self.center_x),
            ("center_z", self.center_z),
            ("damage_per_block", self.damage_per_block),
            ("safe_zone", self.safe_zone),
            ("size", self.size),
            ("lerp_target", self.lerp_target),
        ] {
            fields.insert(field, Tag::Double(value.to_bits()));
        }
        fields.insert("warning_blocks", Tag::Int(self.warning_blocks));
        fields.insert("warning_time", Tag::Int(self.warning_time));
        fields.insert("lerp_time", Tag::Long(self.lerp_time));
    }

    pub(crate) fn edges(self, absolute_limit: i32) -> [[f64; 2]; 2] {
        let max = f64::from(absolute_limit);
        let radius = self.size * 0.5;
        [self.center_x, self.center_z]
            .map(|x| [(x - radius).clamp(-max, max), (x + radius).clamp(-max, max)])
    }

    pub(crate) fn contains_block(self, absolute_limit: i32, [x, _, z]: [i32; 3]) -> bool {
        self.edges(absolute_limit)
            .into_iter()
            .zip([f64::from(x), f64::from(z)])
            .all(|([min, max], axis)| (min..max).contains(&axis))
    }

    pub(crate) fn damage(
        self,
        absolute_limit: i32,
        pos: [f64; 3],
        body: crate::registry::CollisionBox,
    ) -> Option<f32> {
        if self.damage_per_block <= 0. {
            return None;
        }
        let mut distance = f64::INFINITY;
        let mut inside = true;
        for (i, [min, max]) in [0, 2].into_iter().zip(self.edges(absolute_limit)) {
            inside &= body.min[i] >= min && body.max[i] - f64::from(1e-5f32) < max;
            distance = distance.min(pos[i] - min).min(max - pos[i]);
        }
        let excess = -distance - self.safe_zone;
        (!inside && excess > 0.)
            .then(|| ((excess * self.damage_per_block).floor() as i32).max(1) as f32)
    }

    /// Protocol 777 ClientboundInitializeBorderPacket body. The absolute
    /// size limit comes from the server's properties, outside WorldBorder.TYPE.
    pub fn initialize_body(self, absolute_max_size: i32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(54);
        for n in [self.center_x, self.center_z, self.size, self.lerp_target] {
            bytes.extend(n.to_be_bytes());
        }
        let mut ticks = self.lerp_time as u64;
        while ticks >= 128 {
            bytes.push(ticks as u8 | 0x80);
            ticks >>= 7;
        }
        bytes.push(ticks as u8);
        for n in [absolute_max_size, self.warning_blocks, self.warning_time] {
            put_varint(&mut bytes, n as u32 as usize);
        }
        bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldBorder {
    initial_game_time: i64,
    initial: BorderState,
}

impl Default for WorldBorder {
    fn default() -> Self {
        // ServerLevel applies Settings.DEFAULT once even on a fresh world.
        // The uninitialized WorldBorder's warning time of 15 is transient.
        Self {
            initial_game_time: 0,
            initial: BorderState {
                center_x: 0.,
                center_z: 0.,
                damage_per_block: 0.2,
                safe_zone: 5.,
                warning_blocks: 5,
                warning_time: 300,
                size: Self::MAX_SIZE,
                lerp_time: 0,
                lerp_target: Self::MAX_SIZE,
            },
        }
    }
}

impl WorldBorder {
    pub const MAX_SIZE: f64 = 59_999_968.;
    pub const MAX_CENTER_COORDINATE: f64 = 29_999_984.;

    /// Decode the current SavedDataStorage envelope without migrating it.
    pub fn from_nbt(root: &Compound, initial_game_time: i64) -> io::Result<Self> {
        let data = saved::data(root)?;
        let bad = |key: &str| invalid(format!("missing or invalid world border {key}"));
        let double = |key: &str| match data.get(key) {
            Some(&Tag::Double(bits)) if f64::from_bits(bits).is_finite() => {
                Ok(f64::from_bits(bits))
            }
            _ => Err(bad(key)),
        };
        let int = |key: &str| match data.get(key) {
            Some(&Tag::Int(n)) => Ok(n),
            _ => Err(bad(key)),
        };
        let Some(&Tag::Long(lerp_time)) = data.get("lerp_time") else {
            return Err(bad("lerp_time"));
        };
        let mut initial = BorderState {
            center_x: double("center_x")?,
            center_z: double("center_z")?,
            damage_per_block: double("damage_per_block")?,
            safe_zone: double("safe_zone")?,
            warning_blocks: int("warning_blocks")?,
            warning_time: int("warning_time")?,
            size: double("size")?,
            lerp_time,
            lerp_target: double("lerp_target")?,
        };
        if initial.center_x.abs() > Self::MAX_CENTER_COORDINATE
            || initial.center_z.abs() > Self::MAX_CENTER_COORDINATE
        {
            return Err(invalid("world border center outside codec limits"));
        }
        // applyInitialSettings calls setSize for nonpositive durations.
        // lerpSizeBetween also installs a static extent for equal diameters.
        if initial.lerp_time <= 0 || initial.size == initial.lerp_target {
            initial.lerp_time = 0;
            initial.lerp_target = initial.size;
        }
        if initial.size < 0. || initial.lerp_target < 0. {
            return Err(invalid("negative world border diameter"));
        }
        Ok(Self {
            initial_game_time,
            initial,
        })
    }

    pub(crate) fn edited(self, before: BorderState, mut next: BorderState, tick: i64) -> Self {
        if (before.size, before.lerp_target, before.lerp_time)
            == (next.size, next.lerp_target, next.lerp_time)
        {
            next.size = self.initial.size;
            next.lerp_time = self.initial.lerp_time;
            next.lerp_target = self.initial.lerp_target;
            Self {
                initial: next,
                ..self
            }
        } else {
            Self {
                initial: next,
                initial_game_time: tick,
            }
        }
    }

    pub fn initial_game_time(self) -> i64 {
        self.initial_game_time
    }

    /// Estimate one update per elapsed game tick. This does not change
    /// the saved settings and never advances a border on wall-clock time.
    pub fn at(self, game_time: i64) -> BorderState {
        let mut state = self.initial;
        let elapsed = game_time.wrapping_sub(self.initial_game_time).max(0);
        if state.lerp_time == 0 || elapsed == 0 {
            return state;
        }
        if elapsed >= state.lerp_time {
            state.size = state.lerp_target;
            state.lerp_time = 0;
            return state;
        }
        let duration = state.lerp_time as f64;
        state.lerp_time -= elapsed;
        // MovingBorderExtent.calculateSize casts the two operands to
        // double before subtraction. Keep that order for long transitions.
        let progress = (duration - state.lerp_time as f64) / duration;
        state.size = if progress < 1. {
            state.size + progress * (state.lerp_target - state.size)
        } else {
            state.lerp_target
        };
        state
    }
}

impl Dimension {
    pub fn world_border_path(&self) -> PathBuf {
        self.data_dir().join("minecraft/world_border.dat")
    }

    /// Paper stores dimension-local time in its level overrides. Use the
    /// primary metadata time only when there are no overrides.
    pub fn world_border(&self, fallback_game_time: i64) -> io::Result<Option<WorldBorder>> {
        let overrides = self.level_overrides()?;
        self.world_border_at(overrides.map_or(fallback_game_time, |o| o.game_time))
    }

    pub(crate) fn world_border_at(&self, game_time: i64) -> io::Result<Option<WorldBorder>> {
        self.read_small_saved_data(&self.world_border_path())?
            .as_ref()
            .map(|root| WorldBorder::from_nbt(root, game_time))
            .transpose()
    }
}
