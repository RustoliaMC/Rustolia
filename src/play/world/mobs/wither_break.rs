//! WitherBoss.customServerAiStep and LivingEntity.createWitherRose.
//! Run after publishing damage. Listeners can inspect the owner without
//! holding the simulation's group or loot checkpoint lock.
use super::*;

impl Simulation {
    pub(super) fn wither_break(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        mob: &Mob,
    ) -> io::Result<()> {
        if self.clock.rules().mob_griefing && live.owns(mob.pose.chunk()) {
            farming::wither::destroy(self, chunks, ground, flow, mob)?;
        }
        Ok(())
    }

    pub(super) fn wither_rose(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        victim: &Mob,
    ) -> io::Result<()> {
        // getKillCredit gives precedence to the recent player attacker.
        if victim.health > 0.
            || victim.kill_credit.is_some_and(|(uuid, ticks)| {
                ticks > 0
                    && self
                        .players
                        .current_id(uuid)
                        .is_some_and(|id| self.players.shot_player(id, live) == Some(uuid))
            })
            || !live.owns(victim.pose.chunk())
            || !chunks
                .get(&victim.pose.chunk())
                .is_some_and(|c| c.editable && !c.copied)
        {
            return Ok(());
        }
        if self.clock.rules().mob_griefing
            && farming::wither::rose(
                self,
                chunks,
                ground,
                flow,
                farming::wither::Victim::Mob(victim),
            )?
        {
            return Ok(());
        }
        // Not a normal mob loot roll. A veto, lack of support, or
        // mobGriefing=false creates an ItemEntity at the victim's position.
        let mut drops = ground.prepare(
            chunks,
            ground::Source::Mob(victim.pose.pos),
            vec![crate::player_data::Item::new("minecraft:wither_rose", 1)?],
        )?;
        for item in &mut drops {
            item.set_pickup_delay(0);
        }
        drops.retain(|item| self.carrier_event(chunks, victim, item, true, 0));
        ground.publish(drops);
        Ok(())
    }
}
