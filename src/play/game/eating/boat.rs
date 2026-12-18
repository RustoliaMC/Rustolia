//! BoatItem uses the player's eye ray, including flowing liquid surfaces.
use super::*;

impl Player {
    pub(super) fn use_boat(&mut self, session: &mut Session<'_>, slot: usize) -> io::Result<bool> {
        let Some(item) = self.inventory[slot].as_ref() else {
            return Ok(false);
        };
        if world::Boat::for_item(&item.id).is_none() {
            return Ok(false);
        }
        let Some(targets) = session.targeting else {
            return Ok(true);
        };
        if self.dead()
            || self.waiting
            || self.has_transient_items()
            || self.life.active.is_some()
            || (session.world.copied() && !session.world.in_place_java())
            || crate::menu::metadata(session.registry, item).is_err()
        {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        let mut eye = self.pose;
        eye.pos[1] += self.geometry().eye();
        let Some(hit) = targets.cast_boat(
            eye.pos,
            eye.rotation,
            self.block_range(),
            session.registry,
            |pos| session.registry.block_id(&session.view.block(pos)?),
        ) else {
            return Ok(true);
        };
        let hand = u32::from(slot == 40);
        if session
            .world
            .player_boat(&session.view, session.slot, item, hit, eye, hand)?
            .is_none()
        {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        self.finish_placement(session, slot, false)?;
        self.swing_interaction(session, slot == 40, true)?;
        Ok(true)
    }
}
