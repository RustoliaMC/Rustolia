//! ShulkerBullet.selectNextMoveDirection and tick, including the initial
//! random direction draw even when a preferred direction is available.
use super::*;
use crate::targeting::{clip_entity, clip_path};

const OFFSETS: [Pos; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];
const AXIS: [usize; 6] = [1, 1, 2, 2, 0, 0];
const SIZE: f64 = 0.3125;

pub(super) enum Contact {
    Miss,
    Block,
    Entity(i32),
}

fn cell(pos: Point) -> Pos {
    pos.map(|n| n.floor() as i32)
}

fn neighbor(pos: Pos, direction: u8) -> Pos {
    std::array::from_fn(|i| pos[i] + OFFSETS[direction as usize][i])
}

fn inflate(bounds: CollisionBox, amount: f64) -> CollisionBox {
    CollisionBox {
        min: bounds.min.map(|n| n - amount),
        max: bounds.max.map(|n| n + amount),
    }
}

fn rotate(previous: f32, target: f32) -> f32 {
    let turns = (f64::from((target - previous) / 360.) + 0.5).floor() as f32;
    let from = previous + turns * 360.;
    from + 0.5 * (target - from)
}

// Entity.canStandOnFace(UP) uses the collision face. Support masks can
// differ, for example on fences. Cover each top-face strip with box spans.
fn solid_top(registry: &RegistrySnapshot, id: u32) -> bool {
    let Some(meta) = registry.block_metadata(id) else {
        return false;
    };
    if meta.full_collision {
        return true;
    }
    let above = || {
        meta.collision
            .iter()
            .filter(|b| (b.max[1] - 1.).abs() < 1.0e-7)
    };
    let mut x = 0.;
    while x < 1. {
        let mut end: f64 = 1.;
        let mut z = 0.;
        while z < 1. {
            let Some(b) = above()
                .filter(|b| b.min[0] <= x && b.max[0] > x && b.min[2] <= z && b.max[2] > z)
                .max_by(|a, b| a.max[2].total_cmp(&b.max[2]))
            else {
                return false;
            };
            end = end.min(b.max[0]);
            z = b.max[2];
        }
        x = end;
    }
    true
}

impl Bullet {
    pub(in crate::play::world::mobs) fn body(&self) -> CollisionBox {
        let [x, y, z] = self.pose.pos;
        let r = SIZE * 0.5;
        CollisionBox {
            min: [x - r, y, z - r],
            max: [x + r, y + SIZE, z + r],
        }
    }

    pub(super) fn select(
        &mut self,
        avoid: Option<u8>,
        target: &Target,
        registry: &RegistrySnapshot,
        chunks: &Chunks,
    ) {
        let offset = f64::from((target.body.max[1] - target.body.min[1]) as f32) * 0.5;
        let mut at = target.pos;
        at[1] += offset;
        let goal = cell(at);
        let origin = self.pose.pos;
        let center = goal.map(|i| f64::from(i) + 0.5);
        let distance = (0..3).map(|i| (center[i] - origin[i]).powi(2)).sum::<f64>();
        let mut aim = center;
        aim[1] = f64::from(goal[1]) + offset;
        self.direction = None;
        if distance >= 4. {
            let current = cell(origin);
            let available = |dir| {
                block(registry, chunks, neighbor(current, dir))
                    .and_then(|id| registry.block_metadata(id))
                    .is_some_and(|m| m.is_air)
            };
            let avoid = avoid.map(|d| AXIS[d as usize]);
            let mut choices = [0u8; 3];
            let mut len = 0usize;
            for (axis, negative) in [4u8, 0, 2].into_iter().enumerate() {
                if avoid == Some(axis) || current[axis] == goal[axis] {
                    continue;
                }
                let dir = negative + u8::from(current[axis] < goal[axis]);
                if available(dir) {
                    choices[len] = dir;
                    len += 1;
                }
            }
            let mut dir = self.random.next_bounded(6) as u8;
            if len > 0 {
                dir = choices[self.random.next_bounded(len as i32) as usize];
            } else {
                for _ in 0..5 {
                    if available(dir) {
                        break;
                    }
                    dir = self.random.next_bounded(6) as u8;
                }
            }
            self.direction = Some(dir);
            aim = std::array::from_fn(|i| origin[i] + f64::from(OFFSETS[dir as usize][i]));
        }
        let vector: Point = std::array::from_fn(|i| aim[i] - origin[i]);
        let len = vector.into_iter().map(|n| n * n).sum::<f64>().sqrt();
        self.delta = if len == 0. {
            [0.; 3]
        } else {
            vector.map(|v| v / len * 0.15)
        };
        self.impulse_revision = self.impulse_revision.wrapping_add(1);
        self.steps = 10 + self.random.next_bounded(5) * 10;
    }

