use std::collections::BTreeMap;
use std::ops::{Add, Div, Mul, Sub};

use super::NumberConversions;

#[derive(Clone, Copy, Debug, Default)]
pub struct Vector {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vector {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const EPSILON: f64 = 0.000001;

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub const fn components(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }

    pub fn block_coordinates(self) -> [i32; 3] {
        self.components().map(NumberConversions::floor)
    }

    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    pub fn distance_squared(self, other: Self) -> f64 {
        (self - other).length_squared()
    }

    pub fn distance(self, other: Self) -> f64 {
        self.distance_squared(other).sqrt()
    }

    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn midpoint(self, other: Self) -> Self {
        (self + other) * 0.5
    }

    pub fn normalize(self) -> Option<Self> {
        let length = self.length();
        (length > 0.0 && length.is_finite()).then(|| self / length)
    }

    pub fn normalize_zeros(self) -> Self {
        Self::from(
            self.components()
                .map(|value| if value == 0.0 { 0.0 } else { value }),
        )
    }

    pub fn is_zero(self) -> bool {
        self.components().iter().all(|&value| value == 0.0)
    }

    pub fn is_normalized(self) -> bool {
        (self.length_squared() - 1.0).abs() < Self::EPSILON
    }

    pub fn is_finite(self) -> bool {
        self.components().iter().all(|value| value.is_finite())
    }

    pub fn angle(self, other: Self) -> f32 {
        (self.dot(other) / (self.length() * other.length()))
            .clamp(-1.0, 1.0)
            .acos() as f32
    }

    pub fn is_in_aabb(self, min: Self, max: Self) -> bool {
        self.x >= min.x
            && self.x <= max.x
            && self.y >= min.y
            && self.y <= max.y
            && self.z >= min.z
            && self.z <= max.z
    }

    pub fn is_in_sphere(self, origin: Self, radius: f64) -> bool {
        self.distance_squared(origin) <= radius * radius
    }

    pub fn rotate_around_x(self, angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self::new(
            self.x,
            cos * self.y - sin * self.z,
            sin * self.y + cos * self.z,
        )
    }

    pub fn rotate_around_y(self, angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self::new(
            cos * self.x + sin * self.z,
            self.y,
            -sin * self.x + cos * self.z,
        )
    }

    pub fn rotate_around_z(self, angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self::new(
            cos * self.x - sin * self.y,
            sin * self.x + cos * self.y,
            self.z,
        )
    }

    pub fn rotate_around_axis(self, axis: Self, angle: f64) -> Option<Self> {
        let axis = if axis.is_normalized() {
            axis
        } else {
            axis.normalize()?
        };
        Some(self.rotate_around_non_unit_axis(axis, angle))
    }

    pub fn rotate_around_non_unit_axis(self, axis: Self, angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        (axis * self.dot(axis)) * (1.0 - cos) + self * cos + axis.cross(self) * sin
    }

    pub fn min(self, other: Self) -> Self {
        Self::new(
            self.x.min(other.x),
            self.y.min(other.y),
            self.z.min(other.z),
        )
    }

    pub fn max(self, other: Self) -> Self {
        Self::new(
            self.x.max(other.x),
            self.y.max(other.y),
            self.z.max(other.z),
        )
    }

    pub fn serialize(self) -> BTreeMap<String, f64> {
        [("x", self.x), ("y", self.y), ("z", self.z)]
            .map(|(key, value)| (key.to_owned(), value))
            .into()
    }

