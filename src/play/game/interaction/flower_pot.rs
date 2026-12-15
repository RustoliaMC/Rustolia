//! ServerPlayerGameMode only falls back to FlowerPotBlock.useWithoutItem
//! on the main hand. Trying another plant in a full pot consumes the click.
use super::*;
use crate::play::world::flower_pot::{self, EMPTY};
impl Player {
    pub(super) fn use_flower_pot(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let held = if hand == 0 { self.selected } else { 40 };
        let insert = self.inventory[held]
            .as_ref()
            .filter(|item| flower_pot::potted(session.registry, item).is_some());
        if insert.is_none() && hand != 0 {
            return Ok(false);
        }
        if insert.is_some() != (*state.name() == EMPTY) {
            return Ok(true);
        }
        if self.dead()
            || self.has_transient_items()
            || self.menus.active.id() != 0
            || session.world.copied()
        {
            self.force_held_slot(session, held)?;
            return Ok(true);
        }
        let placing = insert.is_some();
        let creative = self.abilities.mode == GameMode::Creative;
        let mut next = self.inventory.clone();
        let (plant, overflow) = if let Some(stack) = insert {
            if !creative {
                let remaining = next[held].as_mut().unwrap();
                remaining.count -= 1;
                if remaining.count == 0 {
                    next[held] = None;
                }
            }
            // Paper exposes the original stack including its count to the listener.
            (stack.clone(), None)
        } else {
            let Some(plant) = flower_pot::plant(session.registry, state) else {
                return Ok(true);
            };
            let left = crate::drops::give(&plant, &mut next, self.selected, session.registry)?;
            let overflow = (left != 0 && !creative)
                .then(|| (self.thrower(session), session.controls.cloned()));
            (plant, overflow)
        };
        match session.world.change_flower_pot(
            &session.view,
            session.slot,
            pos,
            state,
            plant,
            overflow,
        )? {
            flower_pot::Result::Cancelled if !placing => {
                self.sync_contents(session)?;
                return Ok(false);
            }
            flower_pot::Result::Cancelled | flower_pot::Result::Stale => {
                self.force_held_slot(session, held)?;
                return Ok(true);
            }
            flower_pot::Result::Changed => {}
        }
        self.menus.queue_equipment(&self.inventory, &next);
        let old = std::mem::replace(&mut self.inventory, next);
        session.publish(self);
        if placing {
            self.stats.custom(session, "minecraft:pot_flower", 1);
        }
        session.flush()?;
        for (slot, item) in old.iter().enumerate() {
            if item != &self.inventory[slot] {
                let raw = match slot {
                    0..=8 => 36 + slot,
                    40 => 45,
                    _ => slot,
                };
                self.sync_inventory_slot(session, raw, None)?;
            }
        }
        self.swing_interaction(session, hand == 1, false)?;
        Ok(true)
    }
}
