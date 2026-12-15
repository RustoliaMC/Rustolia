//! GuardianAttackGoal, water movement and restricted elder roaming.
//! Searches see only blocks in the owner's active terrain snapshot.
use super::{Kind, Mob, Strike, Target, aim_degrees, behavior::turn_delta};
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;

type Point = [f64; 3];
type Blocks<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;

fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

impl Mob {
    pub(crate) fn guardian_attack(
        &mut self,
        registry: &RegistrySnapshot,
        block: &Blocks<'_>,
        players: &[Target],
    ) -> ([f32; 2], bool, Option<Strike>) {
        let mut rng = self.brain.rng();
        let elder = self.kind == Kind::ElderGuardian;
        if elder && self.brain.guardian.home.is_none() {
            self.brain.guardian.home = Some(self.pose.pos.map(|v| v.floor() as i32));
        }
        if self.brain.guardian.water {
            self.air = 300;
        } else if self.pose.grounded {
            for i in [0, 2] {
                self.pose.motion[i] += f64::from((rng.next_float() * 2. - 1.) * 0.4);
            }
            self.pose.motion[1] += 0.5;
            self.pose.rotation[0] = rng.next_float() * 360.;
            self.pose.grounded = false;
            self.brain.impulse_revision = self.brain.impulse_revision.wrapping_add(1);
        }
        let select = self.ticks <= 1 || self.ticks.wrapping_add(self.id) & 1 == 0;
        let existing = self.brain.prey;
        if existing.is_none() && self.brain.guardian.target != 0 {
            self.brain.guardian.target = 0;
            self.brain.guardian.forced_stroll = true;
        }
        let eyes = self.eyes();
        let enemy = if existing.is_some() || (select && rng.next_bounded(5) == 0) {
            players
                .iter()
                .copied()
                .filter(|p| {
                    if !p.vulnerable || existing.is_some_and(|id| p.id != id) {
                        return false;
                    }
                    let d = distance(self.pose.pos, p.pos);
                    d <= 16. * 16.
                        && (d > 9. || (elder && existing.is_some()))
                        && crate::targeting::clear_path(
                            registry,
                            eyes,
                            [p.pos[0], p.eye, p.pos[2]],
                            |[x, y, z]| block(x, y, z),
                        ) == Some(true)
                })
                .min_by(|a, b| distance(eyes, a.pos).total_cmp(&distance(eyes, b.pos)))
        } else {
            None
        };
        self.brain.random = rng.state().seed;
        if let Some(target) = enemy {
            if existing.is_none() {
                self.brain.guardian.attack_time = -10;
                self.brain.prey = Some(target.id);
            }
            self.brain.target = None;
            self.brain.guardian.moving = false;
            self.brain.guardian.speed = 0.;
            let dx = target.pos[0] - eyes[0];
            let dz = target.pos[2] - eyes[2];
            self.brain.head_yaw += turn_delta(self.brain.head_yaw, aim_degrees(dz, dx) - 90., 90.);
            self.pose.rotation[0] = self.brain.head_yaw;
            self.pose.rotation[1] += turn_delta(
                self.pose.rotation[1],
                -aim_degrees(target.eye - eyes[1], dx.hypot(dz)),
                90.,
            );
            let beam = &mut self.brain.guardian;
            beam.attack_time += 1;
            if beam.attack_time == 0 {
                beam.target = target.id;
                beam.beam_sequence = beam.beam_sequence.wrapping_add(1);
            }
            if beam.attack_time >= if elder { 60 } else { 80 } {
                self.brain.prey = None;
                return ([0.; 2], false, Some(self.guardian_strike(target.id)));
            }
            return ([0.; 2], false, None);
        }
        if existing.is_some() || self.brain.guardian.target != 0 {
            self.brain.guardian.target = 0;
            self.brain.guardian.forced_stroll = true;
            self.brain.prey = None;
        }
        self.guardian_swim(registry, block, select);
        (
            [0., if self.brain.guardian.moving { 0.98 } else { 0. }],
            false,
            None,
        )
    }