    pub fn deserialize(fields: &BTreeMap<String, f64>) -> Self {
        Self::from(["x", "y", "z"].map(|key| fields.get(key).copied().unwrap_or_default()))
    }
}

impl From<[f64; 3]> for Vector {
    fn from([x, y, z]: [f64; 3]) -> Self {
        Self::new(x, y, z)
    }
}

impl PartialEq for Vector {
    fn eq(&self, other: &Self) -> bool {
        (*self - *other)
            .components()
            .iter()
            .all(|delta| delta.abs() < Self::EPSILON)
    }
}

macro_rules! vector_operator {
    ($trait:ident, $method:ident, $operator:tt) => {
        impl $trait for Vector {
            type Output = Self;
            fn $method(self, other: Self) -> Self {
                Self::new(self.x $operator other.x, self.y $operator other.y, self.z $operator other.z)
            }
        }
    };
}

vector_operator!(Add, add, +);
vector_operator!(Sub, sub, -);
vector_operator!(Mul, mul, *);
vector_operator!(Div, div, /);

impl Mul<f64> for Vector {
    type Output = Self;
    fn mul(self, scale: f64) -> Self {
        Self::new(self.x * scale, self.y * scale, self.z * scale)
    }
}

impl Div<f64> for Vector {
    type Output = Self;
    fn div(self, scale: f64) -> Self {
        Self::new(self.x / scale, self.y / scale, self.z / scale)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BlockVector(pub Vector);

impl BlockVector {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self(Vector::new(x, y, z))
    }

    pub fn coordinates(self) -> [i32; 3] {
        self.0.block_coordinates()
    }
}

impl PartialEq for BlockVector {
    fn eq(&self, other: &Self) -> bool {
        self.0.components().map(|value| value as i32)
            == other.0.components().map(|value| value as i32)
    }
}

impl Eq for BlockVector {}

impl std::hash::Hash for BlockVector {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.components().map(|value| value as i32).hash(state);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockFace {
    West,
    East,
    Down,
    Up,
    North,
    South,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RayTraceResult<B = (), E = ()> {
    pub hit_position: Vector,
    pub hit_face: Option<BlockFace>,
    pub hit_block: Option<B>,
    pub hit_entity: Option<E>,
}

impl<B, E> RayTraceResult<B, E> {
    pub fn new(
        hit_position: Vector,
        hit_face: Option<BlockFace>,
        hit_block: Option<B>,
        hit_entity: Option<E>,
    ) -> Self {
        Self {
            hit_position,
            hit_face,
            hit_block,
            hit_entity,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BoundingBox {
    min: Vector,
    max: Vector,
}

impl PartialEq for BoundingBox {
    fn eq(&self, other: &Self) -> bool {
        self.min.components().map(f64::to_bits) == other.min.components().map(f64::to_bits)
            && self.max.components().map(f64::to_bits) == other.max.components().map(f64::to_bits)
    }
}

impl BoundingBox {
    pub fn new(first: Vector, second: Vector) -> Option<Self> {
        (first.is_finite() && second.is_finite()).then(|| Self {
            min: first.min(second),
            max: first.max(second),
        })
    }

    pub fn from_block(block: [i32; 3]) -> Self {
        let min = Vector::from(block.map(f64::from));
        Self {
            min,
            max: min + Vector::new(1.0, 1.0, 1.0),
        }
    }

    pub fn from_center(center: Vector, half_extent: Vector) -> Option<Self> {
        Self::new(center - half_extent, center + half_extent)
    }

    pub const fn min(self) -> Vector {
        self.min
    }
    pub const fn max(self) -> Vector {
        self.max
    }
    pub fn dimensions(self) -> Vector {
        self.max - self.min
    }
    pub fn center(self) -> Vector {
        self.min + self.dimensions() * 0.5
    }
    pub fn volume(self) -> f64 {
        let size = self.dimensions();
        size.x * size.y * size.z
    }

    pub fn contains(self, point: Vector) -> bool {
        point.x >= self.min.x
            && point.x < self.max.x
            && point.y >= self.min.y
            && point.y < self.max.y
            && point.z >= self.min.z
            && point.z < self.max.z
    }

    pub fn contains_box(self, other: Self) -> bool {
        other.min.is_in_aabb(self.min, self.max) && other.max.is_in_aabb(self.min, self.max)
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.min.x < other.max.x
            && self.max.x > other.min.x
            && self.min.y < other.max.y
            && self.max.y > other.min.y
            && self.min.z < other.max.z
            && self.max.z > other.min.z
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn union_point(self, point: Vector) -> Option<Self> {
        Some(self.union(Self::new(point, point)?))
    }

    pub fn intersection(self, other: Self) -> Option<Self> {
        self.overlaps(other).then(|| Self {
            min: self.min.max(other.min),
            max: self.max.min(other.max),
        })
    }

    pub fn shift(self, by: Vector) -> Option<Self> {
        Self::new(self.min + by, self.max + by)
    }

    pub fn expand(self, negative: Vector, positive: Vector) -> Option<Self> {
        let mut min = (self.min - negative).components();
        let mut max = (self.max + positive).components();
        for (axis, center) in self.center().components().into_iter().enumerate() {
            if min[axis] > max[axis] {
                let limit = center.clamp(max[axis], min[axis]);
                min[axis] = limit;
                max[axis] = limit;
            }
        }
        Self::new(min.into(), max.into())
    }

    pub fn expand_uniform(self, amount: Vector) -> Option<Self> {
        self.expand(amount, amount)
    }

    pub fn expand_directional(self, direction: Vector, expansion: f64) -> Option<Self> {
        if !direction.is_finite() || !expansion.is_finite() {
            return None;
        }
        self.expand(
            Vector::ZERO.max(direction * -1.0) * expansion,
            Vector::ZERO.max(direction) * expansion,
        )
    }

    pub fn serialize(self) -> BTreeMap<String, f64> {
        ["minX", "minY", "minZ", "maxX", "maxY", "maxZ"]
            .into_iter()
            .zip(
                self.min
                    .components()
                    .into_iter()
                    .chain(self.max.components()),
            )
            .map(|(key, value)| (key.to_owned(), value))
            .collect()
    }

    pub fn deserialize(fields: &BTreeMap<String, f64>) -> Option<Self> {
        let coordinate = |key| fields.get(key).copied().unwrap_or_default();
        Self::new(
            Vector::new(coordinate("minX"), coordinate("minY"), coordinate("minZ")),
            Vector::new(coordinate("maxX"), coordinate("maxY"), coordinate("maxZ")),
        )
    }

    pub fn ray_trace(
        self,
        start: Vector,
        direction: Vector,
        max_distance: f64,
    ) -> Option<RayTraceResult> {
        if !start.is_finite() || !direction.is_finite() || max_distance < 0.0 {
            return None;
        }
        let direction = direction.normalize_zeros().normalize()?;
        let slab = |min: f64, max: f64, origin: f64, step: f64, low, high| {
            let reciprocal = 1.0 / step;
            if step >= 0.0 {
                (
                    (min - origin) * reciprocal,
                    (max - origin) * reciprocal,
                    low,
                    high,
                )
            } else {
                (
                    (max - origin) * reciprocal,
                    (min - origin) * reciprocal,
                    high,
                    low,
                )
            }
        };
        let (mut near, mut far, mut entry_face, mut exit_face) = slab(
            self.min.x,
            self.max.x,
            start.x,
            direction.x,
            BlockFace::West,
            BlockFace::East,
        );
        for (low, high, low_face, high_face) in [
            slab(
                self.min.y,
                self.max.y,
                start.y,
                direction.y,
                BlockFace::Down,
                BlockFace::Up,
            ),
            slab(
                self.min.z,
                self.max.z,
                start.z,
                direction.z,
                BlockFace::North,
                BlockFace::South,
            ),
        ] {
            if near > high || far < low {
                return None;
            }
            if low > near {
                (near, entry_face) = (low, low_face);
            }
            if high < far {
                (far, exit_face) = (high, high_face);
            }
        }
        if far < 0.0 || near > max_distance {
            return None;
        }
        let (distance, face) = if near < 0.0 {
            (far, exit_face)
        } else {
            (near, entry_face)
        };
        Some(RayTraceResult::new(
            start + direction * distance,
            Some(face),
            None,
            None,
        ))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EulerAngle {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl EulerAngle {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    pub fn with_x(self, x: f64) -> Self {
        Self { x, ..self }
    }
    pub fn with_y(self, y: f64) -> Self {
        Self { y, ..self }
    }
    pub fn with_z(self, z: f64) -> Self {
        Self { z, ..self }
    }
}

impl Add for EulerAngle {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for EulerAngle {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quaternion(pub [f32; 4]);

impl Quaternion {
    pub const IDENTITY: Self = Self([0.0, 0.0, 0.0, 1.0]);

    pub fn from_axis_angle(axis: [f32; 3], radians: f32) -> Self {
        let (sin, cos) = (radians * 0.5).sin_cos();
        let [x, y, z] = axis;
        Self([x * sin, y * sin, z * sin, cos])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transformation {
    pub translation: [f32; 3],
    pub left_rotation: Quaternion,
    pub scale: [f32; 3],
    pub right_rotation: Quaternion,
}

impl Default for Transformation {
    fn default() -> Self {
        Self {
            translation: [0.0; 3],
            left_rotation: Quaternion::IDENTITY,
            scale: [1.0; 3],
            right_rotation: Quaternion::IDENTITY,
        }
    }
}

pub trait VoxelShape {
    fn bounding_boxes(&self) -> &[BoundingBox];

    fn overlaps(&self, query: BoundingBox) -> bool {
        self.bounding_boxes()
            .iter()
            .any(|bounds| bounds.overlaps(query))
    }
}

impl VoxelShape for Vec<BoundingBox> {
    fn bounding_boxes(&self) -> &[BoundingBox] {
        self
    }
}
