//! Bukkit coordinate and rotation arithmetic.

use super::Location;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct BlockPosition {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FinePosition {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

// Java record equality distinguishes signed zero and canonicalizes NaNs.
fn double_bits(value: f64) -> u64 {
    if value.is_nan() {
        f64::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

pub const BLOCK_ZERO: BlockPosition = BlockPosition::new(0, 0, 0);
pub const FINE_ZERO: FinePosition = FinePosition::new(0.0, 0.0, 0.0);

/// Matches Bukkit's narrowing conversion and signed-bit correction, including
/// overflow wrapping and non-finite inputs.
pub fn block_coordinate(value: f64) -> i32 {
    let truncated = value as i32;
    if f64::from(truncated) == value {
        truncated
    } else {
        truncated.wrapping_sub((value.to_bits() >> 63) as i32)
    }
}

pub trait Position: Copy {
    fn to_fine(self) -> FinePosition;
    fn to_block(self) -> BlockPosition;
    fn is_block(self) -> bool;
    fn offset_blocks(self, x: i32, y: i32, z: i32) -> Self;
    fn block_x(self) -> i32 {
        self.to_block().x
    }
    fn block_y(self) -> i32 {
        self.to_block().y
    }
    fn block_z(self) -> i32 {
        self.to_block().z
    }
    fn x(self) -> f64 {
        self.to_fine().x
    }
    fn y(self) -> f64 {
        self.to_fine().y
    }
    fn z(self) -> f64 {
        self.to_fine().z
    }
    fn is_fine(self) -> bool {
        !self.is_block()
    }
    fn is_finite(self) -> bool {
        self.to_vector().into_iter().all(f64::is_finite)
    }
    fn offset(self, x: f64, y: f64, z: f64) -> FinePosition {
        self.to_fine().offset(x, y, z)
    }
    fn to_center(self) -> FinePosition {
        self.to_block().offset(0.5, 0.5, 0.5)
    }
    fn to_vector(self) -> [f64; 3] {
        [self.x(), self.y(), self.z()]
    }
    fn to_location<W>(self, world: W) -> Location<W> {
        Location {
            world,
            position: self.to_fine(),
            rotation: Rotation::default(),
        }
    }
}

impl BlockPosition {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
    pub fn from_location<W>(location: &Location<W>) -> Self {
        location.position.to_block()
    }
    pub fn offset_direction(self, direction: [i32; 3], distance: i32) -> Self {
        let [x, y, z] = direction.map(|step| step.wrapping_mul(distance));
        self.offset_blocks(x, y, z)
    }
    pub fn offset_axis(self, axis: Axis, amount: i32) -> Self {
        match axis {
            Axis::X => self.offset_blocks(amount, 0, 0),
            Axis::Y => self.offset_blocks(0, amount, 0),
            Axis::Z => self.offset_blocks(0, 0, amount),
        }
    }
    pub const fn chunk(self) -> (i32, i32) {
        (self.x >> 4, self.z >> 4)
    }
    pub fn offset(self, x: f64, y: f64, z: f64) -> FinePosition {
        FinePosition::new(
            f64::from(self.x) + x,
            f64::from(self.y) + y,
            f64::from(self.z) + z,
        )
    }
}

impl Position for BlockPosition {
    fn to_fine(self) -> FinePosition {
        FinePosition::new(self.x.into(), self.y.into(), self.z.into())
    }
    fn to_block(self) -> Self {
        self
    }
    fn is_block(self) -> bool {
        true
    }
    fn offset_blocks(self, x: i32, y: i32, z: i32) -> Self {
        Self::new(
            self.x.wrapping_add(x),
            self.y.wrapping_add(y),
            self.z.wrapping_add(z),
        )
    }
    fn offset(self, x: f64, y: f64, z: f64) -> FinePosition {
        self.offset(x, y, z)
    }
}

impl FinePosition {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    pub fn from_location<W>(location: &Location<W>) -> Self {
        location.position
    }
    pub fn offset(self, x: f64, y: f64, z: f64) -> Self {
        if x == 0.0 && y == 0.0 && z == 0.0 {
            self
        } else {
            Self::new(self.x + x, self.y + y, self.z + z)
        }
    }
}

impl Position for FinePosition {
    fn to_fine(self) -> Self {
        self
    }
    fn to_block(self) -> BlockPosition {
        BlockPosition::new(
            block_coordinate(self.x),
            block_coordinate(self.y),
            block_coordinate(self.z),
        )
    }
    fn is_block(self) -> bool {
        false
    }
    fn offset_blocks(self, x: i32, y: i32, z: i32) -> Self {
        self.offset(x.into(), y.into(), z.into())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Angle {
    degrees: f32,
    relative: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonFiniteAngle;

impl Angle {
    pub fn absolute(degrees: f32) -> Result<Self, NonFiniteAngle> {
        Self::new(degrees, false)
    }
    pub fn relative(degrees: f32) -> Result<Self, NonFiniteAngle> {
        Self::new(degrees, true)
    }
    fn new(degrees: f32, relative: bool) -> Result<Self, NonFiniteAngle> {
        if degrees.is_finite() {
            Ok(Self { degrees, relative })
        } else {
            Err(NonFiniteAngle)
        }
    }
    pub const fn degrees(self) -> f32 {
        self.degrees
    }
    pub const fn is_relative(self) -> bool {
        self.relative
    }
}

/// Paper's rotation factory stores raw values. Location normalization is explicit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rotation {
    pub yaw: f32,
    pub pitch: f32,
}

impl Rotation {
    pub const fn new(yaw: f32, pitch: f32) -> Self {
        Self { yaw, pitch }
    }
    pub fn normalized(self) -> Self {
        Self::new(normalize_yaw(self.yaw), normalize_pitch(self.pitch))
    }
}

pub fn normalize_yaw(yaw: f32) -> f32 {
    let yaw = yaw % 360.0;
    if yaw >= 180.0 {
        yaw - 360.0
    } else if yaw < -180.0 {
        yaw + 360.0
    } else {
        yaw
    }
}

pub fn normalize_pitch(pitch: f32) -> f32 {
    pitch.clamp(-90.0, 90.0)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Rotations {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Rotations {
    pub const ZERO: Self = Self::of_degrees(0.0, 0.0, 0.0);
    pub const fn of_degrees(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    pub const fn with_x(self, x: f64) -> Self {
        Self { x, ..self }
    }
    pub const fn with_y(self, y: f64) -> Self {
        Self { y, ..self }
    }
    pub const fn with_z(self, z: f64) -> Self {
        Self { z, ..self }
    }
    pub fn add(self, x: f64, y: f64, z: f64) -> Self {
        Self::of_degrees(self.x + x, self.y + y, self.z + z)
    }
    pub fn subtract(self, x: f64, y: f64, z: f64) -> Self {
        self.add(-x, -y, -z)
    }
}

fn float_bits(value: f32) -> u32 {
    if value.is_nan() {
        f32::NAN.to_bits()
    } else {
        value.to_bits()
    }
}

macro_rules! java_record_equality {
    ($record:ty, $bits:ident, $($field:ident),+) => {
        impl PartialEq for $record {
            fn eq(&self, other: &Self) -> bool {
                $($bits(self.$field) == $bits(other.$field))&&+
            }
        }
        impl Eq for $record {}
        impl Hash for $record {
            fn hash<H: Hasher>(&self, state: &mut H) {
                $($bits(self.$field).hash(state);)+
            }
        }
    };
}

impl PartialEq for Angle {
    fn eq(&self, other: &Self) -> bool {
        float_bits(self.degrees) == float_bits(other.degrees) && self.relative == other.relative
    }
}
impl Eq for Angle {}
impl Hash for Angle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        float_bits(self.degrees).hash(state);
        self.relative.hash(state);
    }
}

java_record_equality!(Rotation, float_bits, yaw, pitch);
java_record_equality!(Rotations, double_bits, x, y, z);
java_record_equality!(FinePosition, double_bits, x, y, z);
