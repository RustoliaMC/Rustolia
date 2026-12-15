use std::fmt;
use std::io::{self, Read};
use std::ops::{Add, Neg, Sub};

use super::{Axis, BlockPos, Direction, double_bits, double_hash, double_text, read_bytes, round};

/// A fixed-length vector codec error, including the first complete vector
/// when the input list contains extra elements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorLengthError<V> {
    pub expected: usize,
    pub actual: usize,
    pub partial: Option<V>,
}

impl<V> fmt::Display for VectorLengthError<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "expected {} vector components, got {}",
            self.expected, self.actual
        )
    }
}

impl<V: fmt::Debug> std::error::Error for VectorLengthError<V> {}

fn decode_list<T: Copy, V: From<[T; N]>, const N: usize>(
    values: &[T],
) -> Result<V, VectorLengthError<V>> {
    let prefix = values
        .get(..N)
        .and_then(|prefix| <[T; N]>::try_from(prefix).ok())
        .map(V::from);
    match prefix {
        Some(vector) if values.len() == N => Ok(vector),
        partial => Err(VectorLengthError {
            expected: N,
            actual: values.len(),
            partial,
        }),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self::splat(0.0);
    pub const ONE: Self = Self::splat(1.0);
    pub const UNIT_X: Self = Self::new(1.0, 0.0);
    pub const NEG_UNIT_X: Self = Self::new(-1.0, 0.0);
    pub const UNIT_Y: Self = Self::new(0.0, 1.0);
    pub const NEG_UNIT_Y: Self = Self::new(0.0, -1.0);
    pub const MAX: Self = Self::splat(f32::MAX);
    pub const MIN: Self = Self::splat(f32::from_bits(1));

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub const fn splat(value: f32) -> Self {
        Self::new(value, value)
    }
    pub fn scale(self, scale: f32) -> Self {
        Self::new(self.x * scale, self.y * scale)
    }
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }
    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }
    pub fn distance_squared(self, other: Self) -> f32 {
        (other - self).length_squared()
    }

    pub fn normalized(self) -> Self {
        let distance = self.length();
        if distance < 1.0e-4 {
            Self::ZERO
        } else {
            Self::new(self.x / distance, self.y / distance)
        }
    }

    pub fn negated(self) -> Self {
        -self
    }

    pub fn rotate(self, radians: f64) -> Self {
        let (sin, cos) = lookup_trig(radians);
        Self::new(self.x * cos - self.y * sin, self.y * cos + self.x * sin)
    }

    pub fn java_hash_code(self) -> i32 {
        let bits = |v: f32| {
            (if v.is_nan() {
                f32::NAN.to_bits()
            } else {
                v.to_bits()
            }) as i32
        };
        31i32
            .wrapping_add(bits(self.x))
            .wrapping_mul(31)
            .wrapping_add(bits(self.y))
    }
}

