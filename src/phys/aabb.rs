use std::borrow::Borrow;
use std::fmt;

use crate::registry::CollisionBox;

use super::{
    Axis, BlockHitResult, BlockPos, Direction, EPSILON, Vec3, double_bits, double_hash,
    double_text, max, min,
};

#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub fn new(a: [f64; 3], b: [f64; 3]) -> Self {
        Self {
            min: std::array::from_fn(|i| min(a[i], b[i])),
            max: std::array::from_fn(|i| max(a[i], b[i])),
        }
    }

    pub fn from_points(a: Vec3, b: Vec3) -> Self {
        Self::new(a.into(), b.into())
    }

    pub fn from_block(pos: BlockPos) -> Self {
        Self::from_points(pos.into(), pos.map(|v| v.wrapping_add(1)).into())
    }

    pub fn unit_cube_from_lower_corner(pos: Vec3) -> Self {
        Self::from_points(pos, pos + 1.0)
    }

    pub fn from_inclusive_blocks(min: BlockPos, max: BlockPos) -> Self {
        Self::from_points(min.into(), max.map(|v| v.wrapping_add(1)).into())
    }

    pub fn encapsulating_full_blocks(a: BlockPos, b: BlockPos) -> Self {
        Self::from_inclusive_blocks(
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        )
    }

    pub fn min(self, axis: Axis) -> f64 {
        self.min[axis.index()]
    }
    pub fn max(self, axis: Axis) -> f64 {
        self.max[axis.index()]
    }
    pub fn with_min(mut self, axis: Axis, value: f64) -> Self {
        self.min[axis.index()] = value;
        Self::new(self.min, self.max)
    }
    pub fn with_max(mut self, axis: Axis, value: f64) -> Self {
        self.max[axis.index()] = value;
        Self::new(self.min, self.max)
    }

    pub fn contract(self, delta: Vec3) -> Self {
        let delta = delta.to_array();
        Self::new(
            std::array::from_fn(|i| {
                if delta[i] < 0.0 {
                    self.min[i] - delta[i]
                } else {
                    self.min[i]
                }
            }),
            std::array::from_fn(|i| {
                if delta[i] > 0.0 {
                    self.max[i] - delta[i]
                } else {
                    self.max[i]
                }
            }),
        )
    }

    pub fn expand_towards(self, delta: Vec3) -> Self {
        let delta = delta.to_array();
        Self::new(
            std::array::from_fn(|i| {
                if delta[i] < 0.0 {
                    self.min[i] + delta[i]
                } else {
                    self.min[i]
                }
            }),
            std::array::from_fn(|i| {
                if delta[i] > 0.0 {
                    self.max[i] + delta[i]
                } else {
                    self.max[i]
                }
            }),
        )
    }

    pub fn inflate(self, by: Vec3) -> Self {
        Self::from_points(self.min_position() - by, self.max_position() + by)
    }
    pub fn deflate(self, by: Vec3) -> Self {
        self.inflate(-by)
    }

    pub fn intersect(self, other: Self) -> Self {
        Self::new(
            std::array::from_fn(|i| max(self.min[i], other.min[i])),
            std::array::from_fn(|i| min(self.max[i], other.max[i])),
        )
    }

    pub fn minmax(self, other: Self) -> Self {
        Self::new(
            std::array::from_fn(|i| min(self.min[i], other.min[i])),
            std::array::from_fn(|i| max(self.max[i], other.max[i])),
        )
    }

    pub fn translated(self, delta: impl Into<Vec3>) -> Self {
        let delta = delta.into();
        Self::from_points(self.min_position() + delta, self.max_position() + delta)
    }

    pub fn intersects(self, other: Self) -> bool {
        self.intersects_bounds(other.min, other.max)
    }

    pub fn intersects_bounds(self, min: [f64; 3], max: [f64; 3]) -> bool {
        (0..3).all(|i| self.min[i] < max[i] && self.max[i] > min[i])
    }

    pub fn intersects_points(self, first: Vec3, second: Vec3) -> bool {
        self.intersects(Self::from_points(first, second))
    }

    pub fn intersects_block(self, pos: BlockPos) -> bool {
        self.intersects_bounds(
            pos.map(f64::from),
            pos.map(|value| f64::from(value.wrapping_add(1))),
        )
    }

    pub(super) fn overlaps_axis(self, other: Self, axis: Axis) -> bool {
        let i = axis.index();
        (self.min[i] - other.max[i]) < -EPSILON && (self.max[i] - other.min[i]) > EPSILON
    }

    pub fn contains(self, position: Vec3) -> bool {
        let point = position.to_array();
        (0..3).all(|i| point[i] >= self.min[i] && point[i] < self.max[i])
    }

    pub fn axis_size(self, axis: Axis) -> f64 {
        self.max(axis) - self.min(axis)
    }
    pub fn size(self) -> f64 {
        (self.axis_size(Axis::X) + self.axis_size(Axis::Y) + self.axis_size(Axis::Z)) / 3.0
    }

    pub fn clip(self, from: Vec3, to: Vec3) -> Option<Vec3> {
        let delta = from.vector_to(to);
        let (_, scale) = self.clip_direction(from, delta, 1.0)?;
        Some(from + delta.scale(scale))
    }

    pub fn clip_bounds(min: [f64; 3], max: [f64; 3], from: Vec3, to: Vec3) -> Option<Vec3> {
        Self { min, max }.clip(from, to)
    }

    /// Return the first entry face strictly between the ray origin and the given scale.
    pub fn clip_direction(
        self,
        from: Vec3,
        delta: Vec3,
        mut scale: f64,
    ) -> Option<(Direction, f64)> {
        let mut face = None;
        for axis in Axis::ALL {
            let component = delta.get(axis);
            let (plane, positive) = if component > EPSILON {
                (self.min(axis), false)
            } else if component < -EPSILON {
                (self.max(axis), true)
            } else {
                continue;
            };

            let t = (plane - from.get(axis)) / component;
            let within = |other: Axis| {
                let p = from.get(other) + t * delta.get(other);
                self.min(other) - EPSILON < p && p < self.max(other) + EPSILON
            };
            if 0.0 < t && t < scale && within(axis.next()) && within(axis.previous()) {
                scale = t;
                face = Some(Direction::from_axis(axis, positive));
            }
        }
        face.map(|face| (face, scale))
    }

    pub fn clip_boxes(
        boxes: impl IntoIterator<Item = impl Borrow<Self>>,
        from: Vec3,
        to: Vec3,
        pos: BlockPos,
    ) -> Option<BlockHitResult> {
        let delta = from.vector_to(to);
        let mut best = None;
        let mut scale = 1.0;
        for bounds in boxes {
            if let Some((face, t)) = bounds
                .borrow()
                .translated(pos)
                .clip_direction(from, delta, scale)
            {
                scale = t;
                best = Some(face);
            }
        }
        Some(BlockHitResult::new(
            from + delta.scale(scale),
            best?,
            pos,
            false,
        ))
    }

    /// Resolve the moving box against this obstacle on one axis.
    pub fn collide(self, axis: Axis, moving: Self, distance: f64) -> f64 {
        if !(moving.overlaps_axis(self, axis.next()) && moving.overlaps_axis(self, axis.previous()))
        {
            return distance;
        }
        if distance >= 0.0 {
            let gap = self.min(axis) - moving.max(axis);
            if gap < -EPSILON {
                distance
            } else {
                min(gap, distance)
            }
        } else {
            let gap = self.max(axis) - moving.min(axis);
            if gap > EPSILON {
                distance
            } else {
                max(gap, distance)
            }
        }
    }

    pub fn collided_along_vector(self, delta: Vec3, boxes: &[Self]) -> bool {
        let from = self.center();
        let to = from + delta;
        let inflate = Vec3::from(Axis::ALL.map(|axis| self.axis_size(axis) * 0.5 - EPSILON));
        boxes.iter().any(|bounds| {
            let inflated = bounds.inflate(inflate);
            inflated.contains(to) || inflated.contains(from) || inflated.clip(from, to).is_some()
        })
    }

    pub fn distance_squared(self, point: Vec3) -> f64 {
        let p = point.to_array();
        let distances: [f64; 3] =
            std::array::from_fn(|i| max(max(self.min[i] - p[i], p[i] - self.max[i]), 0.0));
        Vec3::from(distances).length_squared()
    }

    pub fn distance_squared_to_box(self, other: Self) -> f64 {
        let distances: [f64; 3] = std::array::from_fn(|i| {
            max(
                max(self.min[i] - other.max[i], other.min[i] - self.max[i]),
                0.0,
            )
        });
        Vec3::from(distances).length_squared()
    }

    pub fn has_nan(self) -> bool {
        self.min.into_iter().chain(self.max).any(f64::is_nan)
    }
    pub fn center(self) -> Vec3 {
        self.min_position().lerp(self.max_position(), 0.5)
    }
    pub fn bottom_center(self) -> Vec3 {
        self.center().with(Axis::Y, self.min(Axis::Y))
    }
    pub fn min_position(self) -> Vec3 {
        self.min.into()
    }
    pub fn max_position(self) -> Vec3 {
        self.max.into()
    }
    pub fn of_size(center: Vec3, size: Vec3) -> Self {
        Self::from_points(center - size.scale(0.5), center + size.scale(0.5))
    }
    pub fn next_deflated(self) -> Self {
        Self::new(self.min.map(f64::next_up), self.max.map(f64::next_down))
    }

    pub fn java_hash_code(self) -> i32 {
        self.min
            .into_iter()
            .chain(self.max)
            .fold(0i32, |hash, value| {
                hash.wrapping_mul(31).wrapping_add(double_hash(value))
            })
    }
}

