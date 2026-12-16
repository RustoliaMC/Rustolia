use super::*;
use crate::play::world::anchor::AnchorUse;

impl Player {
    pub(super) fn use_anchor(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
        hand: u32,
    ) -> io::Result<bool> {
        let consume = match AnchorUse::decide(
            state,
            hand,
            self.inventory[self.selected].as_ref(),
            self.inventory[40].as_ref(),
            self.abilities.mode == GameMode::Creative,
        ) {
            AnchorUse::Pass => return Ok(false),
            AnchorUse::Activate => {
                if self.dead() || self.has_transient_items() {
                    return Ok(true);
                }
                if session.world.dimension() == crate::level::BuiltinDimension::Nether {
                    if session
                        .world
                        .can_bind_anchor(&session.view, pos, session.slot, state)?
                    {
                        session
                            .slot
                            .receive_spawnpoint(&mut self.life.respawn, false);
                        if session.set_anchor_spawn(&mut self.life.respawn, pos)? {
                            if let Some(id) = session.registry.id(
                                "minecraft:sound_event",
                                "minecraft:block.respawn_anchor.set_spawn",
                            ) {
                                session.world.effects.block_sound(pos, id, 1., 1., None);
                                session.flush()?;
                            }
                            self.swing_interaction(session, hand == 1, false)?;
                        }
                    }
                } else if session
                    .world
                    .activate_anchor(&session.view, pos, session.slot, state)?
                {
                    self.flush_blasts(session)?;
                    session.flush()?;
                    self.swing_interaction(session, hand == 1, false)?;
                }
                return Ok(true);
            }
            AnchorUse::Charge { consume } => consume,
        };
        let index = if hand == 0 { self.selected } else { 40 };
        if self.dead()
            || self.has_transient_items()
            || crate::menu::metadata(session.registry, self.inventory[index].as_ref().unwrap())
                .is_err()
            || !session
                .world
                .charge_anchor(&session.view, pos, session.slot, state)?
        {
            self.force_held_slot(session, index)?;
            return Ok(true);
        }
        if consume {
            let stack = self.inventory[index].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[index] = None;
            }
            session.publish(self);
        }
        session.flush()?;
        self.swing_interaction(session, hand == 1, true)?;
        if consume {
            self.send_slot(session.conn, session.registry, index)?;
        }
        Ok(true)
    }
}
