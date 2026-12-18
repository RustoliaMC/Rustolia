use std::collections::VecDeque;

use super::*;

/// Calculate the launch vector including Canvas's half-block target adjustment,
/// trajectory samples, and the final 0.95 velocity multiplier.
pub fn calculate_jump_vector_for_angle(
    body: &Entity,
    target: Vec3,
    max_velocity: f32,
    angle: i32,
    mut collision: Option<&mut dyn FnMut(Vec3, f32, f32) -> bool>,
) -> Option<Vec3> {
    if !(1..90).contains(&angle)
        || !max_velocity.is_finite()
        || max_velocity <= 0.
        || !body.gravity.is_finite()
        || body.gravity <= 0.
    {
        return None;
    }

    let offset = target - body.position;
    let plane = Vec3::new(offset.x, 0., offset.z).normalized() * 0.5;
    let direction = target - plane - body.position;
    let azimuth = direction.z.atan2(direction.x);
    let range_sq = direction.x * direction.x + direction.z * direction.z;
    let range = range_sq.sqrt();
    let radians = angle as f32 * std::f32::consts::PI / 180.;
    let sin_double = f64::from(2. * radians).sin();
    let radians = f64::from(radians);
    let (sin, cos) = radians.sin_cos();
    let denominator = range * sin_double - 2. * direction.y * cos.powi(2);
    if !denominator.is_finite() || denominator <= 0. || range <= 0. {
        return None;
    }
    let velocity_sq = range_sq * body.gravity / denominator;
    let velocity = velocity_sq.sqrt();
    if !velocity.is_finite() || velocity <= 0. || velocity > f64::from(max_velocity) {
        return None;
    }
    let horizontal = velocity * cos;
    let (sin_azimuth, cos_azimuth) = azimuth.sin_cos();

    if let Some(clear) = collision.as_mut() {
        let samples = (range / horizontal).ceil() * 2.;
        let min_dimension = f64::from(body.long_jump_width.min(body.long_jump_height));
        if samples > f64::from(i32::MAX)
            || !samples.is_finite()
            || !min_dimension.is_finite()
            || min_dimension <= 0.
            || !body.long_jump_width.is_finite()
            || !body.long_jump_height.is_finite()
        {
            return None;
        }
        let mut previous: Option<Vec3> = None;
        let mut ri = 0.;
        for _ in 0..(samples as i32 - 1) {
            ri += range / samples;
            let yi = sin / cos * ri - ri.powi(2) * body.gravity / (2. * velocity_sq * cos.powi(2));
            let sample = body.position + Vec3::new(ri * cos_azimuth, yi, ri * sin_azimuth);
            if let Some(last) = previous {
                let transition = sample - last;
                let checks = (transition.length() / min_dimension).ceil();
                if checks > f64::from(i32::MAX) || !checks.is_finite() {
                    return None;
                }
                let step = transition.normalized() * (min_dimension * f64::from(0.9f32));
                let mut point = last;
                let checks = checks as i32;
                for i in 0..checks {
                    point = if i == checks - 1 {
                        sample
                    } else {
                        point + step
                    };
                    if !clear(point, body.long_jump_width, body.long_jump_height) {
                        return None;
                    }
                }
            }
            previous = Some(sample);
        }
    }
    Some(
        Vec3::new(
            horizontal * cos_azimuth,
            velocity * sin,
            horizontal * sin_azimuth,
        ) * f64::from(0.95f32),
    )
}

