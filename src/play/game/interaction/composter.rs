use super::*;
use crate::hopper::compost;

impl Player {
    pub(super) fn use_composter(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let Some(level) = compost::level(state) else {
            return Ok(false);
        };
        let held = if hand == 0 { self.selected } else { 40 };
        let item = if level == 8 {
            // Ready compost is the main-hand useWithoutItem action.
            if hand != 0 {
                return Ok(false);
            }
            None
        } else {
            let Some(item) = self.inventory[held]
                .as_ref()
                .filter(|i| compost::chance(&i.id).is_some())
            else {
                return Ok(false);
            };
            if level == 7 {
                return Ok(true);
            }
            Some(item)
        };
        if self.dead()
            || self.has_transient_items()
            || self.menus.active.id() != 0
            || session.world.copied()
            || !session
                .world
                .use_composter(&session.view, session.slot, pos, level, item)?
        {
            self.force_held_slot(session, held)?;
            return Ok(false);
        }
        let consume = item.is_some() && self.abilities.mode != GameMode::Creative;
        if let Some(item) = item {
            self.stats.increment(session, statistics::USED, &item.id, 1);
        }
        if consume {
            let stack = self.inventory[held].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[held] = None;
            }
            session.publish(self);
        }
        session.flush()?;
        if consume {
            self.send_slot(session.conn, session.registry, held)?;
        }
        Ok(true)
    }
}
