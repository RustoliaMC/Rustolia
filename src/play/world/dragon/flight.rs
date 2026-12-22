//! EnderDragon.aiStep, flight history and the phase-specific waypoint logic.
//! Sample points are absolute feet positions. Contacts with players use the
//! previous head/neck poses and the newly moved wings, in that order in time.
use super::*;
use crate::mobs::aim_radians;
use crate::registry::CollisionBox;
use crate::terrain::trig::{cos, sin};
use std::f32::consts::PI;
pub(super) const DEG: f32 = PI / 180.;

const PARTS: [(f64, f64); 8] = [
    (1., 1.),
    (3., 3.),
    (5., 3.),
    (2., 2.),
    (2., 2.),
    (2., 2.),
    (4., 2.),
    (4., 2.),
];

fn bounds([x, y, z]: Point, (width, height): (f64, f64)) -> CollisionBox {
    let r = width / 2.;
    CollisionBox {
        min: [x - r, y, z - r],
        max: [x + r, y + height, z + r],
    }
}

impl Dragon {
    #[cfg(test)]
    pub(in crate::play::world) fn test_body(pos: Point) -> Self {
        Self {
            id: 100,
            uuid: [1; 16],
            boss: [2; 16],
            pose: EntityPose {
                pos,
                ..Default::default()
            },
            parts: [pos; 8],
            previous_parts: [pos; 8],
            health: 200.,
            phase: 0,
            death_ticks: 0,
            command_swing: Default::default(),
            ticks: 0,
            hurts: 0,
            attacker: None,
            crystal: None,
        }
    }

    pub(in crate::play) fn sitting(&self) -> bool {
        matches!(self.phase, 5..=7 | 10)
    }

    pub(in crate::play::world) fn body_box(&self) -> CollisionBox {
        bounds(self.pose.pos, (16., 8.))
    }

    pub(in crate::play::world) fn projectile_parts(
        self,
        owner: i32,
    ) -> impl Iterator<Item = (i32, CollisionBox)> {
        (0..8)
            .filter(move |_| owner != self.id)
            .map(move |i| (self.id + 1 + i as i32, self.part_box(i)))
    }

    pub(in crate::play) fn part_box(&self, index: usize) -> CollisionBox {
        bounds(self.parts[index], PARTS[index])
    }
    pub(in crate::play) fn previous_part_box(&self, index: usize) -> CollisionBox {
        bounds(self.previous_parts[index], PARTS[index])
    }
    pub(in crate::play) fn intersects(&self, area: CollisionBox) -> bool {
        let overlaps =
            |b: CollisionBox| (0..3).all(|k| b.min[k] < area.max[k] && area.min[k] < b.max[k]);
        overlaps(self.body_box()) || (0..8).any(|i| overlaps(self.part_box(i)))
    }
}

pub(super) fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(super) fn normal(p: Point) -> Point {
    let len = dot(p, p).sqrt();
    if len < 1e-4 {
        [0.; 3]
    } else {
        p.map(|v| v / len)
    }
}
fn wrap(degrees: f32) -> f32 {
    let v = degrees % 360.;
    if v >= 180. {
        v - 360.
    } else if v < -180. {
        v + 360.
    } else {
        v
    }
}
pub(super) fn nearest(
    players: &[Target],
    point: Point,
    radius: f64,
    vertical: f64,
) -> Option<Target> {
    players
        .iter()
        .copied()
        .filter(|p| {
            p.vulnerable
                && (p.pos[1] - point[1]).abs() <= vertical
                && distance(p.pos, point) <= radius * radius
        })
        .min_by(|a, b| distance(a.pos, point).total_cmp(&distance(b.pos, point)))
}

impl Actor {
    pub(super) fn fly(
        &mut self,
        players: &[Target],
        crystals: usize,
        update: Option<Option<(i32, Point)>>,
        sight: impl Fn(&Target) -> bool,
    ) -> Option<Point> {
        if self.nearest.is_some() && self.body.ticks % 10 == 0 {
            self.body.health = (self.body.health + 1.).min(200.);
        }
        if let Some(crystal) = update {
            self.nearest = crystal;
        }
        self.body.pose.rotation[0] = wrap(self.body.pose.rotation[0]);
        self.history.rotate_right(1);
        self.history[0] = (self.body.pose.pos[1], self.body.pose.rotation[0]);
        let phase = self.body.phase;
        let mut shot = None;
        self.think(players, crystals, &sight, &mut shot);
        if phase != self.body.phase {
            self.think(players, crystals, &sight, &mut shot);
        }
        if !self.body.pose.hold_dragon_hover(self.body.phase)
            && let Some(goal) = self.target
        {
            self.steer(goal);
        }
        self.position_parts();
        shot
    }

