use super::*;

impl Player {
    pub(super) fn use_wooden_shelf(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        face: usize,
        hit: [f64; 3],
    ) -> io::Result<bool> {
        let facing = state.property("facing").map(|d| d.to_string_lossy());
        let Some(index) =
            crate::chunk::Shelf::hit_slot(facing.as_deref().unwrap_or("north"), face, hit)
        else {
            return Ok(false);
        };
        let selected = self.selected;
        if self.dead()
            || (session.world.copied() && !session.world.in_place_java())
            || self.has_transient_items()
            || self.menus.active.id() != 0
        {
            self.force_held_slot(session, selected)?;
            return Ok(true);
        }
        let hotbar = std::array::from_fn(|i| self.inventory[i].clone());
        let Some((next, swapped)) = session.world.swap_wooden_shelf(
            &session.view,
            session.slot,
            pos,
            state,
            (index % 3, selected),
            hotbar,
        )?
        else {
            self.force_held_slot(session, selected)?;
            return Ok(true);
        };
        if !swapped {
            // Empty unpowered shelves pass through. An empty chain
            // consumes the interaction without requesting a swing.
            return Ok(state.property("powered").is_some_and(|s| *s == "true"));
        }
        let mut changed = [false; 9];
        for (i, stack) in next.into_iter().enumerate() {
            changed[i] = self.inventory[i] != stack;
            self.inventory[i] = stack;
        }
        session.publish(self);
        session.flush()?;
        for (i, changed) in changed.into_iter().enumerate() {
            if changed {
                self.sync_inventory_hand(session, i, self.blocking_sword() == Some(i))?;
            }
        }
        self.swing_interaction(session, false, false)?;
        Ok(true)
    }
}
