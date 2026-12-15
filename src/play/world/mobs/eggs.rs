use super::{Chunks, Kind, Mob, Simulation, ground};
use crate::drops::GroundItem;
use crate::player_data::Item;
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
        let drops = ground.prepare(
            chunks,
            ground::Source::Mob(mob.pose.pos),
            vec![Item::new(mob.chicken_variant.egg(), 1)?],
        )?;
        // Sound pitch consumes two draws before the next laying interval.
        self.voice(mob, "egg");
        let mut random = mob.brain.rng();
        mob.egg_time = random.next_bounded(6000) + 6000;
        mob.brain.random = random.state().seed;
        Ok(drops)
    }
}
