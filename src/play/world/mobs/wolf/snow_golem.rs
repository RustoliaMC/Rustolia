//! Snow golem target selection and shared RangedAttackGoal for golems and llamas.
//! Use the owner's snapshot for selection. Shots are ordinary projectiles
//! after release and may intersect a different entity on the way.
use super::*;
use crate::play::operators::format_uuid;
use crate::thrown::Thrown;

impl Pack<'_> {
    pub(in crate::play::world::mobs) fn snow_target(&self, mob: &mut Mob) -> Option<Target> {
        let previous = mob.brain.prey;
        if previous.is_none() {
            if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
                return None;
            }
            let mut rng = mob.brain.rng();
            let search = rng.next_bounded(5) == 0;
            mob.brain.random = rng.state().seed;
            if !search {
                return None;
            }
        }
        let teams = self.sim.clock.teams();
        let own = teams.by_member(&format_uuid(mob.uuid));
        let mut limit = mob.follow_range().powi(2);
        let mut best = None;
        for (key, group) in self.groups {
            if !self.live.owns(*key)
                || !self
                    .live
                    .chunk_state(*key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for other in group.iter() {
                if previous.is_some_and(|id| id != other.id)
                    || other.health <= 0.
                    || other.invulnerable
                    || !(other.kind.hostile() || other.kind == Kind::Shulker)
                    || (other.pose.pos[1] - mob.pose.pos[1]).abs() > 4. + mob.dimensions()[1]
                {
                    continue;
                }
                let d = distance(mob.pose.pos, other.pose.pos);
                if d > limit
                    || own.is_some_and(|team| {
                        teams
                            .by_member(&format_uuid(other.uuid))
                            .is_some_and(|other| std::ptr::eq(team, other))
                    })
                {
                    continue;
                }
                let target = super::combat::candidate(other);
                let visible = self.observed(mob, target);
                if !visible && (previous.is_none() || mob.brain.unseen_ticks >= 60) {
                    continue;
                }
                best = Some((target, visible));
                limit = d;
            }
        }
        mob.brain.prey = best.map(|(target, _)| target.id);
        mob.brain.unseen_ticks = if best.is_some_and(|(_, visible)| !visible) {
            mob.brain.unseen_ticks + 1
        } else {
            0
        };
        if previous != mob.brain.prey {
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.ranged_visible = 0;
            mob.brain.ranged_wait = 0;
        }
        best.map(|(target, _)| target)
    }

    pub(in crate::play::world::mobs) fn ranged_attack(
        &self,
        mob: &mut Mob,
        target: Option<Target>,
    ) -> io::Result<([f32; 2], bool, Option<crate::mobs::Strike>)> {
        let Some(p) = target else {
            mob.brain.ranged_wait = 0;
            mob.brain.ranged_visible = 0;
            return Ok(mob.steer(&self.sim.registry, self.block, self.players, None));
        };
        let visible = self.observed(mob, p);
        mob.brain.ranged_visible = if visible {
            mob.brain.ranged_visible.saturating_add(1)
        } else {
            0
        };
        let eyes = [p.pos[0], p.eye, p.pos[2]];
        let llama = mob.kind.llama();
        let interval = if llama { 40 } else { 20 };
        let range_sq = if llama { 400. } else { 100. };
        let movement = if distance(mob.pose.pos, p.pos) <= range_sq && mob.brain.ranged_visible >= 5
        {
            mob.brain.path.clear();
            mob.brain.target = None;
            ([0.; 2], false, None)
        } else {
            mob.steer(
                &self.sim.registry,
                self.block,
                self.players,
                Some((p.pos, eyes)),
            )
        };
        let [x, y, z] = mob.eyes();
        let dx = eyes[0] - x;
        let dz = eyes[2] - z;
        mob.brain.head_yaw = crate::mobs::aim_degrees(dz, dx) - 90.;
        mob.pose.rotation[1] = -crate::mobs::aim_degrees(eyes[1] - y, dx.hypot(dz));
        if llama && movement.0 == [0.; 2] {
            let turn = (mob.brain.head_yaw - mob.brain.body_yaw + 180.).rem_euclid(360.) - 180.;
            mob.brain.body_yaw += turn.clamp(-30., 30.);
        }
        if mob.brain.ranged_wait == 0 {
            mob.brain.ranged_wait = interval;
        } else {
            mob.brain.ranged_wait -= 1;
            if mob.brain.ranged_wait == 0 && visible {
                mob.brain.ranged_wait = interval;
                let mut random = crate::random::LegacyRandomSource::new(
                    getrandom::u64().map_err(io::Error::other)? as i64,
                );
                let id = self.sim.allocate()?;
                let mut shot = if llama {
                    Thrown::llama_spit(id, mob, p, &mut random)?
                } else {
                    Thrown::golem_ball(id, mob, p, &mut random)?
                };
                let key = shot.pose.chunk();
                if self.live.owns(key)
                    && self
                        .chunks
                        .get(&key)
                        .is_some_and(|c| c.editable && !c.copied)
                    && self.sim.wind_launch(self.chunks, &mut shot, Some(mob))
                {
                    let mut flight = thrown::Flight::new(shot, mob.uuid);
                    flight.pending_launch = true;
                    let mut shots = self.sim.shots.lock().unwrap();
                    Arc::make_mut(shots.entry(key).or_default()).push(flight);
                }
                if llama && mob.brain.retaliating {
                    mob.brain.prey = None;
                    mob.brain.retaliating = false;
                }
                if !mob.silent {
                    let mut rng = mob.brain.rng();
                    let pitch = if llama {
                        1. + (rng.next_float() - rng.next_float()) * 0.2
                    } else {
                        0.4 / (rng.next_float() * 0.4 + 0.8)
                    };
                    mob.brain.random = rng.state().seed;
                    self.sim.play_sound(
                        if llama {
                            "minecraft:entity.llama.spit"
                        } else {
                            "minecraft:entity.snow_golem.shoot"
                        },
                        6,
                        mob.pose.pos,
                        1.,
                        pitch,
                    );
                }
            }
        }
        Ok(movement)
    }
}
