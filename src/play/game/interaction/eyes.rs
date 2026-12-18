//! EnderEyeItem.useOn. A frame interaction never launches a locator eye.
use super::*;

impl Player {
    pub(super) fn use_eye(
        &mut self,
        session: &mut Session<'_>,
        against: [i32; 3],
        frame: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        if frame.property("eye").is_some_and(|eye| *eye == "true") {
            return Ok(false);
        }
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(item) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        if self.dead()
            || self.has_transient_items()
            || (session.world.copied() && !session.world.in_place_java())
            || item.count == 0
            || crate::menu::metadata(session.registry, item).is_err()
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let original = item.clone();
        let placement = BlockPlacement {
            door: None,
            against,
            hand,
            item: item.clone(),
        };
        if !session
            .world
            .fill_end_frame(&session.view, session.slot, frame.clone(), placement)?
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let survival = self.abilities.mode == GameMode::Survival;
        if survival {
            let stack = self.inventory[index].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[index] = None;
            }
        }
        self.complete_block_action(session, index, &original)?;
        session.flush()?;
        self.swing_interaction(session, hand == 1, true)?;
        if survival {
            self.send_slot(session.conn, session.registry, index)?;
        }
        Ok(true)
    }
}