impl From<[f32; 2]> for Vec2 {
    fn from([x, y]: [f32; 2]) -> Self {
        Self::new(x, y)
    }
}
impl From<Vec2> for [f32; 2] {
    fn from(v: Vec2) -> Self {
        [v.x, v.y]
    }
}
impl TryFrom<&[f32]> for Vec2 {
    type Error = VectorLengthError<Self>;
    fn try_from(values: &[f32]) -> Result<Self, Self::Error> {
        decode_list(values)
    }
}
impl Add for Vec2 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}
impl Add<f32> for Vec2 {
    type Output = Self;
    fn add(self, other: f32) -> Self {
        self + Self::splat(other)
    }
}
impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}
impl Neg for Vec2 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Self = Self::splat(0.0);
    pub const X_AXIS: Self = Self::new(1.0, 0.0, 0.0);
    pub const Y_AXIS: Self = Self::new(0.0, 1.0, 0.0);
    pub const Z_AXIS: Self = Self::new(0.0, 0.0, 1.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    pub const fn splat(value: f64) -> Self {
        Self::new(value, value, value)
    }
    pub const fn to_array(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
    pub fn to_f32_array(self) -> [f32; 3] {
        self.to_array().map(|v| v as f32)
    }

    pub fn at_lower_corner_of(pos: BlockPos) -> Self {
        pos.into()
    }
    pub fn at_lower_corner_with_offset(pos: BlockPos, offset: Self) -> Self {
        Self::from(pos) + offset
    }
    pub fn at_center_of(pos: BlockPos) -> Self {
        Self::at_lower_corner_with_offset(pos, Self::splat(0.5))
    }
    pub fn at_center_of_with_y([x, _, z]: BlockPos, y: f64) -> Self {
        Self::new(f64::from(x) + 0.5, y, f64::from(z) + 0.5)
    }
    pub fn at_bottom_center_of(pos: BlockPos) -> Self {
        Self::up_from_bottom_center_of(pos, 0.0)
    }
    pub fn up_from_bottom_center_of(pos: BlockPos, y: f64) -> Self {
        Self::at_lower_corner_with_offset(pos, Self::new(0.5, y, 0.5))
    }

    pub fn vector_to(self, other: Self) -> Self {
        Self::new(other.x - self.x, other.y - self.y, other.z - self.z)
    }

    pub fn normalize(self) -> Self {
        let distance = self.length();
        if distance < f64::from(1.0e-5f32) {
            Self::ZERO
        } else {
            Self::new(self.x / distance, self.y / distance, self.z / distance)
        }
    }

    pub fn dot(self, v: Self) -> f64 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }
    pub fn cross(self, v: Self) -> Self {
        Self::new(
            self.y * v.z - self.z * v.y,
            self.z * v.x - self.x * v.z,
            self.x * v.y - self.y * v.x,
        )
    }

    pub fn closer_than(self, other: Self, distance: f64) -> bool {
        self.distance_squared(other) < distance * distance
    }
    pub fn closer_than_horizontal_vertical(
        self,
        other: Self,
        horizontal: f64,
        vertical: f64,
    ) -> bool {
        let delta = self.vector_to(other);
        delta.horizontal_distance_squared() < horizontal * horizontal && delta.y.abs() < vertical
    }
    pub fn distance(self, other: Self) -> f64 {
        self.vector_to(other).length()
    }
    pub fn distance_squared(self, other: Self) -> f64 {
        self.vector_to(other).length_squared()
    }
    pub fn scale(self, scale: f64) -> Self {
        self.multiply(Self::splat(scale))
    }
    pub fn reverse(self) -> Self {
        self.scale(-1.0)
    }
    pub fn multiply(self, scale: Self) -> Self {
        Self::new(self.x * scale.x, self.y * scale.y, self.z * scale.z)
    }
    pub fn horizontal(self) -> Self {
        Self::new(self.x, 0.0, self.z)
    }

    pub fn offset_random(self, mut next_float: impl FnMut() -> f32, offset: f32) -> Self {
        self + Self::from(std::array::from_fn(|_| (next_float() - 0.5) * offset))
    }
    pub fn offset_random_xz(self, mut next_float: impl FnMut() -> f32, offset: f32) -> Self {
        self + Self::from([
            (next_float() - 0.5) * offset,
            0.0,
            (next_float() - 0.5) * offset,
        ])
    }

    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }
    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }
    pub fn horizontal_distance(self) -> f64 {
        self.horizontal_distance_squared().sqrt()
    }
    pub fn horizontal_distance_squared(self) -> f64 {
        self.x * self.x + self.z * self.z
    }
    pub fn java_hash_code(self) -> i32 {
        self.to_array().into_iter().fold(0i32, |hash, value| {
            hash.wrapping_mul(31).wrapping_add(double_hash(value))
        })
    }
    pub fn lerp(self, other: Self, amount: f64) -> Self {
        self + self.vector_to(other).scale(amount)
    }

    pub fn x_rot(self, radians: f32) -> Self {
        let (sin, cos) = trig_f64(radians);
        Self::new(
            self.x,
            self.y * cos + self.z * sin,
            self.z * cos - self.y * sin,
        )
    }
    pub fn y_rot(self, radians: f32) -> Self {
        let (sin, cos) = trig_f64(radians);
        Self::new(
            self.x * cos + self.z * sin,
            self.y,
            self.z * cos - self.x * sin,
        )
    }
    pub fn z_rot(self, radians: f32) -> Self {
        let (sin, cos) = trig_f64(radians);
        Self::new(
            self.x * cos + self.y * sin,
            self.y * cos - self.x * sin,
            self.z,
        )
    }
    pub fn rotate_clockwise_90(self) -> Self {
        Self::new(-self.z, self.y, self.x)
    }

    /// Rotation stores pitch first and yaw second, both in degrees.
    pub fn direction_from_rotation(rotation: Vec2) -> Self {
        const DEG: f32 = std::f32::consts::PI / 180.0;
        let (yaw_sin, yaw_cos) =
            crate::physics::sin_cos_radians(-rotation.y * DEG - std::f32::consts::PI);
        let (pitch_sin, pitch_cos) = crate::physics::sin_cos_radians(-rotation.x * DEG);
        Self::from([yaw_sin * -pitch_cos, pitch_sin, yaw_cos * -pitch_cos])
    }

    pub fn rotation(self) -> Vec2 {
        const RAD: f32 = 180.0 / std::f32::consts::PI;
        Vec2::new(
            (-self.y / self.length()).asin() as f32 * RAD,
            (-self.x).atan2(self.z) as f32 * RAD,
        )
    }

    pub fn align(mut self, axes: impl IntoIterator<Item = Axis>) -> Self {
        for axis in axes {
            self = self.with(axis, f64::from(self.get(axis).floor() as i32));
        }
        self
    }
    pub const fn get(self, axis: Axis) -> f64 {
        self.to_array()[axis.index()]
    }
    pub fn with(self, axis: Axis, value: f64) -> Self {
        let mut values = self.to_array();
        values[axis.index()] = value;
        values.into()
    }
    pub fn relative(self, direction: Direction, distance: f64) -> Self {
        self + Self::from(direction.step()).scale(distance)
    }
    pub fn projected_on(self, onto: Self) -> Self {
        let length = onto.length_squared();
        if length == 0.0 {
            onto
        } else {
            onto.scale(self.dot(onto)).scale(1.0 / length)
        }
    }
    pub fn is_finite(self) -> bool {
        self.to_array().into_iter().all(f64::is_finite)
    }

    pub fn read_stream(input: &mut impl Read) -> io::Result<Self> {
        Ok(Self::new(
            f64::from_be_bytes(read_bytes(input)?),
            f64::from_be_bytes(read_bytes(input)?),
            f64::from_be_bytes(read_bytes(input)?),
        ))
    }

    pub fn write_stream(self, output: &mut Vec<u8>) {
        for value in self.to_array() {
            output.extend(value.to_be_bytes());
        }
    }

    pub fn read_lp_stream(input: &mut impl Read) -> io::Result<Self> {
        let [low] = read_bytes(input)?;
        if low == 0 {
            return Ok(Self::ZERO);
        }
        let [middle] = read_bytes(input)?;
        let high = u32::from_be_bytes(read_bytes(input)?);
        let bits = (u64::from(high) << 16) | (u64::from(middle) << 8) | u64::from(low);
        let mut scale = u64::from(low & 3);
        if low & 4 != 0 {
            scale |= u64::from(crate::protocol::varint(input, 5)?) << 2;
        }
        let unpack = |shift: u32| {
            ((((bits >> shift) & 32767u64).min(32766) as f64 * 2.0) / 32766.0 - 1.0) * scale as f64
        };
        Ok(Self::new(unpack(3), unpack(18), unpack(33)))
    }

    pub fn write_lp_stream(self, output: &mut Vec<u8>) {
        const LIMIT: f64 = 17_179_869_183.0;
        let values = self.to_array().map(|v| {
            if v.is_nan() {
                0.0
            } else {
                v.clamp(-LIMIT, LIMIT)
            }
        });
        let length = values.into_iter().map(f64::abs).fold(0.0, f64::max);
        if length < 3.051944088384301e-5 {
            output.push(0);
            return;
        }
        let scale = length.ceil() as u64;
        let markers = (scale & 3) | if scale > 3 { 4 } else { 0 };
        let [x, y, z] = values.map(|v| round((v / scale as f64 * 0.5 + 0.5) * 32766.0) as u64);
        let bits = markers | (x << 3) | (y << 18) | (z << 33);
        output.extend([bits as u8, (bits >> 8) as u8]);
        output.extend(((bits >> 16) as u32).to_be_bytes());
        if scale > 3 {
            crate::protocol::put_varint(output, (scale >> 2) as usize);
        }
    }
}

