//! BreezeAi's standing, moving and fight activities. Expiring memories
//! in MemorySlot are checked for zero *before* decrement, hence the extra
//! tick on the jump and shoot schedules.
use super::*;
use crate::effects::Kind as Effect;

#[derive(Clone, Copy, Debug, Default)]
enum Action {
    #[default]
    Stand,
    Slide(u8),
    Inhale(Cell, u8),
    Leap {
        elapsed: u8,
        leaving_water: bool,
    },
    Shoot(u8),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Breeze {
    action: Action,
    shoot: u8,
    shoot_delay: u8,
    jump_delay: u8,
    sensor: u8,
    idle: u8,
    gaussian: Option<f64>,
}

#[derive(Default)]
pub(crate) struct Step {
    pub input: [f32; 2],
    pub swim_or_jump: bool,
    pub shot: Option<Target>,
    pub sound: Option<&'static str>,
}

fn cell(p: Point) -> Cell {
    p.map(|n| n.floor() as i32)
}

impl Mob {
    pub(crate) fn breeze_pose(&self) -> u8 {
        match self.brain.breeze.as_deref().map(|b| b.action) {
            Some(Action::Leap { .. }) => 6,
            Some(Action::Slide(_)) => 15,
            Some(Action::Shoot(_)) => 16,
            Some(Action::Inhale(_, _)) => 17,
            _ => 0,
        }
    }

    pub(in crate::mobs) fn breeze_jumping(&self) -> bool {
        matches!(
            self.brain.breeze.as_deref().map(|b| b.action),
            Some(Action::Leap { .. })
        )
    }

    pub(crate) fn breeze_step(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        targets: impl Iterator<Item = Target>,
        yaw: impl Fn(i32) -> Option<f32>,
    ) -> Step {
        let terrain = Terrain::for_mob(self, registry, block);
        let mut breeze = self.brain.breeze.take().unwrap_or_default();
        let mut random = self.brain.rng();
        *random.gaussian_cache() = breeze.gaussian.take();
        let step = breeze.tick(self, &terrain, targets, yaw, &mut random);
        breeze.gaussian = random.state().gaussian;
        self.brain.random = random.state().seed;
        self.brain.breeze = Some(breeze);
        step
    }
}

impl Breeze {
    // BreezeAttackEntitySensor considers players and iron golems in one
    // distance ordering. Existing targets get 100 ticks of sight memory.
    fn select(
        &mut self,
        mob: &mut Mob,
        terrain: &Terrain<'_>,
        targets: impl Iterator<Item = Target>,
    ) -> Option<Target> {
        self.sensor = self.sensor.saturating_sub(1);
        if self.sensor > 0 && mob.brain.prey.is_none() {
            return None;
        }
        let mut nearest = None;
        let limit = mob.follow_range().powi(2);
        let mut range = limit;
        let eyes = mob.eyes();
        for p in targets.filter(|p| p.vulnerable) {
            let d = distance_sq(mob.pose.pos, p.pos);
            if d >= limit || terrain.cell(cell(p.pos)).is_none() {
                continue;
            }
            if mob.brain.prey == Some(p.id) {
                if terrain.visible(eyes, p.eyes()) {
                    mob.brain.unseen_ticks = 0;
                } else {
                    mob.brain.unseen_ticks += 1;
                }
                if mob.brain.unseen_ticks <= 100 {
                    return Some(p);
                }
            } else if self.sensor == 0 && d < range && terrain.visible(eyes, p.eyes()) {
                nearest = Some(p);
                range = d;
            }
        }
        if self.sensor == 0 {
            self.sensor = 20;
        }
        mob.brain.prey = nearest.map(|t| t.id);
        mob.brain.unseen_ticks = 0;
        nearest
    }

