//! PlaceOnWaterBlockItem.use picks the cell above the first outline or
//! source-fluid hit. The block itself decides whether that support is valid.
use super::*;
use world::farming::lily;

impl Player {
    pub(super) fn place_on_water(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<bool> {
        let Some(item) = self.inventory[slot].as_ref().filter(|s| lily::item(&s.id)) else {
            return Ok(false);
        };
        let Some(table) = session.targeting else {
            return Ok(true);
        };
        let registry = session.registry;
        if self.waiting
            || self.has_transient_items()
            || self.life.active.is_some()
            || (session.world.copied() && !session.world.in_place_java())
            || !self.abilities.mode.may_build()
            || crate::drops::stack_limit(item, registry).is_err()
        {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        let [x, y, z] = self.pose.pos;
        let Some(hit) = table.cast(
            [x, y + self.geometry().eye(), z],
            self.pose.rotation,
            self.block_range(),
            true,
            |p| registry.block_id(&session.view.block(p)?),
        ) else {
            return Ok(true);
        };
        let pos = crate::redstone::offset(hit.pos, 1);
        let Some(old) = session.view.block(pos) else {
            return Ok(true);
        };
        let new = BlockState::new(item.id.as_str());
        let Some(metadata) = registry.chunk_metadata(&new) else {
            return Ok(true);
        };
        let occupied = !metadata.collision.is_empty() && {
            let peers = session.slot.others();
            let mut players = std::iter::once((self.pose, self.geometry())).chain(
                peers
                    .values()
                    .filter(|peer| peer.mode != GameMode::Spectator)
                    .filter_map(|peer| peer.pose.map(|(pose, _)| (pose, peer.metadata.geometry()))),
            );
            players.any(|(pose, geometry)| {
                let body = geometry.body(pose.pos);
                metadata
                    .collision
                    .iter()
                    .any(|b| b.translated(pos.map(f64::from)).intersects(&body))
            })
        };
        // BlockItem uses the placed position itself as the against block
        // for this special BlockPlaceEvent, even when the ray hit a side.
        let place = BlockPlacement {
            door: None,
            against: pos,
            hand: u32::from(slot == 40),
            item: item.clone(),
        };
        if occupied
            || !self.in_reach(pos)
            || session.spawn_protected(pos)
            || !registry.is_air(&old)
            || !session.world.compare_and_set(
                &session.view,
                pos,
                old,
                new.clone(),
                session.slot,
                events::Action::Place(place),
            )?
        {
            session.correct(pos)?;
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        if let Some(profile) = session.world.block_sounds(registry, &new) {
            session.world.effects.block_sound(
                pos,
                profile.place,
                (profile.volume + 1.) * 0.5,
                profile.pitch * 0.8,
                Some(session.slot.id),
            );
        }
        self.finish_placement(session, slot, false)?;
        self.swing_interaction(session, slot == 40, true)?;
        Ok(true)
    }
}