fn lookup_trig(radians: f64) -> (f32, f32) {
    const SCALE: f64 = 10430.378350470453;
    let index = radians * SCALE;
    let sample = |i: f64| (f64::from(i as i64 as u16) / SCALE).sin() as f32;
    (sample(index), sample(index + 16_384.0))
}

fn trig_f64(radians: f32) -> (f64, f64) {
    let (sin, cos) = crate::physics::sin_cos_radians(radians);
    (f64::from(sin), f64::from(cos))
}

impl From<[f64; 3]> for Vec3 {
    fn from([x, y, z]: [f64; 3]) -> Self {
        Self::new(x, y, z)
    }
}
impl From<[f32; 3]> for Vec3 {
    fn from(v: [f32; 3]) -> Self {
        v.map(f64::from).into()
    }
}
impl From<BlockPos> for Vec3 {
    fn from(v: BlockPos) -> Self {
        v.map(f64::from).into()
    }
}
impl From<Vec3> for [f64; 3] {
    fn from(v: Vec3) -> Self {
        v.to_array()
    }
}
impl TryFrom<&[f64]> for Vec3 {
    type Error = VectorLengthError<Self>;
    fn try_from(values: &[f64]) -> Result<Self, Self::Error> {
        decode_list(values)
    }
}
impl PartialEq for Vec3 {
    fn eq(&self, other: &Self) -> bool {
        self.to_array().map(double_bits) == other.to_array().map(double_bits)
    }
}
impl Eq for Vec3 {}
impl fmt::Display for Vec3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "({}, {}, {})",
            double_text(self.x),
            double_text(self.y),
            double_text(self.z)
        )
    }
}
impl Add for Vec3 {
    type Output = Self;
    fn add(self, v: Self) -> Self {
        Self::new(self.x + v.x, self.y + v.y, self.z + v.z)
    }
}
impl Add<f64> for Vec3 {
    type Output = Self;
    fn add(self, value: f64) -> Self {
        self + Self::splat(value)
    }
}
impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, v: Self) -> Self {
        self + -v
    }
}
impl Sub<f64> for Vec3 {
    type Output = Self;
    fn sub(self, value: f64) -> Self {
        self - Self::splat(value)
    }
}
impl Neg for Vec3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}
