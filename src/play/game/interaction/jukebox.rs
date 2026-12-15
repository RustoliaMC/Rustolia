use super::*;

impl Player {
    pub(super) fn use_jukebox(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        let record = if state.property("has_record").is_some_and(|v| *v == "true") {
            // Ejection is the default block action, tried only in the main hand.
            if hand != 0 {
                return Ok(false);
            }
            None
        } else {
            let Some(stack) = self.inventory[index].as_ref() else {
                return Ok(false);
            };
            if session.registry.jukebox_song(&stack.id).is_none()
                || crate::menu::metadata(session.registry, stack).is_err()
            {
                return Ok(false);
            }
            Some(stack)
        };
        if self.dead()
            || session.world.copied()
            || self.has_transient_items()
            || !session
                .world
                .change_jukebox(&session.view, pos, session.slot, record)?
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let consume = record.is_some() && self.abilities.mode != GameMode::Creative;
        if record.is_some() {
            self.stats.custom(session, "minecraft:play_record", 1);
        }
        if consume {
            self.inventory[index] = None;
            session.publish(self);
        }
        session.flush()?;
        if consume {
            self.send_slot(session.conn, session.registry, index)?;
        }
        Ok(true)
    }
}