    fn tick(
        &mut self,
        mob: &mut Mob,
        terrain: &Terrain<'_>,
        targets: impl Iterator<Item = Target>,
        yaw: impl Fn(i32) -> Option<f32>,
        random: &mut LegacyRandomSource,
    ) -> Step {
        self.shoot_delay = self.shoot_delay.saturating_sub(1);
        self.shoot = self.shoot.saturating_sub(1);
        self.jump_delay = self.jump_delay.saturating_sub(1);
        self.idle = self.idle.saturating_sub(1);
        let [water, lava] = mob.immersion(terrain.registry, terrain.block);
        let swim = water > mob.fluid_jump_threshold() || lava > 0.;
        let mut step = Step {
            swim_or_jump: swim && random.next_float() < 0.8,
            ..Step::default()
        };
        let target = self.select(mob, terrain, targets);
        let pos = mob.pose.pos;
        let start = cell(pos);
        match self.action {
            Action::Slide(left) => {
                while let Some(&next) = mob.brain.path.last() {
                    let [x, y, z] = terrain.waypoint(next);
                    let (dx, dz) = (x - pos[0], z - pos[2]);
                    if dx.abs() < 0.45 && dz.abs() < 0.45 && (y - pos[1]).abs() < 1. {
                        mob.brain.path.pop();
                        continue;
                    }
                    if left == 0 || !terrain.support(next) || !terrain.clear(next) {
                        break;
                    }
                    let heading = aim_degrees(dz, dx) - 90.;
                    mob.pose.rotation[0] += turn_delta(mob.pose.rotation[0], heading, 90.);
                    mob.brain.head_yaw += turn_delta(mob.brain.head_yaw, heading, 25.);
                    step.input[1] = 1.;
                    step.swim_or_jump |=
                        mob.pose.grounded && y - pos[1] > 0.6 && dx * dx + dz * dz < 1.;
                    self.action = Action::Slide(left - 1);
                    return step;
                }
                self.action = Action::Stand;
                mob.brain.path.clear();
                if target.is_some() {
                    self.shoot = 61;
                }
                return step;
            }
            Action::Leap {
                elapsed,
                leaving_water,
            } => {
                if mob.pose.grounded || (water > 0. && !leaving_water) {
                    self.action = Action::Stand;
                    step.sound = Some("minecraft:entity.breeze.land");
                    self.jump_delay = if mob.hurt_ticks > 0 { 3 } else { 11 };
                    self.shoot = 101;
                } else if elapsed >= 200 {
                    self.action = Action::Stand;
                } else {
                    self.action = Action::Leap {
                        elapsed: elapsed + 1,
                        leaving_water: leaving_water && water > 0.,
                    };
                }
                return step;
            }
            Action::Inhale(goal, left) => {
                if left > 1 {
                    self.action = Action::Inhale(goal, left - 1);
                } else if let Some(velocity) = jump_vector(mob, center(goal), random) {
                    self.action = Action::Leap {
                        elapsed: 11,
                        leaving_water: water > 0.,
                    };
                    mob.pose.motion = velocity;
                    mob.pose.rotation[0] = mob.brain.body_yaw;
                    step.sound = Some("minecraft:entity.breeze.jump");
                    step.swim_or_jump = false;
                } else {
                    self.action = Action::Stand;
                }
                return step;
            }
            Action::Shoot(elapsed) => {
                if let Some(enemy) = target
                    && elapsed < 20
                    && self.shoot > 0
                {
                    face(mob, enemy.pos);
                    if elapsed == 15 {
                        step.shot = Some(enemy);
                    }
                    self.action = Action::Shoot(elapsed + 1);
                } else {
                    self.shoot = 0;
                    self.shoot_delay = 11;
                    self.action = Action::Stand;
                }
                return step;
            }
            Action::Stand => {}
        }

        let goal = if let Some(enemy) = target {
            if self.shoot > 0 && self.shoot_delay == 0 {
                if distance_sq(pos, enemy.pos) < 256. {
                    self.action = Action::Shoot(0);
                    face(mob, enemy.pos);
                    step.sound = Some("minecraft:entity.breeze.inhale");
                    return step;
                }
                self.shoot = 0;
            }
            if self.shoot > 0 || self.jump_delay > 0 {
                return step;
            }
            let behind = |random: &mut LegacyRandomSource| {
                let heading = yaw(enemy.id)? + 180. + random.next_gaussian() as f32 * 90. / 2.;
                let radius = f64::from(4. + 4. * random.next_float());
                let dir = crate::targeting::view_vector([heading, 0.]);
                Some(std::array::from_fn(|i| enemy.pos[i] + radius * dir[i]))
            };
            if !swim
                && (mob.pose.grounded || water > 0.)
                && distance_sq(pos, enemy.pos).sqrt() as f32 > 4.
                && can_jump(terrain, start)
                && let Some(to) = behind(random)
                && let Some(goal) = jump_goal(terrain, pos, to)
            {
                self.action = Action::Inhale(goal, 11);
                let mut point = center(goal);
                point[1] += 0.5;
                face(mob, point);
                step.sound = Some("minecraft:entity.breeze.charge");
                return step;
            }
            if water > 0.
                || mob.brain.cart.is_some()
                || mob.effects.get(Effect::Levitation).is_some()
            {
                self.shoot = 61;
                return step;
            }
            if !mob.pose.grounded {
                return step;
            }
            let goal = away(terrain, pos, enemy.pos, random)
                .or_else(|| random.next_boolean().then(|| behind(random)).flatten())
                .unwrap_or_else(|| middle(pos, enemy.pos, random));
            cell(goal)
        } else {
            if self.idle > 0 {
                return step;
            }
            if random.next_bounded(3) == 0 {
                self.idle = random.next_int_inclusive(20, 100) as u8;
                return step;
            }
            let Some(goal) = terrain.destination(start, false, water > 0., random) else {
                return step;
            };
            goal
        };
        mob.brain.path = terrain.path_within(start, goal, u32::from(target.is_some()));
        if !mob.brain.path.is_empty() {
            self.action = Action::Slide(random.next_int_inclusive(20, 40) as u8);
            step.sound = Some("minecraft:entity.breeze.slide");
        }
        step
    }
}

fn face(mob: &mut Mob, point: Point) {
    let eyes = mob.eyes();
    let dx = point[0] - eyes[0];
    let dz = point[2] - eyes[2];
    let yaw = aim_degrees(dz, dx) - 90.;
    mob.pose.rotation = [yaw, -aim_degrees(point[1] - eyes[1], dx.hypot(dz))];
    mob.brain.head_yaw = yaw;
}

fn can_jump(terrain: &Terrain<'_>, start @ [x, y, z]: Cell) -> bool {
    terrain
        .cell(start)
        .is_some_and(|(id, _)| id != "minecraft:honey_block")
        && (1..=4).all(|dy| {
            terrain.cell([x, y + dy, z]).is_some_and(|(_, meta)| {
                meta.is_air
                    || matches!(
                        terrain.registry.fluid_properties(meta),
                        Ok(Some(("water", _)))
                    )
            })
        })
}

fn jump_goal(terrain: &Terrain<'_>, from: Point, to: Point) -> Option<Cell> {
    // LongJump.snapToSurface probes down, then up, with a collider ray.
    for offset in [-10., 10.] {
        let mut end = to;
        end[1] += offset;
        let Some(hit) = crate::targeting::clip_path(terrain.registry, to, end, |[x, y, z]| {
            (terrain.block)(x, y, z)
        })?
        else {
            continue;
        };
        let mut goal = cell(hit.location);
        if matches!(
            terrain.cell(goal)?.0,
            "minecraft:fire"
                | "minecraft:soul_fire"
                | "minecraft:lava"
                | "minecraft:magma_block"
                | "minecraft:cactus"
                | "minecraft:sweet_berry_bush"
                | "minecraft:wither_rose"
        ) {
            return None;
        }
        goal[1] += 1;
        let mut p = center(goal);
        p[1] += 0.5;
        if terrain.visible(from, p) || terrain.visible(from, [p[0], p[1] + 4., p[2]]) {
            return Some(goal);
        }
        return None;
    }
    None
}

fn away(
    terrain: &Terrain<'_>,
    from: Point,
    enemy: Point,
    random: &mut LegacyRandomSource,
) -> Option<Point> {
    let [x, y, z] = cell(from);
    let dx = enemy[0] - f64::from(x) - 0.5;
    let dz = enemy[2] - f64::from(z) - 0.5;
    if dx * dx + dz * dz >= 16. || (enemy[1] - f64::from(y) - 0.5).abs() >= 10. {
        return None;
    }
    let half_pi = f64::from(std::f32::consts::FRAC_PI_2);
    let direction = aim_radians(from[2] - enemy[2], from[0] - enemy[0]) - half_pi;
    let mut goal = None;
    for _ in 0..10 {
        let angle = direction + f64::from(2. * random.next_float() - 1.) * half_pi;
        let radius = random.next_double().sqrt() * 5. * f64::from(std::f32::consts::SQRT_2);
        let dx = -radius * angle.sin();
        let dz = radius * angle.cos();
        if dx.abs() > 5. || dz.abs() > 5. {
            continue;
        }
        let candidate = [
            x + dx.floor() as i32,
            y + random.next_bounded(11) - 5,
            z + dz.floor() as i32,
        ];
        if goal.is_none() && terrain.support(candidate) && terrain.clear(candidate) {
            goal = Some(center(candidate));
        }
    }
    goal.filter(|p| terrain.visible(from, *p) && distance_sq(enemy, *p) > distance_sq(enemy, from))
}

fn middle(from: Point, enemy: Point, random: &mut LegacyRandomSource) -> Point {
    let distance = distance_sq(from, enemy).sqrt();
    if distance < 1e-5 {
        return from;
    }
    let scale = (distance - (8. - 4. * random.next_double())) / distance;
    std::array::from_fn(|i| from[i] + (enemy[i] - from[i]) * scale)
}

// LongJumpUtil with checkCollision=false as used by Breeze. Subsequent
// LivingEntity.travel still resolves every swept movement against terrain.
fn jump_vector(mob: &Mob, to: Point, random: &mut LegacyRandomSource) -> Option<Point> {
    let [mut dx, y, mut dz] = std::array::from_fn(|i| to[i] - mob.pose.pos[i]);
    let horizontal = (dx * dx + dz * dz).sqrt();
    if horizontal < 1e-5 {
        return None;
    }
    dx -= dx / horizontal * 0.5;
    dz -= dz / horizontal * 0.5;
    let r2 = dx * dx + dz * dz;
    let yaw = dz.atan2(dx);
    let mut angles = [40., 55., 60., 75., 80.];
    for i in (1..angles.len()).rev() {
        angles.swap(i, random.next_bounded(i as i32 + 1) as usize);
    }
    for angle in angles {
        let pitch = f64::from(angle * std::f32::consts::PI / 180.);
        let (sin, cos) = pitch.sin_cos();
        let v = (r2 * 0.08 / (r2.sqrt() * (2. * pitch).sin() - 2. * y * cos * cos)).sqrt();
        if !v.is_finite() || v > f64::from(0.058333334f32 * mob.follow_range() as f32) {
            continue;
        }
        let scale = f64::from(0.95f32);
        let speed = v * cos;
        let mut velocity = [
            speed * yaw.cos() * scale,
            v * sin * scale,
            speed * yaw.sin() * scale,
        ];
        let boost = f64::from(0.1 * mob.effects.level(Effect::JumpBoost) as f32);
        velocity[1] += sin * boost;
        return Some(velocity);
    }
    None
}

#[test]
fn breeze_selection_uses_modified_follow_range() -> std::io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air");
    let block = |_, _, _| air;
    let mut mob = Mob::new(1, Kind::Breeze, Default::default(), false)?;
    let key = crate::attributes::Key::Follow;
    let native = mob.native_attribute(key).unwrap();
    mob.pose.pos = [0.5, 64., 0.5];
    let pos = [28.5, 64., 0.5];
    let target = Target {
        id: 2,
        pos,
        eye: 65.6,
        body: Kind::IronGolem.body(pos),
        vulnerable: true,
        lures: 0,
        tempt_range: 0.,
    };
    for (edit, expected) in [("base 32", Some(2)), ("base 20", None)] {
        assert!(mob.attributes.plugin_edit(key, &native, edit));
        assert_eq!(
            mob.follow_range(),
            if expected.is_some() { 32. } else { 20. }
        );
        let terrain = Terrain::for_mob(&mob, &registry, &block);
        let mut breeze = Breeze::default();
        assert_eq!(
            breeze
                .select(&mut mob, &terrain, [target].into_iter())
                .map(|p| p.id),
            expected
        );
    }
    Ok(())
}
