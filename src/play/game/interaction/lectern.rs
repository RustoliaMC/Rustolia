//! LecternBlock.useItemOn tries the selected hand first. A filled stand
//! always opens for the main hand without consuming the second book.
use super::*;

impl Player {
    pub(super) fn use_lectern(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        if state.property("has_book").is_some_and(|v| *v == "true") {
            return if hand == 0 {
                self.open_lectern(session, pos)
            } else {
                Ok(false)
            };
        }
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(stack) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        if !matches!(
            stack.id.as_str(),
            "minecraft:writable_book" | "minecraft:written_book"
        ) {
            return Ok(false);
        }
        // Do not leave an extra copy in the menu if an interaction arrives
        // while the cursor or workbench still owns a transient stack.
        let mut book = stack.clone();
        book.count = 1;
        if !self.abilities.mode.may_build()
            || (session.world.copied() && !session.world.in_place_java())
            || self.has_transient_items()
            || crate::menu::metadata(session.registry, stack).is_err()
            || !session
                .world
                .insert_lectern_book(&session.view, pos, session.slot, &book)?
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        // Commit the debit before letting a network error end the session.
        let consume = self.abilities.mode != GameMode::Creative;
        if consume {
            let stack = self.inventory[index].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[index] = None;
            }
            session.publish(self);
        }
        session.flush()?;
        if consume {
            self.send_slot(session.conn, session.registry, index)?;
        }
        Ok(true)
    }
}
