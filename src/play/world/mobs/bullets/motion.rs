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
    std::array::from_fn(|i| pos[i].saturating_add(OFFSETS[direction as usize][i]))
}

fn inflate(bounds: CollisionBox, amount: f64) -> CollisionBox {
    CollisionBox {
        min: bounds.min.map(|n| n - amount),
        max: bounds.max.map(|n| n + amount),
    }
}

fn rotate(previous: f32, target: f32) -> f32 {
    let target_delta = target - previous;
    let turns = (f64::from(target_delta / 360.) + 0.5).floor() as f32;
    let from = previous + turns * 360.;
    let angle = from + 0.5 * (target - from);
    if angle.is_finite() { angle } else { target }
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

    pub(super) fn in_water(
        &self,
        registry: &RegistrySnapshot,
        read: impl Fn(Pos) -> Option<u32>,
    ) -> bool {
        let bounds = self.body();
        let [x0, y0, z0] = cell(bounds.min.map(|v| v + 0.001));
        let [x1, y1, z1] = bounds.max.map(|v| (v - 0.001).ceil() as i32);
        let water = |pos| {
            let meta = registry.block_metadata(read(pos)?)?;
            let (kind, height) = registry.fluid_properties(meta).ok()??;
            (kind == "water").then_some(f64::from(height))
        };
        (x0..x1).any(|x| {
            (z0..z1).any(|z| {
                (y0..y1).any(|y| {
                    water([x, y, z]).is_some_and(|height| {
                        let height = if water([x, y + 1, z]).is_some() {
                            1.
                        } else {
                            height
                        };
                        f64::from(y) + height >= bounds.min[1] + 0.001
                    })
                })
            })
        })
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
            let avoid = avoid.and_then(|d| AXIS.get(usize::from(d)).copied());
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
        self.delta = if !len.is_finite() || len <= f64::EPSILON {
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
        read: impl FnMut(Pos) -> Option<u32>,
        target: Option<&Target>,
        bodies: impl Iterator<Item = (i32, CollisionBox)>,
    ) -> Option<Contact> {
        self.pose.motion = crate::drops::motion::bounded_motion(self.pose.motion);
        self.pose.validate().ok()?;
        let start = self.pose.pos;
        let previous = inflate(self.body().swept(self.pose.motion), 1.);
        if target.is_some() {
            self.delta = self
                .delta
                .map(|n| (crate::drops::motion::finite_or_zero(n) * 1.025).clamp(-1., 1.));
            for (v, want) in self.pose.motion.iter_mut().zip(self.delta) {
                *v += (want - *v) * 0.2;
            }
        } else {
            self.pose.motion[1] -= 0.04;
        }
        self.pose.motion = crate::drops::motion::bounded_motion(self.pose.motion);
        let motion = self.pose.motion;
        let end = std::array::from_fn(|i| start[i] + motion[i]);
        let block_hit = clip_path(registry, start, end, read)?;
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
        let next = EntityPose {
            pos: end,
            ..self.pose
        };
        next.validate().ok()?;
        self.pose = next;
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
            if let Some(dir) = self.direction
                && let Some(&axis) = AXIS.get(usize::from(dir))
            {
                let pos = cell(self.pose.pos);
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

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn canvas_0108_underwater_bullet_tick_requests_bubbles() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let water = registry.default_block_state("minecraft:water").unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    for (enabled, fluid) in [(false, water), (true, air), (true, water)] {
        let mut bullet = Bullet {
            id: 1,
            uuid: [1; 16],
            owner: 0,
            pose: EntityPose {
                pos: [8., 64.25, 1.],
                motion: [0.25, 0., 0.],
                ..Default::default()
            },
            ticks: 0,
            portal_cooldown: 0,
            impulse_revision: 0,
            last_deflector: None,
            redirected_contact: None,
            shooter: [2; 16],
            target: None,
            left_owner: false,
            direction: None,
            steps: 0,
            delta: [0.; 3],
            random: LegacyRandomSource::new(42),
        };
        let read = |_| Some(fluid);
        let in_water = bullet.in_water(&registry, read);
        assert_eq!(in_water, fluid == water);
        assert!(matches!(
            bullet.step(&registry, read, None, std::iter::empty()),
            Some(Contact::Miss)
        ));
        assert_eq!(bullet.ticks, 1);
        assert_eq!(bullet.pose.pos, [8.25, 64.21, 1.]);
        let mut requests = Vec::new();
        contact::bubble_requests(enabled, in_water, bullet.pose, &mut requests);
        if enabled && in_water {
            assert_eq!(
                requests,
                [("minecraft:bubble", [8.1875, 64.22, 1.], [0.25, -0.04, 0.]); 4]
            );
        } else {
            assert!(requests.is_empty());
        }
    }
    Ok(())
}
