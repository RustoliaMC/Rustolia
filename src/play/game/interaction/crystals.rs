//! EndCrystalItem.useOn checks the clicked pedestal regardless of hit face.
use super::*;
use crate::registry::CollisionBox;

impl Player {
    pub(super) fn use_end_crystal(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        expected: &BlockState,
        hand: u32,
        face: usize,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(item) = self.inventory[index].as_ref() else {
            return Ok(false);
        };
        let [x, y, z] = pos.map(f64::from);
        let query = CollisionBox {
            min: [x, y + 1., z],
            max: [x + 1., y + 3., z + 1.],
        };
        if self.dead()
            || self.has_transient_items()
            || (session.world.copied() && !session.world.in_place_java())
            || item.count == 0
            || crate::menu::metadata(session.registry, item).is_err()
            || query.intersects_entity(&self.geometry().body(self.pose.pos))
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let original = item.clone();
        match session.world.place_end_crystal(
            &session.view,
            session.slot,
            pos,
            expected.clone(),
            hand,
            face,
        )? {
            None => {
                self.sync_contents(session)?;
                return Ok(false);
            }
            Some(false) => {
                self.force_held_slot(session, index)?;
                return Ok(false);
            }
            Some(true) => {}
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
        self.swing_interaction(session, hand == 1, true)?;
        if survival {
            self.send_slot(session.conn, session.registry, index)?;
        }
        Ok(true)
    }
}
