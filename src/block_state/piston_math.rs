//! The slab swept by a piston's leading face.

use crate::phys::{Aabb, Direction};

pub struct PistonMath;

impl PistonMath {
    pub fn movement_area(aabb: Aabb, direction: Direction, amount: f64) -> Aabb {
        let axis = direction.axis().index();
        let (face, delta) = if direction.is_positive() {
            (aabb.max[axis], amount)
        } else {
            (aabb.min[axis], -amount)
        };
        // Math.min and Math.max propagate NaN and preserve signed zero.
        let (min, max) = if delta.is_nan() {
            (delta, delta)
        } else if delta.is_sign_negative() {
            (delta, 0.0)
        } else {
            (0.0, delta)
        };
        let (mut lower, mut upper) = (aabb.min, aabb.max);
        lower[axis] = face + min;
        upper[axis] = face + max;
        Aabb::new(lower, upper)
    }
}
