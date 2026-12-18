//! Ghast.RandomFloatAroundGoal, GhastMoveControl and GhastShootFireballGoal.
use super::{Kind, Mob, Seat, Target, TargetFilter, Volley, aim_degrees};
use crate::attributes::Key;
use crate::drops::motion::Blocks;
use crate::random::RandomSource;
use crate::registry::{CollisionBox, RegistrySnapshot};
use std::io;
use std::sync::{Arc, Weak};

mod happy;

type Point = [f64; 3];
type Read<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;

#[derive(Clone, Debug)]
pub(crate) struct Flight {
    pub power: i8,
    pub charge: i8,
    pub killed_by_fireball: bool,
    pub still: i32,
    pub home: Option<([i32; 3], i32)>,
    pub extra: Option<Box<[Weak<Seat>; 3]>>,
    pub aboard: u8,
    pub holder_ticks: u8,
    wanted: Option<Point>,
    duration: i32,
}

impl Default for Flight {
    fn default() -> Self {
        Self {
            power: 1,
            charge: 0,
            killed_by_fireball: false,
            still: 0,
            home: None,
            extra: None,
            aboard: 0,
            holder_ticks: 0,
            wanted: None,
            duration: 0,
        }
    }
}

fn difference(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn length_squared(d: Point) -> f64 {
    d.iter().map(|n| n * n).sum()
}

fn normalize(d: Point) -> Point {
    let length = length_squared(d).sqrt();
    if length < f64::from(1e-5f32) {
        [0.; 3]
    } else {
        d.map(|n| n / length)
    }
}

impl Mob {
    pub(crate) fn ghast_seats(&self) -> impl Iterator<Item = Arc<Seat>> + '_ {
        std::iter::once(&self.brain.rider)
            .chain(self.brain.ghast.extra.iter().flat_map(|row| row.iter()))
            .filter_map(Weak::upgrade)
    }

    pub(crate) fn compact_ghast_seats(&mut self) {
        let mut next = self.ghast_seats().map(|seat| Arc::downgrade(&seat));
        let front = next.next().unwrap_or_default();
        let rear: [Weak<Seat>; 3] = std::array::from_fn(|_| next.next().unwrap_or_default());
        drop(next);
        self.brain.rider = front;
        if let Some(row) = &mut self.brain.ghast.extra {
            **row = rear;
        }
    }

    pub(crate) fn board_ghast(&mut self, seat: Weak<Seat>) -> bool {
        let index = self.ghast_seats().count();
        match index {
            0 => self.brain.rider = seat,
            1..=3 => self.brain.ghast.extra.get_or_insert_with(Default::default)[index - 1] = seat,
            _ => return false,
        }
        self.brain.ghast.aboard = index as u8 + 1;
        self.brain.ghast.home = None;
        self.brain.ghast.still = 0;
        self.brain.ghast.wanted = None;
        true
    }

    pub(crate) fn ghast_attachment(&self, seat: &Arc<Seat>) -> [f64; 3] {
        let index = self
            .ghast_seats()
            .position(|rider| Arc::ptr_eq(&rider, seat))
            .unwrap_or(0);
        let (sin, cos) =
            crate::physics::sin_cos_degrees(self.pose.rotation[0] + index as f32 * 90.);
        [-1.7 * f64::from(sin), 4., 1.7 * f64::from(cos)]
    }

    // Test the full moving body against each static shape, ignoring shapes
    // overlapping the initial body. A diagonal sweep is not a solid cuboid.
    fn ghast_path(
        &self,
        registry: &RegistrySnapshot,
        block: &Read<'_>,
        to: Point,
    ) -> io::Result<bool> {
        let from = self.pose.pos;
        let body = self.body(from);
        let bounds = self.body(to);
        if self.kind == Kind::HappyGhast
            && !self.baby()
            && !self.careful_ghast_path(registry, block, body, bounds, to)
        {
            return Ok(false);
        }
        let sweep = body.swept(difference(to, from));
        let mut blocks = Blocks { registry, block };
        for shape in blocks.obstacles(sweep)? {
            if shape.intersects(&body) {
                continue;
            }
            let obstacle = CollisionBox {
                min: std::array::from_fn(|i| shape.min[i] - (body.max[i] - from[i])),
                max: std::array::from_fn(|i| shape.max[i] + (from[i] - body.min[i])),
            };
            if shape.intersects(&bounds)
                || crate::targeting::clip_entity(from, to, obstacle).is_some()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // When the straight sweep is obstructed, sample a bounded set of
    // sidestep and climb/dive waypoints around the heading, nearest
    // deflection first, so a ghast slides around pillars and cliffs.
    fn ghast_detour(
        &self,
        registry: &RegistrySnapshot,
        block: &Read<'_>,
        to: Point,
    ) -> io::Result<Option<Point>> {
        let from = self.pose.pos;
        let heading = difference(to, from);
        let reach = length_squared(heading).sqrt().clamp(1., 16.);
        let forward = normalize(heading);
        let side = normalize([-forward[2], 0., forward[0]]);
        for lift in [0., 0.5, -0.5] {
            for turn in [0.5, -0.5, 1., -1., 2., -2.] {
                let probe = normalize([
                    forward[0] + side[0] * turn,
                    forward[1] + lift,
                    forward[2] + side[2] * turn,
                ]);
                let waypoint: Point = std::array::from_fn(|i| from[i] + probe[i] * reach);
                let [x, y, z] = waypoint.map(|n| n.floor() as i32);
                if block(x, y, z).is_some() && self.ghast_path(registry, block, waypoint)? {
                    return Ok(Some(waypoint));
                }
            }
        }
        Ok(None)
    }

    pub(crate) fn ghast_float(
        &mut self,
        registry: &RegistrySnapshot,
        block: &Read<'_>,
        above_surface: impl Fn(Point) -> bool,
    ) -> io::Result<()> {
        let from = self.pose.pos;
        let mut random = self.brain.rng();
        let flight = &mut self.brain.ghast;
        if (self.ticks <= 1 || self.ticks.wrapping_add(self.id) & 1 == 0)
            && flight.wanted.is_none_or(|target| {
                !(1.0..=3600.).contains(&length_squared(difference(target, from)))
            })
        {
            flight.wanted = Some(happy::destination(
                from,
                flight.home,
                self.kind == Kind::HappyGhast,
                registry,
                block,
                &mut random,
                above_surface,
            ));
        }
        if let Some(to) = flight.wanted {
            flight.duration -= 1;
            if flight.duration < 0 {
                flight.duration += random.next_bounded(5) + 2;
                let [x, y, z] = to.map(|n| n.floor() as i32);
                let aim = if block(x, y, z).is_none() {
                    None
                } else if self.ghast_path(registry, block, to)? {
                    Some(to)
                } else {
                    self.ghast_detour(registry, block, to)?
                };
                if let Some(aim) = aim {
                    let base = if self.kind == Kind::HappyGhast {
                        0.05
                    } else {
                        0.06
                    };
                    let speed = self.custom_value(Key::FlyingSpeed).unwrap_or(base) * 5. / 3.;
                    let direction = normalize(difference(aim, from));
                    for (v, d) in self.pose.motion.iter_mut().zip(direction) {
                        *v += d * speed;
                    }
                } else {
                    self.brain.ghast.wanted = None;
                }
            }
        }
        self.brain.random = random.state().seed;
        Ok(())
    }

    pub(crate) fn ghast_attack(
        &mut self,
        registry: &RegistrySnapshot,
        block: &Read<'_>,
        players: &[Target],
        filter: &TargetFilter<'_>,
    ) -> (bool, Option<Volley>) {
        let previous = self.brain.prey;
        let target = self.blaze_target(registry, block, players, filter);
        if previous != self.brain.prey || target.is_none() {
            self.brain.ghast.charge = 0;
        }
        let from = self.pose.pos;
        let near = target.filter(|(p, _)| length_squared(difference(p.pos, from)) < 4096.);
        if target.is_none() || near.is_some() {
            let [x, _, z] = near.map_or(self.pose.motion, |(p, _)| difference(p.pos, from));
            let yaw = -aim_degrees(x, z);
            self.pose.rotation[0] = yaw;
            self.brain.head_yaw = yaw;
            self.brain.body_yaw = yaw;
        }
        let charge = &mut self.brain.ghast.charge;
        let Some((player, true)) = near else {
            if *charge > 0 {
                *charge -= 1;
            }
            return (false, None);
        };
        *charge += 1;
        if *charge != 20 {
            return (*charge == 10, None);
        }
        *charge = -40;
        let [x, y, z] = from;
        let [dx, _, dz] = crate::targeting::view_vector(self.pose.rotation);
        let pos = [
            x + dx * 4.,
            y + self.dimensions()[1] * 0.5 + 0.5,
            z + dz * 4.,
        ];
        let mut at = player.pos;
        at[1] = (player.body.min[1] + player.body.max[1]) * 0.5;
        (
            false,
            Some(Volley {
                pos,
                direction: normalize(difference(at, pos)),
                rotation: self.pose.rotation,
            }),
        )
    }
}
