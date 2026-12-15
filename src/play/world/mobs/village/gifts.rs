//! The nearest visible player, including a non-hero, determines whether
//! the active GiveGiftToHero behavior can tick its own cooldown.
use super::*;
use crate::play::roster::VillagePlayer;

const INITIAL_DELAY: u16 = 600;
type Goal = Option<(Point, Point)>;

impl Village {
    fn visible_hero(
        &self,
        sim: &Simulation,
        block: &Read<'_>,
        mob: &mut Mob,
    ) -> Option<&VillagePlayer> {
        let plan = mob.villager.ai.plan();
        if self.players.is_empty() {
            plan.nearest_player = None;
            plan.player_scan = self.now;
            return None;
        }
        if self.now >= plan.player_scan {
            let eyes = mob.eyes();
            let nearest = self
                .players
                .iter()
                .filter_map(|p| {
                    let d = (0..3)
                        .map(|i| (p.pos[i] - mob.pose.pos[i]).powi(2))
                        .sum::<f64>();
                    (d <= p.range * p.range
                        && crate::targeting::clear_path(
                            &sim.registry,
                            eyes,
                            p.eyes,
                            |[x, y, z]| block(x, y, z),
                        ) == Some(true))
                    .then_some((d, p.id))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let plan = mob.villager.ai.plan();
            plan.nearest_player = nearest.map(|(_, id)| id);
            plan.player_scan = self.now + 20;
        }
        let id = mob.villager.ai.plan().nearest_player?;
        self.players.iter().find(|p| p.id == id && p.hero)
    }

    pub(super) fn stop_giving(&self, mob: &mut Mob) -> io::Result<()> {
        let plan = mob.villager.ai.plan();
        if let Some((activity, _)) = plan.giving.take() {
            let delay =
                farming::precipitation::with_level_random(|rng| Ok(rng.next_bounded(6001)))?;
            plan.gift_delays.get_or_insert([INITIAL_DELAY; 3])[activity] =
                INITIAL_DELAY + delay as u16;
            mob.brain.target = None;
            mob.brain.path.clear();
            mob.brain.look_target = None;
        }
        Ok(())
    }

    pub(super) fn hero_goal(
        &self,
        sim: &Simulation,
        block: &Read<'_>,
        mob: &mut Mob,
        activity: u8,
    ) -> io::Result<Option<Goal>> {
        if !matches!(activity, activity::IDLE | activity::WORK | activity::MEET) {
            self.stop_giving(mob)?;
            return Ok(None);
        }
        let Some(player) = self.visible_hero(sim, block, mob) else {
            self.stop_giving(mob)?;
            return Ok(None);
        };
        let plan = mob.villager.ai.plan();
        let since = if let Some((_, start)) = plan.giving {
            if self.now - start > 100 {
                self.stop_giving(mob)?;
                return Ok(None);
            }
            start
        } else {
            let index = usize::from(activity);
            let delay = &mut plan.gift_delays.get_or_insert([INITIAL_DELAY; 3])[index];
            if *delay > 0 {
                *delay -= 1;
                return Ok(None);
            }
            plan.giving = Some((index, self.now));
            self.now
        };
        mob.brain.look_target = Some(player.eyes);
        mob.brain.look_ticks = 2;
        mob.brain.looking_around = false;
        let from = mob.pose.pos.map(|p| p.floor() as i32);
        let to = player.pos.map(|p| p.floor() as i32);
        if distance(center(from), to) >= 25. {
            return Ok(Some(Some((player.pos, player.eyes))));
        }
        mob.brain.target = None;
        mob.brain.path.clear();
        mob.brain.cooldown = 20;
        if self.now - since > 20 {
            mob.villager.ai.plan().gift = Some((player.id, player.pos));
            self.stop_giving(mob)?;
        }
        Ok(Some(None))
    }
}
