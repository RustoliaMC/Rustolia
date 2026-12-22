use super::*;
use crate::play::world::CampfireUse;

impl Player {
    pub(super) fn interact_campfire(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(stack) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        let Some(meta) = stack.metadata(session.registry) else {
            return Ok(false);
        };
        if self.dead() || self.has_transient_items() {
            return Ok(false);
        }
        let cooking = match session.world.use_campfire(
            &session.view,
            pos,
            session.slot,
            state.clone(),
            stack.clone(),
        )? {
            CampfireUse::Pass => return Ok(false),
            CampfireUse::Consumed => {
                self.force_held_slot(session, index)?;
                return Ok(true);
            }
            CampfireUse::Cooked => true,
            CampfireUse::Doused => false,
        };
        let changed = if cooking {
            self.stats
                .custom(session, "minecraft:interact_with_campfire", 1);
            if self.abilities.mode == GameMode::Creative {
                false
            } else {
                let stack = self.inventory[index].as_mut().unwrap();
                stack.count -= 1;
                if stack.count == 0 {
                    self.inventory[index] = None;
                }
                true
            }
        } else {
            self.wear_and_break(session, index, 1, meta.max_damage)?
        };
        if changed {
            session.publish(self);
        }
        session.flush()?;
        self.swing_interaction(session, hand == 1, !cooking)?;
        if changed {
            self.send_slot(session.conn, session.registry, index)?;
        }
        Ok(true)
    }
}
