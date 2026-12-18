//! Breeze jump, shooting, and slide behavior.

use super::{BlockPos, Difficulty, Vec3};

pub trait BreezeRandom {
    fn next_float(&mut self) -> f32;
    fn next_double(&mut self) -> f64;
    fn next_gaussian(&mut self) -> f64;
    fn next_boolean(&mut self) -> bool;
    fn next_index(&mut self, upper_exclusive: usize) -> usize;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub position: Vec3,
    pub head_yaw: f32,
    pub height: f32,
    pub passenger: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Pose {
    #[default]
    Standing,
    Inhaling,
    LongJumping,
    Shooting,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreezeBody {
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub body_yaw: f32,
    pub height: f32,
    pub gravity: f64,
    pub follow_range: f64,
    pub pose: Pose,
    pub on_ground: bool,
    pub in_water: bool,
    pub in_deep_floatable_fluid: bool,
    pub in_lava: bool,
    pub passenger: bool,
    pub levitating: bool,
    pub jump_boost_power: Option<f64>,
    pub discard_friction: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BreezeBrain {
    pub attack_target: Option<Target>,
    pub walk_target: Option<WalkTarget>,
    pub jump_target: Option<BlockPos>,
    pub leaving_water: bool,
    pub hurt_by: bool,
    // A memory at TTL zero survives until the next brain tick.
    pub jump_cooldown: Option<u64>,
    pub jump_inhaling: Option<u64>,
    pub shoot: Option<u64>,
    pub shoot_charging: Option<u64>,
    pub shoot_recovering: Option<u64>,
    pub shoot_cooldown: Option<u64>,
}

impl BreezeBrain {
    pub fn expire_memories(&mut self, now: u64) {
        for slot in [
            &mut self.jump_cooldown,
            &mut self.jump_inhaling,
            &mut self.shoot,
            &mut self.shoot_charging,
            &mut self.shoot_recovering,
            &mut self.shoot_cooldown,
        ] {
            if slot.is_some_and(|until| now > until) {
                *slot = None;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkTarget {
    pub position: BlockPos,
    pub speed: f32,
    pub close_enough: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BreezeAction {
    LookAtFromEyes(Vec3),
    ChargeSound,
    JumpSound,
    LandSound,
    InhaleSound,
    ShootSound,
    WindCharge {
        direction: Vec3,
        speed: f32,
        uncertainty: i32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BreezeBehavior {
    LongJump,
    Shoot,
    ShootWhenStuck,
    Slide,
}

pub trait BreezeWorld {
    /// Collision-shape raycast with fluids ignored. Returns the exact hit point.
    fn clip_collider(&self, from: Vec3, to: Vec3) -> Option<Vec3>;
    fn is_honey(&self, pos: BlockPos) -> bool;
    fn is_air_or_water(&self, pos: BlockPos) -> bool;
    fn is_dangerous_landing_surface(&self, pos: BlockPos) -> bool;
    fn behavior_tick_rate(&self, _behavior: BreezeBehavior) -> Option<u64> {
        None
    }
    /// The level RNG advances with a bounded draw even for fixed durations.
    fn consume_behavior_duration_draw(&mut self);
    fn random_position_away(
        &mut self,
        body: &BreezeBody,
        target: Vec3,
        horizontal: i32,
        vertical: i32,
    ) -> Option<Vec3>;
}

#[derive(Default)]
struct BehaviorClock {
    running: bool,
    end: u64,
}

impl BehaviorClock {
    fn can_start(&self, now: u64, world: &impl BreezeWorld, behavior: BreezeBehavior) -> bool {
        !self.running
            && world
                .behavior_tick_rate(behavior)
                .is_none_or(|rate| now >= self.end.saturating_add(rate))
    }

    fn start(&mut self, now: u64, duration: u64, world: &mut impl BreezeWorld) {
        world.consume_behavior_duration_draw();
        self.end = now.saturating_add(duration);
        self.running = true;
    }
}

pub struct BreezeUtil;

impl BreezeUtil {
    pub fn random_point_behind_target(target: Target, random: &mut impl BreezeRandom) -> Vec3 {
        let view_angle = target.head_yaw + 180. + random.next_gaussian() as f32 * 90. / 2.;
        let radius = 4. + random.next_float() * 4.;
        let angle = -view_angle * (std::f32::consts::PI / 180.) - std::f32::consts::PI;
        let angle = f64::from(angle) * 10430.378350470453;
        let sin_index = angle as i64 & 65535;
        let cos_index = (angle + 16384.) as i64 & 65535;
        let table_value = |index: i64| (index as f64 / 10430.378350470453).sin() as f32;
        let direction = Vec3::new(
            f64::from(-table_value(sin_index)),
            0.,
            f64::from(-table_value(cos_index)),
        );
        target.position + direction * f64::from(radius)
    }

    pub fn has_line_of_sight(world: &impl BreezeWorld, body: &BreezeBody, target: Vec3) -> bool {
        (target - body.position).length() <= body.follow_range.max(50.)
            && world.clip_collider(body.position, target).is_none()
    }
}

#[derive(Default)]
pub struct LongJump {
    clock: BehaviorClock,
}

impl LongJump {
    pub fn can_run(
        world: &impl BreezeWorld,
        body: &BreezeBody,
        brain: &mut BreezeBrain,
        random: &mut impl BreezeRandom,
    ) -> bool {
        if !(body.on_ground || body.in_water) || body.in_deep_floatable_fluid || body.in_lava {
            return false;
        }
        if brain.jump_target.is_some() {
            return true;
        }
        let Some(target) = brain.attack_target else {
            return false;
        };
        let delta = target.position - body.position;
        if delta.length_squared() >= body.follow_range * body.follow_range {
            brain.attack_target = None;
            return false;
        }
        if delta.length() as f32 - 4. <= 0. {
            return false;
        }
        let current = BlockPos::containing(body.position);
        if world.is_honey(current)
            || !(1..=4).all(|y| world.is_air_or_water(current.offset(0, y, 0)))
        {
            return false;
        }
        let destination = BreezeUtil::random_point_behind_target(target, random);
        let Some(hit) = world
            .clip_collider(destination, destination + Vec3::new(0., -10., 0.))
            .or_else(|| world.clip_collider(destination, destination + Vec3::new(0., 10., 0.)))
        else {
            return false;
        };
        let pos = BlockPos::containing(hit).offset(0, 1, 0);
        if world.is_dangerous_landing_surface(pos.offset(0, -1, 0))
            || !(BreezeUtil::has_line_of_sight(world, body, pos.center())
                || BreezeUtil::has_line_of_sight(world, body, pos.offset(0, 4, 0).center()))
        {
            return false;
        }
        brain.jump_target = Some(pos);
        true
    }

    pub fn try_start(
        &mut self,
        now: u64,
        world: &mut impl BreezeWorld,
        body: &mut BreezeBody,
        brain: &mut BreezeBrain,
        random: &mut impl BreezeRandom,
        mut emit: impl FnMut(BreezeAction),
    ) -> bool {
        if !self.clock.can_start(now, world, BreezeBehavior::LongJump)
            || brain.attack_target.is_none()
            || brain.jump_cooldown.is_some()
            || brain.shoot.is_some()
            || brain.walk_target.is_some()
            || !Self::can_run(world, body, brain, random)
        {
            return false;
        }
        self.clock.start(now, 200, world);
        brain.jump_inhaling.get_or_insert(now.saturating_add(10));
        body.pose = Pose::Inhaling;
        emit(BreezeAction::ChargeSound);
        if let Some(target) = brain.jump_target {
            emit(BreezeAction::LookAtFromEyes(target.center()));
        }
        true
    }

    pub fn tick(
        &mut self,
        now: u64,
        body: &mut BreezeBody,
        brain: &mut BreezeBrain,
        random: &mut impl BreezeRandom,
        mut emit: impl FnMut(BreezeAction),
    ) {
        if !self.clock.running {
            return;
        }
        if now > self.clock.end || body.pose == Pose::Standing || brain.jump_cooldown.is_some() {
            self.stop(body, brain);
            return;
        }
        if !body.in_water {
            brain.leaving_water = false;
        }
        if body.pose == Pose::Inhaling && brain.jump_inhaling.is_none() {
            let Some(velocity) = brain
                .jump_target
                .and_then(|pos| Self::optimal_jump_vector(body, random, pos.bottom_center()))
            else {
                body.pose = Pose::Standing;
                return;
            };
            if body.in_water {
                brain.leaving_water = true;
            }
            emit(BreezeAction::JumpSound);
            body.pose = Pose::LongJumping;
            body.yaw = body.body_yaw;
            body.discard_friction = true;
            body.velocity = velocity;
        } else if body.pose == Pose::LongJumping
            && (body.on_ground || body.in_water && !brain.leaving_water)
        {
            emit(BreezeAction::LandSound);
            body.pose = Pose::Standing;
            body.discard_friction = false;
            brain.jump_cooldown = Some(now.saturating_add(if brain.hurt_by { 2 } else { 10 }));
            brain.shoot = Some(now.saturating_add(100));
        }
    }

    pub fn stop(&mut self, body: &mut BreezeBody, brain: &mut BreezeBrain) {
        self.clock.running = false;
        if matches!(body.pose, Pose::LongJumping | Pose::Inhaling) {
            body.pose = Pose::Standing;
        }
        brain.jump_target = None;
        brain.jump_inhaling = None;
        brain.leaving_water = false;
    }

    pub fn optimal_jump_vector(
        body: &BreezeBody,
        random: &mut impl BreezeRandom,
        target: Vec3,
    ) -> Option<Vec3> {
        let mut angles = [40, 55, 60, 75, 80];
        for n in (2..=angles.len()).rev() {
            let index = random.next_index(n);
            assert!(index < n, "random index must be below its exclusive bound");
            angles.swap(n - 1, index);
        }
        let max = 0.058333334_f32 * body.follow_range as f32;
        let delta = target - body.position;
        let direction = target - delta.horizontal().normalized() * 0.5 - body.position;
        let r2 = direction.horizontal().length_squared();
        let r = r2.sqrt();
        let heading = direction.z.atan2(direction.x);
        angles.into_iter().find_map(|angle| {
            let theta = angle as f32 * std::f32::consts::PI / 180.;
            let (sin, cos) = f64::from(theta).sin_cos();
            let v = (r2 * body.gravity
                / (r * f64::from(2. * theta).sin() - 2. * direction.y * cos.powi(2)))
            .sqrt();
            if !v.is_finite() || v > f64::from(max) {
                return None;
            }
            let mut velocity = Vec3::new(v * cos * heading.cos(), v * sin, v * cos * heading.sin())
                * f64::from(0.95_f32);
            if let Some(boost) = body.jump_boost_power {
                velocity.y += velocity.normalized().y * boost;
            }
            Some(velocity)
        })
    }
}

#[derive(Default)]
pub struct Shoot {
    clock: BehaviorClock,
}

impl Shoot {
    pub fn try_start(
        &mut self,
        now: u64,
        world: &mut impl BreezeWorld,
        body: &mut BreezeBody,
        brain: &mut BreezeBrain,
        mut emit: impl FnMut(BreezeAction),
    ) -> bool {
        if !self.clock.can_start(now, world, BreezeBehavior::Shoot)
            || body.pose != Pose::Standing
            || brain.shoot.is_none()
            || brain.shoot_cooldown.is_some()
            || brain.shoot_charging.is_some()
            || brain.shoot_recovering.is_some()
            || brain.walk_target.is_some()
            || brain.jump_target.is_some()
        {
            return false;
        }
        let Some(target) = brain.attack_target else {
            return false;
        };
        if (target.position - body.position).length_squared() >= 256. {
            brain.shoot = None;
            return false;
        }
        self.clock.start(now, 20, world);
        body.pose = Pose::Shooting;
        brain.shoot_charging = Some(now.saturating_add(15));
        emit(BreezeAction::InhaleSound);
        true
    }

    pub fn tick(
        &mut self,
        now: u64,
        body: &mut BreezeBody,
        brain: &mut BreezeBrain,
        difficulty: Difficulty,
        mut emit: impl FnMut(BreezeAction),
    ) {
        if !self.clock.running {
            return;
        }
        if now > self.clock.end || brain.shoot.is_none() {
            self.stop(now, body, brain);
            return;
        }
        let Some(target) = brain.attack_target else {
            self.stop(now, body, brain);
            return;
        };
        emit(BreezeAction::LookAtFromEyes(target.position));
        if brain.shoot_charging.is_none() && brain.shoot_recovering.is_none() {
            brain.shoot_recovering = Some(now.saturating_add(4));
            let mut delta = target.position - body.position;
            let height_fraction = if target.passenger { 0.8 } else { 0.3 };
            let firing_y = body.position.y + f64::from(body.height / 2.) + f64::from(0.3_f32);
            delta.y = target.position.y + f64::from(target.height) * height_fraction - firing_y;
            emit(BreezeAction::WindCharge {
                direction: delta,
                speed: 0.7,
                uncertainty: 5 - i32::from(difficulty as u8) * 4,
            });
            emit(BreezeAction::ShootSound);
        }
    }

    pub fn stop(&mut self, now: u64, body: &mut BreezeBody, brain: &mut BreezeBrain) {
        self.clock.running = false;
        if body.pose == Pose::Shooting {
            body.pose = Pose::Standing;
        }
        brain.shoot_cooldown = Some(now.saturating_add(10));
        brain.shoot = None;
    }
}

#[derive(Default)]
pub struct ShootWhenStuck {
    clock: BehaviorClock,
}

impl ShootWhenStuck {
    pub fn try_start(
        &mut self,
        now: u64,
        world: &mut impl BreezeWorld,
        body: &BreezeBody,
        brain: &mut BreezeBrain,
    ) -> bool {
        if self
            .clock
            .can_start(now, world, BreezeBehavior::ShootWhenStuck)
            && brain.attack_target.is_some()
            && brain.jump_inhaling.is_none()
            && brain.jump_target.is_none()
            && brain.walk_target.is_none()
            && brain.shoot.is_none()
            && (body.passenger || body.in_water || body.levitating)
        {
            self.clock.start(now, 60, world);
            brain.shoot = Some(now.saturating_add(60));
            self.clock.running = false;
            return true;
        }
        false
    }
}

#[derive(Default)]
pub struct Slide {
    clock: BehaviorClock,
}

impl Slide {
    pub fn try_start(
        &mut self,
        now: u64,
        world: &mut impl BreezeWorld,
        body: &BreezeBody,
        brain: &mut BreezeBrain,
        random: &mut impl BreezeRandom,
    ) -> bool {
        if !self.clock.can_start(now, world, BreezeBehavior::Slide)
            || !body.on_ground
            || body.in_water
            || body.pose != Pose::Standing
            || brain.walk_target.is_some()
            || brain.jump_cooldown.is_some()
            || brain.shoot.is_some()
        {
            return false;
        }
        let Some(enemy) = brain.attack_target else {
            return false;
        };
        self.clock.start(now, 60, world);
        let offset = enemy.position - BlockPos::containing(body.position).center();
        let mut position = None;
        if offset.horizontal().length_squared() < 16. && offset.y.abs() < 10. {
            position = world
                .random_position_away(body, enemy.position, 5, 5)
                .filter(|&point| {
                    BreezeUtil::has_line_of_sight(world, body, point)
                        && (enemy.position - point).length_squared()
                            > (enemy.position - body.position).length_squared()
                });
        }
        let position = position.unwrap_or_else(|| {
            if random.next_boolean() {
                BreezeUtil::random_point_behind_target(enemy, random)
            } else {
                let direction = enemy.position - body.position;
                let distance = direction.length() - (8. - random.next_double() * 4.);
                body.position + direction.normalized() * distance
            }
        });
        brain.walk_target = Some(WalkTarget {
            position: BlockPos::containing(position),
            speed: 0.6,
            close_enough: 1,
        });
        self.clock.running = false;
        true
    }
}