struct MidJump {
    cooldown: IntRange,
    sound: &'static str,
}
impl BehaviorHooks for MidJump {
    fn start(&mut self, c: &mut Context<'_>) {
        c.emit(Command::DiscardFriction(true));
        c.emit(Command::Pose(Pose::LongJumping));
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        !c.entity().on_ground
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        let body = c.entity();
        if body.on_ground {
            let velocity = body.velocity;
            let factor = f64::from(0.1f32);
            c.emit(Command::Velocity(Vec3::new(
                velocity.x * factor,
                velocity.y,
                velocity.z * factor,
            )));
            c.emit(Command::Sound(self.sound, 2., 1.));
        }
        c.emit(Command::DiscardFriction(false));
        c.emit(Command::Pose(Pose::Standing));
        c.memory.erase(LONG_JUMP_MID);
        c.memory.set(
            LONG_JUMP_COOLDOWN,
            self.cooldown.sample(c.world.level_random()),
        );
    }
}
pub fn long_jump_mid_jump(cooldown: IntRange, landing_sound: &'static str) -> impl BehaviorControl {
    Behavior::new(
        "LongJumpMidJump",
        [LOOK.registered(), LONG_JUMP_MID.present()],
        IntRange::fixed(100),
        MidJump {
            cooldown,
            sound: landing_sound,
        },
    )
}

