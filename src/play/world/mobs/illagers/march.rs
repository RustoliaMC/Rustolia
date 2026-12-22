//! Goals shared by members of an active local raid. A combat target and a
//! running spell take precedence over an approach or a search for homes.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI};

fn center(p: [i32; 3]) -> Point {
    p.map(|v| f64::from(v) + 0.5)
}

impl Goals<'_> {
    pub(in crate::play::world::mobs) fn banner_step(
        &self,
        mob: &mut Mob,
        items: &HashMap<ChunkPos, Arc<Vec<crate::drops::GroundItem>>>,
        takes: &mut Vec<(i32, [u8; 16], crate::drops::GroundItem)>,
    ) -> Option<Steering> {
        let member = mob.brain.raid?;
        if items.is_empty()
            || !self.sim.banner_candidate(mob)
            || self
                .groups
                .iter()
                .any(|(_, group)| group.iter().any(|other| other.leads_wave(member)))
        {
            return None;
        }
        let mut area = mob.body(mob.pose.pos);
        let range = mob.follow_range();
        for (axis, extend) in [range, 8., range].into_iter().enumerate() {
            area.min[axis] -= extend;
            area.max[axis] += extend;
        }
        let banner = crate::player_data::Item::ominous_banner();
        let mut candidates: Vec<_> = items
            .values()
            .flat_map(|items| items.iter())
            .filter(|drop| {
                drop.pickup_delay() == 0
                    && drop.item() == Some(&banner)
                    && area.intersects_entity(&drop.bounds())
            })
            .collect();
        candidates.sort_unstable_by_key(|drop| ground::pickup::order(drop));
        for drop in candidates {
            let point = drop.pos();
            if distance(mob.pose.pos, point) < 1.414_f64.powi(2) {
                takes.push((mob.id, mob.uuid, drop.clone()));
                return Some(IDLE);
            }
            if !mob.reaches_poi(
                &self.sim.registry,
                self.block,
                point.map(|v| v.floor() as i32),
                1,
            ) {
                continue;
            }
            let march = mob.brain.march.get_or_insert_with(Default::default);
            march.pace = f64::from(1.15f32);
            march.home = None;
            march.objective = None;
            march.retry = 0;
            mob.brain.pursuing = false;
            return Some(mob.steer(&self.sim.registry, self.block, &[], Some((point, point))));
        }
        None
    }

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
