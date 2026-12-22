//! WitherBoss keeps independent side-head targets and attack clocks.
//! Only Invul is saved. The remaining timers restart on entity load.
use super::{Kind, Mob, Target, TargetFilter, TargetReason, Volley, aim_degrees};
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;

type Point = [f64; 3];

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wither {
    pub invulnerable: i32,
    pub heads: [i32; 3],
    pub destroy: u8,
    idle: [i32; 2],
    update: [i32; 2],
    hurt: u32,
    main: i32,
    drift: Option<Point>,
}

impl Wither {
    pub(crate) fn data(&self) -> [i32; 4] {
        [
            self.heads[0],
            self.heads[1],
            self.heads[2],
            self.invulnerable,
        ]
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn aim(target: Target) -> Point {
    let [x, y, z] = target.pos;
    [x, (y + target.eye) * 0.5, z]
}

impl Mob {
    pub(crate) fn wither_friend_damage(
        &self,
        registry: &RegistrySnapshot,
        attacker: Option<&str>,
    ) -> bool {
        self.kind == Kind::Wither
            && attacker.is_some_and(|kind| {
                if kind == Kind::Wither.id() {
                    return true;
                }
                registry
                    .tag_ids("minecraft:entity_type", "minecraft:wither_friends")
                    .ok()
                    .flatten()
                    .map_or_else(
                        || Kind::from_id(kind).is_some_and(Kind::undead),
                        |ids| {
                            registry
                                .id("minecraft:entity_type", kind)
                                .is_some_and(|id| ids.contains(&id))
                        },
                    )
            })
    }

    pub(super) fn wither_damage(&mut self, registry: &RegistrySnapshot, cause: &str) -> bool {
        let tags = crate::armor::tags::DamageTags::new(registry, cause);
        let powered = self.health <= self.max_health() * 0.5;
        let Some(state) = self.wither.as_mut() else {
            return true;
        };
        if tags.has("minecraft:wither_immune_to")
            || cause == "minecraft:wither_skull"
            || state.invulnerable > 0 && !tags.has("minecraft:bypasses_invulnerability")
            || powered
                && matches!(
                    cause,
                    "minecraft:arrow" | "minecraft:trident" | "minecraft:wind_charge"
                )
        {
            return false;
        }
        if state.destroy == 0 {
            state.destroy = 20;
        }
        for idle in &mut state.idle {
            *idle = idle.saturating_add(3);
        }
        true
    }

    fn skull(&self, head: usize, goal: Point) -> Volley {
        let mut pos = self.pose.pos;
        let scale = f64::from(self.body_scale());
        if head == 0 {
            pos[1] += f64::from(3.0 * self.body_scale());
        } else {
            let angle = (self.pose.rotation[0] + 180. * (head - 1) as f32).to_radians();
            pos[0] += f64::from(angle.cos()) * 1.3 * scale;
            pos[1] += f64::from(2.2 * self.body_scale());
            pos[2] += f64::from(angle.sin()) * 1.3 * scale;
        }
        let length = distance(goal, pos).sqrt();
        let direction = if length < 1e-5 {
            [0.; 3]
        } else {
            std::array::from_fn(|i| (goal[i] - pos[i]) / length)
        };
        Volley {
            pos,
            direction,
            rotation: self.pose.rotation,
        }
    }

    pub(crate) fn wither_goals(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        candidates: &[Target],
        filter: &TargetFilter<'_>,
        idle_fire: bool,
    ) -> Vec<(Volley, bool)> {
        let mut state = **self.wither.as_ref().unwrap();
        let mut shots = Vec::new();
        let origin = self.pose.pos;
        let eyes = self.eyes();
        let range = self.follow_range().powi(2);
        let visible = |t: Target| {
            crate::targeting::clear_path(
                registry,
                eyes,
                [t.pos[0], t.eye, t.pos[2]],
                |[x, y, z]| block(x, y, z),
            ) == Some(true)
        };
        let find = |id| candidates.iter().copied().find(|t| t.id == id);
        let current = find(state.heads[0]).filter(|t| distance(origin, t.pos) <= range);
        let powered = self.health <= self.max_health() / 2.;
        let mut random = self.brain.rng();
        let velocity = &mut self.pose.motion;
        velocity[1] *= 0.6;
        if let Some(target) = current {
            let [x, y, z] = target.pos;
            if origin[1] < y || !powered && origin[1] < y + 5. {
                velocity[1] = velocity[1].max(0.);
                velocity[1] += 0.3 - velocity[1] * f64::from(0.6f32);
            }
            let (dx, dz) = (x - origin[0], z - origin[2]);
            let length = dx.hypot(dz);
            if length > 3. {
                velocity[0] += dx / length * 0.3 - velocity[0] * 0.6;
                velocity[2] += dz / length * 0.3 - velocity[2] * 0.6;
            }
        }
        if velocity[0].powi(2) + velocity[2].powi(2) > 0.05 {
            self.pose.rotation[0] = aim_degrees(velocity[2], velocity[0]) - 90.;
        }
        if self.no_ai || state.invulnerable > 0 {
            return shots;
        }
        let retaliate = (state.hurt != self.damage_sequence)
            .then_some(self.attacker)
            .flatten()
            .and_then(find);
        state.hurt = self.damage_sequence;
        let proposed = retaliate.or(current).or_else(|| {
            candidates
                .iter()
                .copied()
                .filter(|t| {
                    distance(t.pos, origin) <= range
                        && (t.pos[1] - origin[1]).abs() <= 8. + self.dimensions()[1]
                })
                .min_by(|a, b| distance(a.pos, origin).total_cmp(&distance(b.pos, origin)))
        });
        let old = (state.heads[0] != 0).then_some(state.heads[0]);
        let target = if proposed.map(|t| t.id) == old {
            proposed
        } else {
            let reason = if retaliate.is_some() {
                TargetReason::TargetAttackedEntity
            } else if proposed.is_none() {
                TargetReason::ForgotTarget
            } else {
                TargetReason::ClosestEntity
            };
            filter(self, old, proposed, reason).unwrap_or(current)
        };
        self.brain.prey = target.map(|t| t.id);
        state.heads[0] = self.brain.prey.unwrap_or_default();
        if let Some(t) = target {
            state.drift = None;
            let dx = t.pos[0] - origin[0];
            let dz = t.pos[2] - origin[2];
            self.brain.head_yaw = aim_degrees(dz, dx) - 90.;
            self.pose.rotation[1] = -aim_degrees(t.eye - eyes[1], dx.hypot(dz));
            state.main -= 1;
            if state.main == 0 && visible(t) {
                shots.push((self.skull(0, aim(t)), random.next_float() < 0.001));
            }
            if state.main <= 0 {
                state.main = 40;
            }
        } else {
            state.main = 0;
            if state.drift.is_none() && random.next_bounded(120) == 0 {
                let goal = std::array::from_fn(|i| {
                    origin[i] + (random.next_double() - 0.5) * if i == 1 { 14. } else { 20. }
                });
                if crate::targeting::clear_path(registry, eyes, goal, |[x, y, z]| block(x, y, z))
                    == Some(true)
                {
                    state.drift = Some(goal);
                }
            }
            if let Some(goal) = state.drift {
                let d = distance(origin, goal).sqrt();
                if d < 1. {
                    state.drift = None;
                } else {
                    for i in 0..3 {
                        self.pose.motion[i] += (goal[i] - origin[i]) / d * 0.08;
                    }
                }
            }
        }
        let mut nearby = None;
        for side in 0..2 {
            if self.ticks < state.update[side] {
                continue;
            }
            state.update[side] = self.ticks.wrapping_add(10 + random.next_bounded(10));
            if idle_fire {
                state.idle[side] = state.idle[side].saturating_add(1);
                if state.idle[side] > 16 {
                    let aim = std::array::from_fn(|i| {
                        origin[i] + (random.next_double() - 0.5) * if i == 1 { 10. } else { 20. }
                    });
                    shots.push((self.skull(side + 2, aim), true));
                    state.idle[side] = 0;
                }
            }
            let id = state.heads[side + 1];
            if id > 0 {
                if let Some(t) = find(id).filter(|t| distance(origin, t.pos) <= 900. && visible(*t))
                {
                    shots.push((self.skull(side + 2, aim(t)), false));
                    state.update[side] = self.ticks.wrapping_add(40 + random.next_bounded(20));
                    state.idle[side] = 0;
                } else {
                    state.heads[side + 1] = 0;
                }
            } else {
                let targets = nearby.get_or_insert_with(|| {
                    let body = self.body(origin);
                    candidates
                        .iter()
                        .copied()
                        .filter(|t| {
                            t.body.max[1] > body.min[1] - 8.
                                && t.body.min[1] < body.max[1] + 8.
                                && distance(t.pos, origin) <= 400.
                                && visible(*t)
                        })
                        .collect::<Vec<_>>()
                });
                if !targets.is_empty() {
                    let t = targets[random.next_bounded(targets.len() as i32) as usize];
                    // The outer None cancels the change and an inner None
                    // clears it. Only a surviving target may fill the head.
                    if let Some(Some(chosen)) =
                        filter(self, None, Some(t), TargetReason::ClosestEntity)
                    {
                        state.heads[side + 1] = chosen.id;
                    }
                }
            }
        }
        self.brain.random = random.state().seed;
        **self.wither.as_mut().unwrap() = state;
        shots
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn wither_shield_flight_and_skull_volley() -> std::io::Result<()> {
    use super::Kind;
    use crate::auxiliary::EntityPose;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut boss = Mob::new(1, Kind::Wither, EntityPose::default(), false)?;
    let cow = Mob::new(
        2,
        Kind::Cow,
        EntityPose {
            pos: [10., 1., 0.],
            ..Default::default()
        },
        false,
    )?;
    let target = Target {
        id: cow.id,
        pos: cow.pose.pos,
        eye: cow.eyes()[1],
        body: cow.body(cow.pose.pos),
        vulnerable: true,
        lures: 0,
        tempt_range: 0.,
    };
    let fire = |boss: &mut Mob| {
        boss.wither_goals(
            &registry,
            &|_, _, _| Some(0),
            &[target],
            &|_, _, target, _| Some(target),
            true,
        )
    };
    boss.wither.as_mut().unwrap().invulnerable = 10;
    assert!(!boss.wither_damage(&registry, "minecraft:mob_attack"));
    assert!(fire(&mut boss).is_empty());
    assert_eq!(boss.wither.as_ref().unwrap().data(), [0, 0, 0, 10]);
    boss.health = boss.max_health() / 2.;
    let state = boss.wither.as_mut().unwrap();
    state.invulnerable = 0;
    state.heads = [2, 2, 0];
    state.idle[1] = 16;
    assert!(!boss.wither_damage(&registry, "minecraft:arrow"));
    let shots = fire(&mut boss);
    assert_eq!(
        shots.iter().map(|(_, blue)| *blue).collect::<Vec<_>>(),
        [false, true]
    );
    assert!(boss.pose.motion[0] > 0. && boss.pose.motion[1] > 0.);
    assert!(boss.wither_damage(&registry, "minecraft:mob_attack"));
    Ok(())
}
