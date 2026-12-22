use super::{Chunks, Kind, Mob, Simulation, ground};
use crate::drops::GroundItem;
use crate::loot::LiveReward;
use crate::random::RandomSource;
use std::io;

impl Simulation {
    /// Chicken.aiStep runs after movement. Publish the egg with the owner's
    /// new chicken timer so a checkpoint cannot contain just one change.
    pub(super) fn lay_egg(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        ground: &ground::Ground,
    ) -> io::Result<Vec<GroundItem>> {
        if mob.kind != Kind::Chicken || mob.health <= 0. || mob.baby() || mob.chicken_jockey {
            return Ok(Vec::new());
        }
        mob.egg_time = mob.egg_time.wrapping_sub(1);
        if mob.egg_time > 0 {
            return Ok(Vec::new());
        }

        // gameplay/chicken_lay is independent of the mob_drops death rule.
        let stacks = self.reward(
            chunks,
            "minecraft:gameplay/chicken_lay",
            LiveReward::Gift(mob),
        )?;
        let has_eggs = !stacks.is_empty();
        let drops = ground.prepare(chunks, ground::Source::Mob(mob.pose.pos), stacks)?;
        // Sound pitch consumes two draws before the next laying interval.
        if has_eggs {
            self.voice(mob, "egg");
        }
        let mut random = mob.brain.rng();
        mob.egg_time = random.next_bounded(6000) + 6000;
        mob.brain.random = random.state().seed;
        Ok(drops)
    }
}
