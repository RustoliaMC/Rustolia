//! Minecraft vectors, hit results, and voxel geometry.
mod aabb;
mod hit;
pub mod shapes;
mod vec;

pub use aabb::{Aabb, Aabb as AABB, AabbBuilder};
pub use hit::{BlockHitResult, EntityHitResult, HitResult, HitType};
pub use vec::{Vec2, Vec3, VectorLengthError};

pub use crate::physics::EPSILON;
pub type BlockPos = [i32; 3];

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % 3]
    }

    pub const fn previous(self) -> Self {
        Self::ALL[(self.index() + 2) % 3]
    }
}

/// Direction order and IDs used by the block-hit stream codec.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Direction {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    pub const fn axis(self) -> Axis {
        match self {
            Self::Down | Self::Up => Axis::Y,
            Self::North | Self::South => Axis::Z,
            Self::West | Self::East => Axis::X,
        }
    }

    pub const fn is_positive(self) -> bool {
        matches!(self, Self::Up | Self::South | Self::East)
    }

    pub const fn from_axis(axis: Axis, positive: bool) -> Self {
        match (axis, positive) {
            (Axis::X, false) => Self::West,
            (Axis::X, true) => Self::East,
            (Axis::Y, false) => Self::Down,
            (Axis::Y, true) => Self::Up,
            (Axis::Z, false) => Self::North,
            (Axis::Z, true) => Self::South,
        }
    }

    pub const fn opposite(self) -> Self {
        Self::from_axis(self.axis(), !self.is_positive())
    }

    pub const fn step(self) -> BlockPos {
        let mut step = [0; 3];
        step[self.axis().index()] = if self.is_positive() { 1 } else { -1 };
        step
    }

    pub fn approximate_nearest(vector: Vec3) -> Self {
        let [x, y, z] = vector.to_f32_array();
        let mut direction = Self::North;
        let mut best = f32::from_bits(1);
        for candidate in Self::ALL {
            let [dx, dy, dz] = candidate.step().map(|v| v as f32);
            let score = x * dx + y * dy + z * dz;
            if score > best {
                (direction, best) = (candidate, score);
            }
        }
        direction
    }
}

// Java Math.min/max propagate NaN and sort negative zero before positive zero.
fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || a > b || (a == b && a.is_sign_positive()) {
        a
    } else {
        b
    }
}

fn double_bits(value: f64) -> u64 {
    if value.is_nan() {
        f64::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

fn double_hash(value: f64) -> i32 {
    let bits = double_bits(value);
    (bits ^ (bits >> 32)) as i32
}

fn double_text(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    if value == 0.0 || (1.0e-3..1.0e7).contains(&value.abs()) {
        let mut decimal = value.to_string();
        if !decimal.contains('.') {
            decimal.push_str(".0");
        }
        return decimal;
    }

    let mut scientific = format!("{value:e}");
    if !scientific.contains('.') {
        scientific = format!("{value:.1e}");
    }
    scientific.replace('e', "E")
}

// Adding 0.5 directly can round a value just below a half-integer upwards.
fn round(value: f64) -> i64 {
    let floor = value.floor();
    (if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }) as i64
}

fn read_bytes<const N: usize>(input: &mut impl std::io::Read) -> std::io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}
