//! BeehiveBlock.useItemOn consumes a bottle even in creative mode. This
//! runs before the creative item-use count restoration in ServerPlayerGameMode.
use super::*;

impl Player {
    pub(super) fn carve_pumpkin(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        hand: u32,
        face: usize,
    ) -> io::Result<bool> {
        let slot = if hand == 0 { self.selected } else { 40 };
        let Some(tool) = self.inventory[slot].clone() else {
            return Ok(false);
        };
        let damage = crate::menu::metadata(session.registry, &tool).map_or(0, |m| m.max_damage);
        let facing = if face < 2 {
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            [2, 5, 3, 4][heading as usize]
        } else {
            face
        };
        if self.dead()
            || self.has_transient_items()
            || self.life.active.is_some()
            || damage == 0
            || !session
                .world
                .carve_pumpkin(&session.view, session.slot, pos, facing, hand, tool)?
        {
            session.correct(pos)?;
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        if let Some(id) = session
            .registry
            .id("minecraft:sound_event", "minecraft:block.pumpkin.carve")
        {
            session.world.effects.block_sound(pos, id, 1., 1., None);
        }
        self.wear_and_break(session, slot, 1, damage)?;
        session.flush()?;
        self.send_slot(session.conn, session.registry, slot)?;
        session.refresh(self)?;
        self.stats
            .increment(session, statistics::USED, "minecraft:shears", 1);
        self.swing_interaction(session, hand == 1, true)?;
        Ok(true)
    }

    pub(super) fn harvest_hive(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(item) = self.inventory[index].clone() else {
            return Ok(false);
        };
        let shears = item.id == "minecraft:shears";
        let Ok(meta) = crate::menu::metadata(session.registry, &item) else {
            self.force_held_slot(session, index)?;
            return Ok(true);
        };
        if self.dead()
            || self.has_transient_items()
            || (session.world.copied() && !session.world.in_place_java())
            || self.life.active.is_some()
            || (shears && meta.max_damage == 0)
        {
            self.force_held_slot(session, index)?;
            return Ok(true);
        }
        // Prepare the bottle exchange before the owner changes the hive.
        let mut after = self.inventory.clone();
        let overflow = if shears {
            None
        } else {
            let extra = crate::fluids::containers::exchange(
                &mut after,
                index,
                self.selected,
                Some(Item::new("honey_bottle", 1)?),
                false,
                session.registry,
            )?;
            extra.filter(|_| self.abilities.mode != GameMode::Creative)
        };
        if !session.world.harvest_hive(
            &session.view,
            session.slot,
            pos,
            state.clone(),
            hand,
            item.clone(),
        )? {
            session.correct(pos)?;
            self.force_held_slot(session, index)?;
            return Ok(true);
        }
        if let Some(sound) = session.registry.id(
            "minecraft:sound_event",
            if shears {
                "minecraft:block.beehive.shear"
            } else {
                "minecraft:item.bottle.fill"
            },
        ) {
            session.world.effects.sound_at(
                self.pose.pos,
                sound,
                crate::protocol::sound::BLOCKS,
                1.,
                1.,
                (!shears).then_some(session.slot.id),
            );
        }
        if shears {
            self.wear_and_break(session, index, 1, meta.max_damage)?;
            session.flush()?;
            self.send_slot(session.conn, session.registry, index)?;
            session.refresh(self)?;
        } else {
            let before = std::mem::replace(&mut self.inventory, after);
            self.sync_container(session, &before, overflow)?;
        }
        self.stats.increment(session, statistics::USED, &item.id, 1);
        self.swing_interaction(session, hand == 1, true)?;
        Ok(true)
    }
}