impl From<CollisionBox> for Aabb {
    fn from(bounds: CollisionBox) -> Self {
        Self {
            min: bounds.min,
            max: bounds.max,
        }
    }
}
impl From<Aabb> for CollisionBox {
    fn from(bounds: Aabb) -> Self {
        Self {
            min: bounds.min,
            max: bounds.max,
        }
    }
}
impl PartialEq for Aabb {
    fn eq(&self, other: &Self) -> bool {
        self.min.map(double_bits) == other.min.map(double_bits)
            && self.max.map(double_bits) == other.max.map(double_bits)
    }
}
impl Eq for Aabb {}
impl fmt::Display for Aabb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x, y, z] = self.min.map(double_text);
        let [xx, yy, zz] = self.max.map(double_text);
        write!(f, "AABB[{x}, {y}, {z}] -> [{xx}, {yy}, {zz}]")
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AabbBuilder(Option<Aabb>);

impl AabbBuilder {
    pub fn include(&mut self, point: [f32; 3]) {
        let point = point.map(f64::from);
        let bounds = Aabb::new(point, point);
        self.0 = Some(self.0.map_or(bounds, |current| current.minmax(bounds)));
    }
    pub fn is_defined(&self) -> bool {
        self.0.is_some()
    }
    pub fn build(self) -> Option<Aabb> {
        self.0
    }
}
