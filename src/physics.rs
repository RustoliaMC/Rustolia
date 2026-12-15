//! Axis-aligned collision resolution used by Moonrise's CollisionUtil.
//! Inputs are world-space bounds. A caller supplies the obstacles for the
//! swept volume, including the headroom of an entity that can step up.
pub(crate) mod free;

use crate::registry::CollisionBox;

// Mth indexes a table of f32 sines with a truncating long cast. The cosine
// offset must be applied before truncation for negative angles near zero.
pub(crate) fn sin_cos_degrees(degrees: f32) -> (f32, f32) {
    sin_cos_radians(degrees * (std::f64::consts::PI / 180.) as f32)
}

pub(crate) fn sin_cos_radians(radians: f32) -> (f32, f32) {
    const SCALE: f64 = 10430.378350470453;
    let angle = f64::from(radians) * SCALE;
    let sample = |i: f64| (f64::from(i as i64 as u16) / SCALE).sin() as f32;
    (sample(angle), sample(angle + 16384.))
}

/// BarrelBlock places the opening opposite the closest axis of the look vector.
pub fn barrel_facing([yaw, pitch]: [f32; 2]) -> &'static str {
    // Opposite of the nearest look direction. Z wins a tie with X,
    // and the nearest horizontal axis wins a tie with Y.
    let (x, z) = sin_cos_degrees(-yaw);
    let (y, scale) = sin_cos_degrees(pitch);
    if y.abs() > x.abs().max(z.abs()) * scale {
        if y < 0. { "down" } else { "up" }
    } else if x.abs() > z.abs() {
        if x > 0. { "west" } else { "east" }
    } else if z > 0. {
        "north"
    } else {
        "south"
    }
}

pub const EPSILON: f64 = 1.0e-7;

/// Player.aiStep expands the current pose, including the vehicle while
/// riding. Keep the same area for the connection's scan and owner check.
#[derive(Clone, Copy, Debug)]
pub struct PickupArea(CollisionBox);

impl PickupArea {
    pub fn new(mut body: CollisionBox) -> Self {
        for (axis, by) in [1., 0.5, 1.].into_iter().enumerate() {
            body.min[axis] -= by;
            body.max[axis] += by;
        }
        Self(body)
    }

    pub(crate) fn mounted(mut body: CollisionBox, vehicle: CollisionBox) -> Self {
        // The riding branch uses minmax and no vertical inflation.
        for (axis, by) in [1., 0., 1.].into_iter().enumerate() {
            body.min[axis] = body.min[axis].min(vehicle.min[axis]) - by;
            body.max[axis] = body.max[axis].max(vehicle.max[axis]) + by;
        }
        Self(body)
    }

    pub fn touches(&self, bounds: &CollisionBox) -> bool {
        self.0.intersects_entity(bounds)
    }
}

impl CollisionBox {
    /// Standing player dimensions originate as Java floats.
    pub fn standing([x, y, z]: [f64; 3]) -> Self {
        let radius = f64::from(0.6f32) * 0.5;
        Self {
            min: [x - radius, y, z - radius],
            max: [x + radius, y + f64::from(1.8f32), z + radius],
        }
    }

    pub fn translated(self, offset: [f64; 3]) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i] + offset[i]),
            max: std::array::from_fn(|i| self.max[i] + offset[i]),
        }
    }

    pub fn swept(self, movement: [f64; 3]) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i] + movement[i].min(0.)),
            max: std::array::from_fn(|i| self.max[i] + movement[i].max(0.)),
        }
    }

    fn overlaps(&self, other: &Self, axis: usize) -> bool {
        self.min[axis] - other.max[axis] < -EPSILON && self.max[axis] - other.min[axis] > EPSILON
    }

    pub fn intersects(&self, other: &Self) -> bool {
        (0..3).all(|axis| self.overlaps(other, axis))
    }

    /// Entity slices use AABB.intersects, including overlaps smaller than
    /// the epsilon used when resolving movement against solid obstacles.
    pub(crate) fn intersects_entity(&self, other: &Self) -> bool {
        (0..3).all(|i| self.min[i] < other.max[i] && self.max[i] > other.min[i])
    }

    fn clip(&self, target: &Self, axis: usize, movement: f64) -> f64 {
        if !(self.overlaps(target, (axis + 1) % 3) && self.overlaps(target, (axis + 2) % 3)) {
            return movement;
        }
        if movement >= 0. {
            let limit = target.min[axis] - self.max[axis];
            if limit >= -EPSILON {
                return limit.min(movement);
            }
        } else {
            let limit = target.max[axis] - self.min[axis];
            if limit <= EPSILON {
                return limit.max(movement);
            }
        }
        movement
    }
}