#[derive(Clone, Copy, Debug)]
pub struct JumpConfig {
    pub cooldown: IntRange,
    pub height: i32,
    pub width: i32,
    pub velocity_multiplier: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct PreferredBlock {
    pub tag: &'static str,
    pub chance: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct PossibleJump {
    pub target: BlockPos,
    pub weight: u64,
}

struct LongJump<S, L> {
    config: JumpConfig,
    sound: S,
    landing: L,
    preferred: Option<PreferredBlock>,
    candidates: Vec<PossibleJump>,
    fallback: VecDeque<PossibleJump>,
    prefer: bool,
    initial: Vec3,
    chosen: Option<Vec3>,
    tries: i32,
    prepare: Tick,
}
pub fn default_acceptable_landing_spot(c: &Context<'_>, pos: BlockPos) -> bool {
    c.world.block(pos.below()).solid_render && c.world.has_zero_pathfinding_malus(c.actor, pos)
}
fn jump_behavior(
    config: JumpConfig,
    sound: impl Fn(&Context<'_>) -> &'static str,
    landing: impl Fn(&Context<'_>, BlockPos) -> bool,
    preferred: Option<PreferredBlock>,
) -> impl BehaviorControl {
    let name = if preferred.is_some() {
        "LongJumpToPreferredBlock"
    } else {
        "LongJumpToRandomPos"
    };
    Behavior::new(
        name,
        [
            LOOK.registered(),
            LONG_JUMP_COOLDOWN.absent(),
            LONG_JUMP_MID.absent(),
        ],
        IntRange::fixed(200),
        LongJump {
            config,
            sound,
            landing,
            preferred,
            candidates: Vec::new(),
            fallback: VecDeque::new(),
            prefer: false,
            initial: Vec3::ZERO,
            chosen: None,
            tries: 0,
            prepare: 0,
        },
    )
}
pub fn long_jump_to_random_pos(
    config: JumpConfig,
    sound: impl Fn(&Context<'_>) -> &'static str,
    landing: impl Fn(&Context<'_>, BlockPos) -> bool,
) -> impl BehaviorControl {
    jump_behavior(config, sound, landing, None)
}
pub fn long_jump_to_preferred_block(
    config: JumpConfig,
    sound: impl Fn(&Context<'_>) -> &'static str,
    landing: impl Fn(&Context<'_>, BlockPos) -> bool,
    preferred: PreferredBlock,
) -> impl BehaviorControl {
    jump_behavior(config, sound, landing, Some(preferred))
}

impl<S, L> LongJump<S, L> {
    fn half_cooldown(&self, c: &mut Context<'_>) {
        c.memory.set(
            LONG_JUMP_COOLDOWN,
            self.config.cooldown.sample(c.world.level_random()) / 2,
        );
    }
    fn draw(&mut self, c: &mut Context<'_>) -> Option<PossibleJump> {
        let total = self
            .candidates
            .iter()
            .try_fold(0u64, |sum, candidate| sum.checked_add(candidate.weight))?;
        if total == 0 {
            return None;
        }
        let mut index = c.world.level_random().below(total);
        let chosen = self.candidates.iter().position(|candidate| {
            if index < candidate.weight {
                true
            } else {
                index -= candidate.weight;
                false
            }
        })?;
        Some(self.candidates.remove(chosen))
    }
    fn candidate(&mut self, c: &mut Context<'_>) -> Option<PossibleJump> {
        let Some(preferred) = self.preferred.filter(|_| self.prefer) else {
            return self.draw(c);
        };
        while let Some(candidate) = self.draw(c) {
            if c.world
                .block_in_tag(candidate.target.below(), preferred.tag)
            {
                return Some(candidate);
            }
            self.fallback.push_back(candidate);
        }
        self.fallback.pop_front()
    }
}
impl<S, L> BehaviorHooks for LongJump<S, L>
where
    S: Fn(&Context<'_>) -> &'static str,
    L: Fn(&Context<'_>, BlockPos) -> bool,
{
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        let body = c.entity();
        let allowed =
            body.on_ground && !body.in_water && !body.in_lava && !c.world.block(body.block()).honey;
        if !allowed {
            self.half_cooldown(c);
        }
        allowed
    }
    fn start(&mut self, c: &mut Context<'_>) {
        self.chosen = None;
        self.tries = 20;
        self.initial = c.position();
        self.candidates.clear();
        self.fallback.clear();
        let start = c.block();
        let width = self.config.width.max(0);
        let height = self.config.height.max(0);
        for z in -width..=width {
            for y in -height..=height {
                for x in -width..=width {
                    if (x, y, z) != (0, 0, 0) {
                        let target = start.offset(x, y, z);
                        self.candidates.push(PossibleJump {
                            target,
                            weight: start.distance_squared(target).ceil() as u64,
                        });
                    }
                }
            }
        }
        self.prefer = self
            .preferred
            .is_some_and(|p| c.random().float() < p.chance);
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        let valid = self.initial == c.position()
            && self.tries > 0
            && !c.entity().in_water
            && (self.chosen.is_some() || !self.candidates.is_empty());
        if !valid && !c.memory.has(LONG_JUMP_MID) {
            self.half_cooldown(c);
            c.memory.erase(LOOK);
        }
        valid
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        let body = c.entity();
        if let Some(jump) = self.chosen {
            if c.timestamp.wrapping_sub(self.prepare) >= 40 {
                let length = jump.length();
                c.emit(Command::SetYaw(body.body_yaw));
                c.emit(Command::DiscardFriction(true));
                c.emit(Command::Velocity(
                    jump * ((length + body.jump_boost) / length),
                ));
                c.memory.set(LONG_JUMP_MID, true);
                c.emit(Command::Sound((self.sound)(c), 1., 1.));
            }
            return;
        }
        self.tries -= 1;
        let start = body.block();
        while !self.candidates.is_empty() {
            let Some(candidate) = self.candidate(c) else {
                break;
            };
            let target = candidate.target;
            if (target.x == start.x && target.z == start.z) || !(self.landing)(c, target) {
                continue;
            }
            let mut angles = [65, 70, 75, 80];
            for i in (1..angles.len()).rev() {
                angles.swap(i, c.world.shuffle_random().below((i + 1) as u64) as usize);
            }
            let max = (body.jump_strength * f64::from(self.config.velocity_multiplier)) as f32;
            let mut clear =
                |point, width, height| c.world.no_collision(c.actor, point, width, height);
            if let Some(jump) = angles.into_iter().find_map(|angle| {
                calculate_jump_vector_for_angle(
                    &body,
                    target.center(),
                    max,
                    angle,
                    Some(&mut clear),
                )
            }) {
                c.memory.set(LOOK, target.into());
                if !c
                    .world
                    .create_path(c.actor, target, 0, Some(8))
                    .is_some_and(|path| path.can_reach)
                {
                    self.chosen = Some(jump);
                    self.prepare = c.timestamp;
                    return;
                }
            }
        }
    }
}
