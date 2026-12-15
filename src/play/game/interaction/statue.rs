use super::*;

impl Player {
    pub(super) fn use_statue(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
        deny_item: bool,
    ) -> io::Result<bool> {
        let slot = if hand == 0 { self.selected } else { 40 };
        let item = self.inventory[slot].as_ref();
        // Leave honeycomb, scraping and wax removal to the ordinary item
        // interaction. An axe can revive only a fully cleaned statue.
        if item.is_some_and(|s| world::farming::CopperUse::applies(state, &s.id, false)) {
            return Ok(false);
        }
        let axe = item.filter(|s| s.id.starts_with("minecraft:") && s.id.ends_with("_axe"));
        if axe.is_some() && *state.name() != crate::chunk::statue::ID {
            return Ok(false);
        }
        let damage = axe
            .and_then(|tool| crate::menu::metadata(session.registry, tool).ok())
            .map_or(0, |meta| meta.max_damage);
        if self.dead()
            || self.has_transient_items()
            || axe.is_some_and(|tool| deny_item || tool.count != 1 || damage == 0)
            || !session.world.use_statue(
                &session.view,
                session.slot,
                pos,
                state.clone(),
                axe.is_some(),
            )?
        {
            session.correct(pos)?;
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        if axe.is_some() {
            self.wear_and_break(session, slot, 1, damage)?;
            self.send_slot(session.conn, session.registry, slot)?;
            session.refresh(self)?;
        }
        session.flush()?;
        self.swing_interaction(session, hand == 1, true)?;
        Ok(true)
    }
}
