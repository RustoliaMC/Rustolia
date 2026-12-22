//! VaultBlock.useItemOn consumes the interaction for any nonempty hand
//! against an active vault, including an incorrect or already-used key.
use super::*;

impl Player {
    pub(super) fn try_vault_key(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(item) = self.inventory[index].clone() else {
            return Ok(false);
        };
        if self.dead() || self.has_transient_items() || self.life.active.is_some() {
            self.force_held_slot(session, index)?;
            return Ok(true);
        }
        let Some(cost) = session
            .world
            .vault_key(&session.view, session.slot, pos, state, &item)?
        else {
            session.correct(pos)?;
            self.force_held_slot(session, index)?;
            return Ok(true);
        };
        let consume = cost != 0 && self.abilities.mode != GameMode::Creative;
        if consume {
            let stack = self.inventory[index].as_mut().unwrap();
            stack.count -= cost;
            if stack.count == 0 {
                self.inventory[index] = None;
            }
            session.publish(self);
        }
        if cost != 0 {
            self.stats.increment(session, statistics::USED, &item.id, 1);
        }
        // ServerPlayerGameMode tests the original item when the block
        // consumed the interaction. The criterion does not test the debit.
        let ominous = state.property("ominous").is_some_and(|s| *s == "true");
        if matches!(
            (ominous, item.id.as_str()),
            (false, "minecraft:trial_key") | (true, "minecraft:ominous_trial_key")
        ) {
            self.advance_event(session, crate::advancements::Event::Vault, &item.id)?;
        }
        session.flush()?;
        if consume {
            self.sync_inventory_hand(session, index, false)?;
        }
        self.swing_interaction(session, hand == 1, false)?;
        Ok(true)
    }
}
