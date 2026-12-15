//! CatTemptGoal runs before AvoidEntityGoal. Nearby sudden movement
//! or looking around too quickly interrupts a wild cat's approach.
use super::*;

pub(super) fn clear_wild(mob: &mut Mob) {
    if mob.brain.tempted.take().is_some() || mob.cat.fleeing {
        mob.brain.path.clear();
        mob.brain.target = None;
    }
    mob.cat.observed = None;
    mob.cat.running = false;
    mob.cat.fleeing = false;
    mob.cat.threat = None;
}

impl Pack<'_> {
    pub(in crate::play::world::mobs) fn stray(
        &self,
        mob: &mut Mob,
        free: bool,
    ) -> Option<(Point, Point)> {
        if !free || mob.hurt_ticks == 9 || mob.brain.panic > 0 {
            clear_wild(mob);
            return None;
        }
        if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
            return None;
        }
        let mut fish = None;
        let mut danger = None;
        let mut nearest = f64::INFINITY;
        let mut fear = f64::INFINITY;
        let range = mob.tempt_range();
        for &p in self.players {
            let d = distance(mob.pose.pos, p.pos);
            if d > range.max(16.).powi(2) || !self.local(p) {
                continue;
            }
            let lure = (p.tempt_range * (range / 10.)).max(2.);
            if d < nearest && d <= lure * lure && p.lures & tempt::CAT_FOOD != 0 {
                nearest = d;
                fish = Some(p);
            }
            if !mob.cat.trusting
                && p.vulnerable
                && d < fear
                && d <= (p.tempt_range * 1.6).powi(2)
                && crate::targeting::clear_path(
                    &self.sim.registry,
                    mob.eyes(),
                    [p.pos[0], p.eye, p.pos[2]],
                    |[x, y, z]| (self.block)(x, y, z),
                ) == Some(true)
            {
                fear = d;
                danger = Some(p.pos);
            }
        }
        if mob.brain.tempt_delay[0] > 0 {
            mob.brain.tempt_delay[0] -= 1;
        } else if let Some(p) = fish
            && let Some((rotation, _)) = self.sim.players.mob_view(p.id)
        {
            let changed = mob.brain.tempted != Some(p.id);
            let (base, angles) = mob.cat.observed.unwrap_or((p.pos, [0.; 2]));
            let confident = mob.cat.trusting || mob.cat.trusted == Some(p.id);
            if changed
                || confident
                || nearest >= 36.
                || (distance(base, p.pos) <= 0.010000000000000002
                    && (angles[0] - rotation[0]).abs() <= 5.
                    && (angles[1] - rotation[1]).abs() <= 5.)
            {
                if changed {
                    clear_wild(mob);
                }
                mob.brain.tempted = Some(p.id);
                if changed || !confident {
                    mob.cat.observed = Some((
                        if changed || nearest >= 36. {
                            p.pos
                        } else {
                            base
                        },
                        if changed { [0.; 2] } else { rotation },
                    ));
                }
                if mob.kind == Kind::Ocelot {
                    return Some((p.pos, [p.pos[0], p.eye, p.pos[2]]));
                }
                let mut rng = mob.brain.rng();
                if mob.cat.trusted.is_none() && rng.next_bounded(300) == 0 {
                    mob.cat.trusted = Some(p.id);
                } else if rng.next_bounded(250) == 0 {
                    mob.cat.trusted = None;
                }
                mob.brain.random = rng.state().seed;
                if mob.ticks % 100 == 0 {
                    let sound = if mob.baby() {
                        "baby_cat"
                    } else if mob.cat.sound == "minecraft:royal" {
                        "cat_royal"
                    } else {
                        "cat"
                    };
                    self.sim.play_sound(
                        &format!("minecraft:entity.{sound}.beg_for_food"),
                        6,
                        mob.pose.pos,
                        1.,
                        1.,
                    );
                }
                return Some((p.pos, [p.pos[0], p.eye, p.pos[2]]));
            }
        }
        if mob.brain.tempted.is_some() {
            clear_wild(mob);
            mob.brain.tempt_delay[0] = 50;
        }
        mob.cat.threat = danger;
        mob.cat.running = fear < 49.;
        None
    }
}