    fn steer(&mut self, goal: Point) {
        let pose = &mut self.body.pose;
        let [x, y, z] = std::array::from_fn(|i| goal[i] - pose.pos[i]);
        let h = (x * x + z * z).sqrt();
        let cap = f64::from(match self.body.phase {
            3 => 1.5,
            8 | 9 => 3.,
            _ => 0.6f32,
        });
        let vel = &mut pose.motion;
        vel[1] += if h > 0. { (y / h).clamp(-cap, cap) } else { y } * 0.01;
        let yaw = &mut pose.rotation[0];
        *yaw = wrap(*yaw);
        let dir = normal([
            f64::from(sin(*yaw * DEG)),
            vel[1],
            -f64::from(cos(*yaw * DEG)),
        ]);
        let factor = ((dot(dir, normal([x, y, z])) as f32 + 0.5) / 1.5).max(0.);
        if x.abs() > 1e-5 || z.abs() > 1e-5 {
            let delta = wrap(180. - aim_radians(x, z) as f32 * (180. / PI) - *yaw).clamp(-50., 50.);
            let speed = (vel[0] * vel[0] + vel[2] * vel[2]).sqrt() as f32 + 1.;
            let turn = if self.body.phase == 3 {
                speed.min(40.) / speed
            } else {
                0.7 / speed.min(40.) / speed
            };
            self.turn = self.turn * 0.8 + delta * turn;
            *yaw += self.turn * 0.1;
        }
        let span = (2. / (distance(goal, pose.pos) + 1.)) as f32;
        let power = f64::from(0.06 * (factor * span + (1. - span)));
        vel[0] += power * f64::from(sin(*yaw * DEG));
        vel[2] -= power * f64::from(cos(*yaw * DEG));
        // The previous tick's obstruction reduces displacement only.
        // Drag below still uses the full velocity.
        let scale = if self.in_wall { f64::from(0.8f32) } else { 1. };
        for (p, v) in pose.pos.iter_mut().zip(*vel) {
            *p += v * scale;
        }
        let slide = 0.8 + 0.15 * (dot(normal(*vel), dir) + 1.) / 2.;
        vel[0] *= slide;
        vel[1] *= f64::from(0.91f32);
        vel[2] *= slide;
    }

    fn position_parts(&mut self) {
        let pose = self.body.pose;
        let tilt = (self.history[5].0 - self.history[10].0) as f32 * 10. * DEG;
        let (ct, st) = (cos(tilt), sin(tilt));
        let yaw = pose.rotation[0] * DEG;
        let (s, c) = (sin(yaw), cos(yaw));
        let at = |x: f32, y: f64, z: f32| {
            [
                pose.pos[0] + f64::from(x),
                pose.pos[1] + y,
                pose.pos[2] + f64::from(z),
            ]
        };
        let head_y = if self.body.sitting() {
            -1.
        } else {
            (self.history[5].0 - self.history[0].0) as f32
        };
        self.body.previous_parts = self.body.parts;
        let p = &mut self.body.parts;
        p[2] = at(s * 0.5, 0., -c * 0.5);
        p[6] = at(c * 4.5, 2., s * 4.5);
        p[7] = at(-c * 4.5, 2., -s * 4.5);
        let r = yaw - self.turn * 0.01;
        for (i, d) in [6.5, 5.5].into_iter().enumerate() {
            p[i] = at(
                sin(r) * d * ct,
                f64::from(head_y + st * d),
                -cos(r) * d * ct,
            );
        }
        let q = self.history[5];
        for i in 0..3 {
            let old = self.history[12 + i * 2];
            let r = yaw + wrap(old.1 - q.1) * DEG;
            let d = (i + 1) as f32 * 2.;
            p[3 + i] = at(
                -(s * 1.5 + sin(r) * d) * ct,
                old.0 - q.0 - f64::from((d + 1.5) * st) + 1.5,
                (c * 1.5 + cos(r) * d) * ct,
            );
        }
    }
}

impl Dragon {
    // Wings have already moved this tick. The head and neck still use the
    // previous tick's boxes. The body is the origin of the radial push.
    fn contacts(&self, owns: impl Fn(ChunkPos) -> bool) -> [Option<CollisionBox>; 4] {
        [6, 7, 0, 1].map(|part| {
            let mut b = if part >= 6 {
                self.part_box(part)
            } else {
                self.previous_part_box(part)
            };
            let pad = if part >= 6 { 4. } else { 1. };
            b.min = b.min.map(|v| v - pad);
            b.max = [
                b.max[0] + pad,
                b.max[1] + if part >= 6 { 0. } else { 1. },
                b.max[2] + pad,
            ];
            let chunk = |v: f64| v.floor() as i32 >> 4;
            (chunk(b.min[0])..=chunk(b.max[0]))
                .all(|x| (chunk(b.min[2])..=chunk(b.max[2])).all(|z| owns(ChunkPos::new(x, z))))
                .then_some(b)
        })
    }