    pub(super) fn step(
        &mut self,
        registry: &RegistrySnapshot,
        chunks: &Chunks,
        target: Option<&Target>,
        bodies: impl Iterator<Item = (i32, CollisionBox)>,
    ) -> Option<Contact> {
        let start = self.pose.pos;
        let previous = inflate(self.body().swept(self.pose.motion), 1.);
        if target.is_some() {
            self.delta = self.delta.map(|n| (n * 1.025).clamp(-1., 1.));
            for (v, want) in self.pose.motion.iter_mut().zip(self.delta) {
                *v += (want - *v) * 0.2;
            }
        } else {
            self.pose.motion[1] -= 0.04;
        }
        let motion = self.pose.motion;
        let end = std::array::from_fn(|i| start[i] + motion[i]);
        let block_hit = clip_path(registry, start, end, |p| block(registry, chunks, p))?;
        let to = block_hit.map_or(end, |b| b.location);
        let mut contact = if block_hit.is_some() {
            Contact::Block
        } else {
            Contact::Miss
        };
        self.ticks = self.ticks.saturating_add(1);
        let margin = f64::from(((self.ticks - 2) as f32 / 20.).clamp(0., 0.3));
        let search = inflate(self.body().swept(motion), 1.);
        let mut nearest = f64::INFINITY;
        let mut near_owner = false;
        for (id, body) in bodies {
            if id == self.owner && !self.left_owner && previous.intersects_entity(&body) {
                near_owner = true;
                continue;
            }
            if !search.intersects_entity(&body) {
                continue;
            }
            if let Some(p) = clip_entity(start, to, inflate(body, margin)) {
                let distance = (0..3).map(|i| (start[i] - p[i]).powi(2)).sum::<f64>();
                if distance < nearest {
                    nearest = distance;
                    contact = Contact::Entity(id);
                }
            }
        }
        self.left_owner |= !near_owner;
        // The server sets the full movement endpoint before handling a hit.
        self.pose.pos = end;
        Some(contact)
    }

    // ProjectileUtil.rotateTowardsMovement sees the post-deflection velocity.
    pub(super) fn rotate_and_track(
        &mut self,
        registry: &RegistrySnapshot,
        chunks: &Chunks,
        target: Option<&Target>,
    ) {
        let [x, y, z] = self.pose.motion;
        if x * x + y * y + z * z != 0. {
            let [yaw, pitch] = self.pose.rotation;
            self.pose.rotation = [
                rotate(yaw, crate::mobs::aim_degrees(z, x) + 90.),
                rotate(
                    pitch,
                    crate::mobs::aim_degrees((x * x + z * z).sqrt(), y) - 90.,
                ),
            ];
        }
        if let Some(target) = target {
            if self.steps > 0 {
                self.steps -= 1;
                if self.steps == 0 {
                    self.select(self.direction, target, registry, chunks);
                }
            }
            if let Some(dir) = self.direction {
                let pos = cell(self.pose.pos);
                let axis = AXIS[dir as usize];
                if block(registry, chunks, neighbor(pos, dir))
                    .is_some_and(|id| solid_top(registry, id))
                    || pos[axis] == cell(target.pos)[axis]
                {
                    self.select(Some(dir), target, registry, chunks);
                }
            }
        }
    }
}
