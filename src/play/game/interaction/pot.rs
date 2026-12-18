use super::*;

impl Player {
    pub(super) fn use_pot(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let held = if hand == 0 { self.selected } else { 40 };
        if self.dead()
            || self.has_transient_items()
            || self.menus.active.id() != 0
            || (session.world.copied() && !session.world.in_place_java())
        {
            self.force_held_slot(session, held)?;
            return Ok(true);
        }
        let item = self.inventory[held].clone();
        let Some(inserted) = session.world.use_pot(
            &session.view,
            session.slot,
            pos,
            state,
            item.clone(),
            hand == 0,
        )?
        else {
            self.force_held_slot(session, held)?;
            return Ok(true);
        };
        if !inserted && hand != 0 {
            return Ok(false);
        }
        let consume = inserted && self.abilities.mode != GameMode::Creative;
        if consume {
            let stack = self.inventory[held].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[held] = None;
            }
            session.publish(self);
        }
        if let Some(item) = item.filter(|_| inserted) {
            self.stats.increment(session, statistics::USED, &item.id, 1);
        }
        session.flush()?;
        if consume {
            self.sync_inventory_hand(session, held, false)?;
        }
        self.swing_interaction(session, hand == 1, false)?;
        Ok(true)
    }
}