    pub(in crate::play) fn wing_push(&self, pos: Point) -> Point {
        let dx = pos[0] - self.parts[2][0];
        let dz = pos[2] - self.parts[2][2];
        let d = (dx * dx + dz * dz).max(0.1);
        [dx / d * 4., f64::from(0.2f32), dz / d * 4.]
    }

    fn contact_mob(
        &self,
        registry: &crate::registry::RegistrySnapshot,
        bounds: &[Option<CollisionBox>; 4],
        source: &crate::mobs::Mob,
        damage_allowed: bool,
    ) -> Option<crate::mobs::Mob> {
        let pos = source.pose.pos;
        let body = source.body(pos);
        let mut changed = None;
        let immovable = source.mannequin.as_ref().is_some_and(|m| m.immovable());
        for (i, area) in bounds.iter().enumerate() {
            if !area.is_some_and(|b| b.intersects_entity(&body)) {
                continue;
            }
            let victim = changed.get_or_insert_with(|| source.clone());
            if victim.health <= 0. {
                break;
            }
            let wing = i < 2;
            if wing {
                if !immovable {
                    for (v, push) in victim.pose.motion.iter_mut().zip(self.wing_push(pos)) {
                        *v += push;
                    }
                    victim.brain.impulse_revision = victim.brain.impulse_revision.wrapping_add(1);
                }
                if self.sitting() || victim.ticks <= 2 || victim.hurt_ticks >= 8 {
                    continue;
                }
            }
            if damage_allowed {
                let dx = pos[0] - self.pose.pos[0];
                let dz = pos[2] - self.pose.pos[2];
                let length = dx.hypot(dz);
                let push = if immovable {
                    [0.; 2]
                } else if length < 1e-5 {
                    [0.4, 0.]
                } else {
                    [dx, dz].map(|v| v / length * f64::from(0.4f32))
                };
                victim.hurt_by_mob(registry, if wing { 5. } else { 10. }, push, self.id);
            }
        }
        changed
    }
}

impl mobs::Simulation {
    pub(super) fn dragon_mob_contacts(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        dragon: &Dragon,
    ) -> io::Result<()> {
        use crate::play::operators::format_uuid;
        let bounds = dragon.contacts(|key| live.owns(key));
        let teams = self.clock.teams();
        let allies = teams
            .by_member(&format_uuid(dragon.uuid))
            .filter(|team| !team.friendly_fire);
        self.boss_contacts(chunks, live, ground, dragon.pose.chunk(), |source| {
            let allowed =
                allies.is_none_or(|team| !team.players.contains(&format_uuid(source.uuid)));
            dragon.contact_mob(&self.registry, &bounds, source, allowed)
        })
    }
}

#[test]
fn dragon_multipart_contact_pushes_and_damages_living_mobs() -> io::Result<()> {
    use crate::mobs::{Kind, Mob};
    let mut dragon = Dragon {
        id: 10,
        uuid: [1; 16],
        boss: [2; 16],
        pose: EntityPose::default(),
        parts: [[0.; 3]; 8],
        previous_parts: [[0.; 3]; 8],
        health: 200.,
        phase: 0,
        death_ticks: 0,
        command_swing: Default::default(),
        ticks: 30,
        hurts: 0,
        attacker: None,
        crystal: None,
    };
    dragon.parts[6] = [4.5, 2., 0.];
    dragon.parts[7] = [-4.5, 2., 0.];
    dragon.previous_parts[0] = [0., 0., -6.5];
    dragon.previous_parts[1] = [0., 0., -5.5];
    let bounds = dragon.contacts(|_| true);
    let mut cow = Mob::new(
        44,
        Kind::Cow,
        EntityPose {
            pos: [6., 0., 0.],
            ..Default::default()
        },
        false,
    )?;
    cow.ticks = 20;
    let hit = dragon
        .contact_mob(&crate::registry::terrain_registry(&[]), &bounds, &cow, true)
        .unwrap();
    assert_eq!(hit.health, cow.health - 5.);
    assert_eq!(hit.attacker, Some(dragon.id));
    assert!(hit.pose.motion[0] > 0. && hit.pose.motion[1] > 0.);
    dragon.phase = 10;
    let pushed = dragon
        .contact_mob(&crate::registry::terrain_registry(&[]), &bounds, &cow, true)
        .unwrap();
    assert_eq!(pushed.health, cow.health);
    assert_eq!(pushed.pose.motion[0], 4. / 6.);
    cow.pose.pos = [0., 0., -6.5];
    let bitten = dragon
        .contact_mob(&crate::registry::terrain_registry(&[]), &bounds, &cow, true)
        .unwrap();
    assert_eq!(bitten.health, cow.health - 10.);
    assert!(
        dragon
            .contact_mob(
                &crate::registry::terrain_registry(&[]),
                &dragon.contacts(|_| false),
                &cow,
                true
            )
            .is_none()
    );
    Ok(())
}
