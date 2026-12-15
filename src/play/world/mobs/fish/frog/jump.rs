//! LongJumpToPreferredBlock, LongJumpMidJump and Croak. Samples of the
//! arc use the active owner's solid shapes. Actual travel still sweeps
//! each tick, so a block added while preparing the jump remains solid.
use super::*;

impl Schools<'_> {
    fn jump_space(&self, mob: &Mob, point: Point) -> bool {
        let body = mob.body(point);
        let [x0, y0, z0] = cell(body.min);
        let [x1, y1, z1] = cell(body.max);
        for x in x0..=x1 {
            for z in z0..=z1 {
                if !self.active(ChunkPos::new(x >> 4, z >> 4)) {
                    return false;
                }
                for y in y0..=y1 {
                    let Some(shapes) =
                        (self.block)(x, y, z).and_then(|id| self.sim.registry.collision_boxes(id))
                    else {
                        return false;
                    };
                    let offset = [x, y, z].map(f64::from);
                    if shapes.iter().any(|s| {
                        (0..3).all(|i| {
                            s.min[i] + offset[i] < body.max[i] && s.max[i] + offset[i] > body.min[i]
                        })
                    }) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn arc(&self, mob: &Mob, at: Cell, rng: &mut impl RandomSource) -> Option<Point> {
        let to = center(at);
        let [dx, dy, dz] = std::array::from_fn(|i| to[i] - mob.pose.pos[i]);
        let horizontal = dx.hypot(dz);
        let r = horizontal - 0.5;
        if r <= 0. {
            return None;
        }
        let mut angles = [65., 70., 75., 80.];
        for i in (1..angles.len()).rev() {
            angles.swap(i, rng.next_bounded(i as i32 + 1) as usize);
        }
        for angle in angles {
            let pitch = f64::from(angle * std::f32::consts::PI / 180.);
            let (s, c) = pitch.sin_cos();
            let v = (r * r * 0.08 / (r * (2. * pitch).sin() - 2. * dy * c * c)).sqrt();
            if !v.is_finite() || v > 0.42 * f64::from(3.5714288f32) {
                continue;
            }
            let direction = [dx / horizontal * c, s, dz / horizontal * c];
            let duration = r / (c * v);
            let samples = (duration * v * 3.).ceil() as i32;
            if samples > 128
                || !(1..samples).all(|i| {
                    let t = duration * f64::from(i) / f64::from(samples);
                    let mut point = std::array::from_fn(|k| mob.pose.pos[k] + t * v * direction[k]);
                    point[1] -= 0.04 * t * t;
                    self.jump_space(mob, point)
                })
            {
                continue;
            }
            let speed = v * f64::from(0.95f32)
                + f64::from(mob.effects.level(crate::effects::Kind::JumpBoost)) * 0.1;
            return Some(direction.map(|d| d * speed));
        }
        None
    }

    pub(in crate::play::world::mobs) fn jump_target(
        &self,
        mob: &Mob,
        rng: &mut impl RandomSource,
    ) -> Option<Point> {
        let [x, y, z] = cell(mob.pose.pos);
        let mut choices = Vec::new();
        let mut total = 0;
        let (radius, height) = if mob.kind == Kind::Goat {
            (5, 5)
        } else {
            (4, 2)
        };
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx == 0 && dz == 0 || !self.active(ChunkPos::new((x + dx) >> 4, (z + dz) >> 4)) {
                    continue;
                }
                for dy in -height..=height {
                    let at = [x + dx, y + dy, z + dz];
                    if !self.frog_air(at) || !self.frog_air([at[0], at[1] + 1, at[2]]) {
                        continue;
                    }
                    let Some(id) = (self.block)(at[0], at[1] - 1, at[2]) else {
                        continue;
                    };
                    let Some(b) = self.sim.registry.block_metadata(id) else {
                        continue;
                    };
                    if b.has_fluid || !b.collision.iter().any(|c| c.max[1] == 1.) {
                        continue;
                    }
                    let weight = dx * dx + dy * dy + dz * dz;
                    total += weight;
                    choices.push((at, weight));
                }
            }
        }
        // Limit pathfinder evaluations per decision even on flat platforms.
        for _ in 0..8 {
            if choices.is_empty() {
                break;
            }
            let mut n = rng.next_bounded(total);
            let index = choices.iter().position(|(_, w)| {
                n -= *w;
                n < 0
            })?;
            let (at, w) = choices.swap_remove(index);
            total -= w;
            if (at[1] - y).abs() < 2 && mob.reaches_poi(&self.sim.registry, self.block, at, 0) {
                continue;
            }
            if let Some(velocity) = self.arc(mob, at, rng) {
                return Some(velocity);
            }
        }
        None
    }

    pub(super) fn frog_jump(&self, mob: &mut Mob, water: bool, busy: bool) -> bool {
        let mut random = mob.brain.rng();
        let f = mob.frog.as_mut().unwrap();
        f.jump_cooldown = (f.jump_cooldown - 1).max(0);
        if f.pose == 6 {
            if !mob.pose.grounded && !water {
                return true;
            }
            f.pose = 0;
            f.jump_cooldown = random.next_int_inclusive(100, 140);
            self.sim
                .play_sound("minecraft:entity.frog.step", 6, mob.pose.pos, 2., 1.);
            mob.brain.random = random.state().seed;
            return false;
        }
        if f.pose == 9 {
            return false;
        }
        if busy || f.pregnant || water || !mob.pose.grounded {
            f.pose = 0;
            f.animation = 0;
            f.launch = None;
            return false;
        }
        if f.pose == 8 {
            f.animation += 1;
            if f.animation < 60 {
                return true;
            }
            f.animation = 0;
            f.pose = 0;
        }
        if let Some((origin, v)) = f.launch {
            if distance(mob.pose.pos, origin) > 1e-6 {
                f.launch = None;
                f.jump_cooldown = random.next_int_inclusive(100, 140) / 2;
                mob.brain.random = random.state().seed;
                return false;
            }
            f.animation += 1;
            if f.animation >= 40 {
                f.launch = None;
                f.animation = 0;
                f.pose = 6;
                mob.pose.grounded = false;
                mob.pose.motion = v;
                mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                self.sim
                    .play_sound("minecraft:entity.frog.long_jump", 6, mob.pose.pos, 1., 1.);
            }
            return true;
        }
        if f.jump_cooldown == 0 {
            let jump = self.jump_target(mob, &mut random);
            let frog = mob.frog.as_mut().unwrap();
            if let Some(velocity) = jump {
                let yaw = crate::mobs::aim_degrees(velocity[2], velocity[0]) - 90.;
                mob.pose.rotation[0] = yaw;
                mob.brain.body_yaw = yaw;
                mob.brain.head_yaw = yaw;
                mob.brain.path.clear();
                frog.launch = Some((mob.pose.pos, velocity));
                frog.animation = 0;
            } else {
                frog.jump_cooldown = random.next_int_inclusive(100, 140) / 2;
            }
            mob.brain.random = random.state().seed;
            return jump.is_some();
        }
        if mob.brain.path.is_empty() && mob.ticks.wrapping_add(mob.id).rem_euclid(20) == 0 {
            if random.next_bounded(5) == 0 {
                f.pose = 8;
                f.animation = 0;
            }
            mob.brain.random = random.state().seed;
        }
        f.pose == 8
    }
}
