//! PhantomAttackPlayerTargetGoal, PhantomAttackStrategyGoal, circle and
//! sweep movement. Like other mob goals, target changes stay on the owner.
use super::*;
use crate::mobs::{Phantom, Strike, Target, TargetFilter, TargetReason};
use crate::physics::{sin_cos_degrees, sin_cos_radians};
use crate::random::RandomSource;

mod spawn;

type Point = [f64; 3];
type Block<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;

fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn wrap(angle: f32) -> f32 {
    (angle + 180.).rem_euclid(360.) - 180.
}

fn anchor_above(state: &mut Phantom, target: Target, sea: i32, rng: &mut impl RandomSource) {
    if state.anchor.is_some() {
        let [x, y, z] = target.pos.map(|v| v.floor() as i32);
        let h = y + 20 + rng.next_bounded(20);
        state.anchor = Some([x, if h < sea { sea + 1 } else { h }, z]);
    }
}

fn select_next(state: &mut Phantom, at: [i32; 3]) {
    let [x, y, z] = state.anchor.get_or_insert(at).map(f64::from);
    state.angle += state.direction * 15. * (std::f32::consts::PI / 180.);
    let (sin, cos) = sin_cos_radians(state.angle);
    state.destination = [
        x + f64::from(state.radius * cos),
        y + f64::from(-4. + state.height),
        z + f64::from(state.radius * sin),
    ];
}

fn circle(
    state: &mut Phantom,
    pos: Point,
    empty: impl Fn(i32, i32, i32) -> bool,
    rng: &mut impl RandomSource,
) {
    let at @ [x, y, z] = pos.map(|v| v.floor() as i32);
    if state.radius == 0. {
        state.radius = 5. + rng.next_float() * 10.;
        state.height = -4. + rng.next_float() * 9.;
        state.direction = if rng.next_boolean() { 1. } else { -1. };
        select_next(state, at);
    }
    // The move target goals are evaluated on alternate AI ticks.
    if rng.next_bounded(175) == 0 {
        state.height = -4. + rng.next_float() * 9.;
    }
    if rng.next_bounded(125) == 0 {
        state.radius += 1.;
        if state.radius > 15. {
            state.radius = 5.;
            state.direction *= -1.;
        }
    }
    if rng.next_bounded(225) == 0 {
        state.angle = rng.next_float() * std::f32::consts::TAU;
        select_next(state, at);
    }
    if distance(pos, state.destination) < 4. {
        select_next(state, at);
    }
    if state.destination[1] < pos[1] && !empty(x, y - 1, z) {
        state.height = state.height.max(1.);
        select_next(state, at);
    }
    if state.destination[1] > pos[1] && !empty(x, y + 1, z) {
        state.height = state.height.min(-1.);
        select_next(state, at);
    }
}

fn move_control(state: &mut Phantom, pose: &mut EntityPose) {
    if state.collision {
        pose.rotation[0] += 180.;
        state.speed = 0.1;
    }
    let [mut dx, dy, mut dz] = std::array::from_fn(|i| state.destination[i] - pose.pos[i]);
    let horizontal = (dx * dx + dz * dz).sqrt();
    if horizontal <= f64::from(1e-5f32) {
        return;
    }
    let scale = 1. - (dy * f64::from(0.7f32)).abs() / horizontal;
    dx *= scale;
    dz *= scale;
    let horizontal2 = dx * dx + dz * dz;
    let len = (horizontal2 + dy * dy).sqrt();
    let previous = pose.rotation[0];
    let heading = crate::mobs::aim_radians(dz, dx) as f32 * (180. / std::f32::consts::PI);
    let from = wrap(previous + 90.);
    pose.rotation[0] = from + wrap(heading - from).clamp(-4., 4.) - 90.;
    let (target, rate) = if wrap(previous - pose.rotation[0]).abs() < 3. {
        (1.8, 0.005 * (1.8 / state.speed))
    } else {
        (0.2, 0.025)
    };
    state.speed += (target - state.speed).clamp(-rate, rate);
    pose.rotation[1] = -crate::mobs::aim_degrees(-dy, horizontal2.sqrt());
    let (sin, cos) = sin_cos_degrees(pose.rotation[0] + 90.);
    let pitch = sin_cos_degrees(pose.rotation[1]).0;
    let desired = [
        f64::from(state.speed * cos) * (dx / len).abs(),
        f64::from(state.speed * pitch) * (dy / len).abs(),
        f64::from(state.speed * sin) * (dz / len).abs(),
    ];
    for (v, goal) in pose.motion.iter_mut().zip(desired) {
        *v += (goal - *v) * 0.2;
    }
}