/// Resolve vertical movement first, then the larger horizontal component.
/// Equal horizontal distances are X-first. Each axis uses the clipped result
/// of the preceding axes. The coordinate epsilon can admit a small reversal.
pub fn collide(
    mut body: CollisionBox,
    mut delta: [f64; 3],
    obstacles: &[CollisionBox],
) -> [f64; 3] {
    let axes = if delta[0].abs() < delta[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    };
    for axis in axes {
        if delta[axis] == 0. {
            continue;
        }
        for target in obstacles {
            delta[axis] = body.clip(target, axis, delta[axis]);
        }
        body.min[axis] += delta[axis];
        body.max[axis] += delta[axis];
    }
    delta
}

pub fn step_heights(
    body: CollisionBox,
    obstacles: &[CollisionBox],
    max: f32,
    skip: f32,
) -> Vec<f32> {
    let mut heights = Vec::new();
    for target in obstacles {
        for y in [target.min[1], target.max[1]] {
            let height = (y - body.min[1]) as f32;
            if height >= 0. && height <= max && height != skip {
                heights.push(height);
            }
        }
    }
    heights.sort_unstable_by(f32::total_cmp);
    heights.dedup_by(|a, b| a.to_bits() == b.to_bits());
    heights
}

/// Test an ascending sequence of step candidates only after a horizontal
/// collision on a grounded or landing body. Keep the first improvement.
pub fn move_with_step(
    body: CollisionBox,
    delta: [f64; 3],
    obstacles: &[CollisionBox],
    grounded: bool,
    max_step: f32,
) -> [f64; 3] {
    let clipped = collide(body, delta, obstacles);
    let landed = delta[1] < 0. && delta[1] != clipped[1];
    if !(grounded || landed) || max_step <= 0. || (delta[0] == clipped[0] && delta[2] == clipped[2])
    {
        return clipped;
    }
    let base = if landed {
        body.translated([0., clipped[1], 0.])
    } else {
        body
    };
    let distance = |[x, _, z]: [f64; 3]| x * x + z * z;
    for step in step_heights(base, obstacles, max_step, clipped[1] as f32) {
        let mut moved = collide(base, [delta[0], f64::from(step), delta[2]], obstacles);
        if distance(moved) > distance(clipped) {
            moved[1] += base.min[1] - body.min[1];
            return moved;
        }
    }
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stairs_require_ground_or_landing_and_sufficient_headroom() {
        let body = CollisionBox::standing([0.5, 1., 0.5]);
        let floor = CollisionBox {
            min: [0.; 3],
            max: [1.; 3],
        };
        let step = CollisionBox {
            min: [1., 1., 0.],
            max: [2., 1.5, 1.],
        };
        let roof = CollisionBox {
            min: [0., 3., 0.],
            max: [2., 4., 1.],
        };
        let delta = [1., 0., 0.];
        let clipped = [1. - body.max[0], 0., 0.];
        assert_eq!(
            move_with_step(body, delta, &[floor, step], false, 0.6),
            clipped
        );
        assert_eq!(
            move_with_step(body, delta, &[floor, step], true, 0.6),
            [1., 0.5, 0.]
        );
        assert_eq!(
            move_with_step(body, delta, &[floor, step, roof], true, 0.6),
            clipped
        );
        assert_eq!(
            move_with_step(body, [1., -0.5, 0.], &[floor, step], false, 0.6),
            [1., 0.5, 0.]
        );
    }

    #[test]
    fn grazing_contacts_and_overlapping_starting_points() {
        let body = CollisionBox {
            min: [0.; 3],
            max: [1.; 3],
        };
        for shift in [0., EPSILON * 0.5, EPSILON * 2., 0.999] {
            let target = body.translated([1. - shift, 0., 0.]);
            assert_eq!(body.intersects(&target), shift > EPSILON);
            let moved = collide(body, [1., 0., 0.], &[target]);
            assert_eq!(
                moved[0],
                if shift > EPSILON {
                    1.
                } else {
                    target.min[0] - 1.
                }
            );
        }
    }
}