    pub(crate) fn guardian_strike(&self, target: i32) -> Strike {
        Strike {
            dimensions: self.dimensions(),
            kind: self.kind,
            damage: self.melee_damage(),
            source: self.id,
            target,
            uuid: self.uuid,
            pose: self.pose,
            health: self.health,
            burning: false,
            armed: false,
            trial_knockback: false,
            baby_zombie: false,
        }
    }

    // Bounded water destinations with direct, clear routes. Never ask a
    // distant owner to pathfind or load a column for a random stroll.
    fn guardian_swim(&mut self, registry: &RegistrySnapshot, block: &Blocks<'_>, select: bool) {
        let pos = self.pose.pos;
        let home = self
            .brain
            .guardian
            .home
            .map(|v| v.map(|n| f64::from(n) + 0.5));
        let returning = home.is_some_and(|h| distance(pos, h) > 16. * 16.);
        self.brain.guardian.moving = false;
        self.brain.repath_delay = self.brain.repath_delay.saturating_sub(1);
        if self.brain.repath_delay <= 0 || self.brain.target.is_some_and(|p| distance(p, pos) < 1.)
        {
            self.brain.target = None;
        }
        if select && self.brain.target.is_none() && self.brain.guardian.water {
            let mut rng = self.brain.rng();
            let interval = if self.kind == Kind::ElderGuardian {
                200
            } else {
                40
            };
            if returning
                || self.brain.guardian.forced_stroll
                || (self.brain.no_action_time < 100 && rng.next_bounded(interval) == 0)
            {
                let [x, y, z] = pos.map(|v| v.floor() as i32);
                let mut best = home.map_or(f64::INFINITY, |h| distance(pos, h).max(16. * 16.));
                for _ in 0..10 {
                    let a = x + rng.next_int_inclusive(-10, 10);
                    let b = y + rng.next_int_inclusive(-7, 7);
                    let c = z + rng.next_int_inclusive(-10, 10);
                    let point = [f64::from(a) + 0.5, f64::from(b), f64::from(c) + 0.5];
                    let score = home.map_or(0., |h| distance(point, h));
                    if score >= best || distance(pos, point) < 1. {
                        continue;
                    }
                    let Some(meta) = block(a, b, c).and_then(|id| registry.block_metadata(id))
                    else {
                        continue;
                    };
                    if !meta.collision.is_empty()
                        || !matches!(registry.fluid_properties(meta), Ok(Some(("water", _))))
                    {
                        continue;
                    }
                    let eye = [point[0], point[1] + self.dimensions()[1] * 0.5, point[2]];
                    if crate::targeting::clear_path(registry, self.eyes(), eye, |[x, y, z]| {
                        block(x, y, z)
                    }) != Some(true)
                    {
                        continue;
                    }
                    best = score;
                    self.brain.target = Some(point);
                    self.brain.repath_delay = 120;
                    self.brain.guardian.forced_stroll = false;
                    if !returning {
                        break;
                    }
                }
            }
            self.brain.random = rng.state().seed;
        }
        let Some(goal) = self.brain.target.filter(|_| self.brain.guardian.water) else {
            self.brain.guardian.speed = 0.;
            return;
        };
        let [dx, dy, dz] = std::array::from_fn(|i| goal[i] - pos[i]);
        let yaw = self.pose.rotation[0];
        let yaw = yaw + turn_delta(yaw, aim_degrees(dz, dx) - 90., 90.);
        self.pose.rotation = [yaw, -aim_degrees(dy, dx.hypot(dz))];
        self.brain.body_yaw = yaw;
        self.brain.head_yaw = yaw;
        let speed = self.brain.guardian.speed;
        let speed = speed + 0.125 * (self.movement_speed() - speed);
        self.brain.guardian.speed = speed;
        self.brain.guardian.moving = true;
        let age = f64::from(self.ticks.wrapping_add(self.id));
        let (sin, cos) = f64::from(yaw.to_radians()).sin_cos();
        let push = (age * 0.5).sin() * 0.05;
        self.pose.motion[0] += push * cos;
        self.pose.motion[1] += (age * 0.75).sin() * 0.05 * (sin + cos) * 0.25
            + f64::from(speed) * dy / distance(pos, goal).sqrt() * 0.1;
        self.pose.motion[2] += push * sin;
    }
}