impl Simulation {
    fn phantom_target(
        &self,
        mob: &mut Mob,
        players: &[Target],
        filter: &TargetFilter<'_>,
        block: &Block<'_>,
    ) -> Option<Target> {
        let eyes = mob.eyes();
        let old = mob.brain.prey;
        let visible = |player: &Target| {
            player.vulnerable
                && crate::targeting::clear_path(
                    &self.registry,
                    eyes,
                    [player.pos[0], player.eye, player.pos[2]],
                    |[x, y, z]| block(x, y, z),
                ) == Some(true)
        };
        let last = players.iter().copied().find(|p| Some(p.id) == old);
        if last.as_ref().is_some_and(visible) {
            return last;
        }
        if old.is_some() {
            return filter(mob, old, None, TargetReason::ForgotTarget).unwrap_or(last);
        }
        let state = mob.phantom.as_mut().unwrap();
        if state.next_scan > 0 {
            state.next_scan -= 1;
            return None;
        }
        state.next_scan = 30;
        let mut area = mob.body(mob.pose.pos);
        for (i, d) in [16., 64., 16.].into_iter().enumerate() {
            area.min[i] -= d;
            area.max[i] += d;
        }
        let mut candidates: Vec<_> = players
            .iter()
            .copied()
            .filter(|p| {
                area.intersects_entity(&p.body)
                    && distance(mob.pose.pos, p.pos) <= 64. * 64.
                    && visible(p)
            })
            .collect();
        candidates.sort_by(|a, b| b.pos[1].total_cmp(&a.pos[1]));
        let candidate = candidates.into_iter().find(|target| {
            let threshold = self.phantoms.insomnia_ticks;
            !self.phantoms.insomniacs_only
                || threshold > 0
                    && self
                        .players
                        .phantom_rest(target.id)
                        .is_some_and(|(_, elapsed)| elapsed >= threshold)
        })?;
        filter(mob, None, Some(candidate), TargetReason::ClosestPlayer).flatten()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(super) fn phantom_ai(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        players: &[Target],
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        filter: &TargetFilter<'_>,
        block: &Block<'_>,
        hissing: &mut Vec<i32>,
    ) -> io::Result<Option<Strike>> {
        let mut attack = None;
        if mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0 {
            let mut rng = mob.brain.rng();
            let old = mob.brain.prey;
            // PhantomSweepAttackGoal.stop clears its target after a bite,
            // horizontal collision, or damage. The target scan has its own
            // cooldown and can later select a different player.
            let mut target = if std::mem::take(&mut mob.phantom.as_mut().unwrap().stop_sweep) {
                filter(mob, old, None, TargetReason::ForgotTarget)
                    .unwrap_or_else(|| players.iter().copied().find(|p| Some(p.id) == old))
            } else {
                self.phantom_target(mob, players, filter, block)
            };
            let state = mob.phantom.as_ref().unwrap();
            if state.sweeping && target.is_some() && mob.ticks > state.next_cat_check {
                let mut area = mob.body(mob.pose.pos);
                area.min = area.min.map(|v| v - 16.);
                area.max = area.max.map(|v| v + 16.);
                let before = hissing.len();
                for (pos, group) in groups {
                    let here = mob.pose.chunk();
                    if pos.x.abs_diff(here.x) > 2 || pos.z.abs_diff(here.z) > 2 {
                        continue;
                    }
                    for cat in group
                        .iter()
                        .filter(|m| m.kind == Kind::Cat && m.health > 0.)
                    {
                        if area.intersects_entity(&cat.body(cat.pose.pos)) {
                            hissing.push(cat.id);
                        }
                    }
                }
                if hissing.len() > before {
                    target = filter(mob, old, None, TargetReason::ForgotTarget).unwrap_or(target);
                }
                mob.phantom.as_mut().unwrap().next_cat_check = mob.ticks.saturating_add(20);
            }
            let attack_damage = mob.melee_damage();
            let dimensions = mob.dimensions();
            let state = mob.phantom.as_mut().unwrap();
            mob.brain.prey = target.map(|p| p.id);
            if mob.brain.prey != old {
                state.sweeping = false;
                if let Some(player) = target {
                    state.next_sweep = 5;
                    anchor_above(state, player, self.sea_level, &mut rng);
                } else if let Some([x, _, z]) = state.anchor
                    && let Some(chunk) = chunks.get(&ChunkPos::new(x >> 4, z >> 4))
                {
                    let top = population::surface_with_leaves(
                        &chunk.chunk.read().unwrap(),
                        &self.registry,
                        x,
                        z,
                    )?;
                    state.anchor = Some([x, top + 10 + rng.next_bounded(20), z]);
                }
            }
            if let Some(player) = target
                && !state.sweeping
            {
                state.next_sweep -= 1;
                if state.next_sweep <= 0 {
                    state.sweeping = true;
                    state.radius = 0.;
                    anchor_above(state, player, self.sea_level, &mut rng);
                    state.next_sweep = (8 + rng.next_bounded(4)) * 10;
                    if !mob.silent {
                        self.play_sound(
                            "minecraft:entity.phantom.swoop",
                            5,
                            mob.pose.pos,
                            10.,
                            0.95 + rng.next_float() * 0.1,
                        );
                    }
                }
            }
            if state.sweeping
                && let Some(player) = target
            {
                state.destination = [
                    player.pos[0],
                    (player.body.min[1] + player.body.max[1]) * 0.5,
                    player.pos[2],
                ];
                let strike = Strike {
                    dimensions,
                    kind: mob.kind,
                    damage: attack_damage,
                    target: player.id,
                    source: mob.id,
                    uuid: mob.uuid,
                    pose: mob.pose,
                    health: mob.health,
                    burning: false,
                    armed: false,
                    trial_knockback: false,
                    baby_zombie: false,
                };
                if strike.in_reach(&player.body) {
                    state.sweeping = false;
                    attack = Some(strike);
                    if !mob.silent
                        && let Some(loaded) = chunks.get(&mob.pose.chunk())
                    {
                        loaded.effects.level_event_data(
                            mob.pose.pos.map(|v| v.floor() as i32),
                            1039,
                            0,
                        );
                    }
                } else if state.collision || mob.hurt_ticks > 0 {
                    state.sweeping = false;
                }
                state.stop_sweep = !state.sweeping;
            } else {
                circle(
                    state,
                    mob.pose.pos,
                    |x, y, z| {
                        block(x, y, z)
                            .and_then(|id| self.registry.block_metadata(id))
                            .is_some_and(|s| s.is_air)
                    },
                    &mut rng,
                );
            }
            mob.brain.random = rng.state().seed;
        }
        move_control(mob.phantom.as_mut().unwrap(), &mut mob.pose);
        mob.brain.body_yaw = mob.pose.rotation[0];
        mob.brain.head_yaw = mob.pose.rotation[0];
        Ok(attack)
    }
}
