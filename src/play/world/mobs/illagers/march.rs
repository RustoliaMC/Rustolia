//! Goals shared by members of an active local raid. A combat target and a
//! running spell take precedence over an approach or a search for homes.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

fn center(p: [i32; 3]) -> Point {
    p.map(|v| f64::from(v) + 0.5)
}

impl Goals<'_> {
    pub(super) fn raid_step(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        village: &village::Village,
        fighting: bool,
    ) -> Option<Steering> {
        let Some((center_pos, lost)) = self.sim.raid_destination(mob.brain.raid?) else {
            mob.brain.march = None;
            return None;
        };
        let mut goal = mob.brain.march.take().unwrap_or_default();
        goal.celebrating = false;
        goal.pace = 0.;
        if fighting
            || mob.brain.casting.ticks > 0
            || mob.brain.cart.is_some()
            || mob.brain.mob_mount.is_some()
        {
            goal.objective = None;
            goal.home = None;
            goal.retry = 0;
            mob.brain.march = Some(goal);
            return None;
        }
        if let Some(p) = mob.pillager.as_deref_mut() {
            p.cooldown = p.cooldown.saturating_sub(1);
            p.see_time = 0;
            p.charging = 0;
            p.redirect = 0;
            p.pace = 0.;
        }
        if mob.kind == Kind::Evoker {
            for cooldown in &mut mob.brain.casting.cooldown {
                *cooldown = (*cooldown - 1).max(0);
            }
            mob.brain.casting.spell = 0;
            mob.brain.casting.sheep = None;
        }
        mob.brain.pursuing = false;
        let mut random = mob.brain.rng();
        if lost {
            goal.celebrating = true;
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.march = Some(goal);
            // RaiderCelebration uses adjustedTickDelay on selector ticks.
            if select(mob) {
                if random.next_bounded(50) == 0 {
                    mob.brain.random = random.state().seed;
                    self.sim.voice(mob, "celebrate");
                    random = mob.brain.rng();
                }
                let jump = random.next_bounded(25) == 0;
                mob.brain.random = random.state().seed;
                return Some(([0.; 2], jump, None));
            }
            return Some(IDLE);
        }
        if let Some(home) = goal.home {
            let d = distance(mob.pose.pos, center(home));
            if d < (mob.dimensions()[0] + 1.).powi(2) {
                if d < 1. {
                    if goal.visited.len() == 2 {
                        goal.visited.remove(0);
                    }
                    goal.visited.push(home);
                }
                goal.objective = None;
                goal.home = None;
                mob.brain.path.clear();
                goal.retry = 0;
            }
        }
        goal.retry = goal.retry.saturating_sub(1);
        if (goal.objective.is_none() || mob.brain.path.is_empty()) && goal.retry == 0 {
            let at = mob.pose.pos.map(|n| n.floor() as i32);
            let (inside, home) = village.raid_search(chunks, at, &goal.visited, &mut random);
            goal.approaching = !inside;
            goal.objective = if inside {
                if let Some(prev) = goal.home
                    && goal.objective == Some(prev)
                {
                    mob.raid_waypoint(
                        &self.sim.registry,
                        self.block,
                        prev,
                        (16., 7, PI / 10.),
                        &mut random,
                    )
                    .or_else(|| {
                        mob.raid_waypoint(
                            &self.sim.registry,
                            self.block,
                            prev,
                            (8., 7, FRAC_PI_2),
                            &mut random,
                        )
                    })
                } else {
                    goal.home = home;
                    home
                }
            } else {
                goal.home = None;
                mob.raid_waypoint(
                    &self.sim.registry,
                    self.block,
                    center_pos,
                    (15., 4, FRAC_PI_2),
                    &mut random,
                )
            };
            goal.retry = if goal.approaching && goal.objective.is_none() {
                2
            } else {
                10
            };
        }
        mob.brain.random = random.state().seed;
        let Some(objective) = goal.objective else {
            let moving = goal.approaching || goal.home.is_some();
            mob.brain.march = Some(goal);
            return moving.then_some(IDLE);
        };
        goal.pace = if goal.home.is_some() {
            f64::from(1.05f32)
        } else {
            1.
        };
        mob.brain.no_action_time = 0;
        mob.brain.march = Some(goal);
        let next = center(objective);
        Some(mob.steer(&self.sim.registry, self.block, &[], Some((next, next))))
    }
}
