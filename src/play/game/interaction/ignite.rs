use super::*;
use crate::play::world::Ignition;

impl Player {
    pub(super) fn use_igniter(
        &mut self,
        session: &mut Session<'_>,
        against: [i32; 3],
        hand: u32,
        face: usize,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        if self.dead() || self.has_transient_items() {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let Some(stack) = self.inventory[index].as_mut() else {
            return Ok(false);
        };
        let registry = session.registry;
        let flint = stack.id == "minecraft:flint_and_steel";
        let (Some(expected), Ok(meta)) = (
            session.view.block(against),
            crate::menu::metadata(registry, stack),
        ) else {
            self.force_held_slot(session, index)?;
            return Ok(false);
        };
        if flint && meta.max_damage == 0 {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let original = stack.clone();
        let placement = BlockPlacement {
            door: None,
            against,
            hand,
            item: stack.clone(),
        };
        let tnt = *expected.name() == "minecraft:tnt" && !self.motion.shift;
        let ignited_tnt = tnt && session.level_time.rules().tnt_explodes;
        let result = if ignited_tnt {
            if !session
                .world
                .ignite_tnt(&session.view, against, session.slot)?
            {
                // A veto consumes the interaction, without wearing the tool.
                self.force_held_slot(session, index)?;
                self.swing_interaction(session, hand == 1, true)?;
                return Ok(true);
            }
            self.stats
                .increment(session, statistics::USED, &stack.id, 1);
            Ignition::Lit {
                pos: against,
                pitch: 1.,
            }
        } else {
            if tnt {
                use crate::nbt::{Compound, Tag, write_network};
                let mut message = Compound::new();
                message.insert(
                    "translate",
                    Tag::String("block.minecraft.tnt.disabled".into()),
                );
                let mut payload =
                    write_network(&Tag::Compound(message)).map_err(io::Error::other)?;
                payload.push(1);
                session.conn.send(124, &payload)?;
            }
            session
                .world
                .ignite(&session.view, expected, session.slot, face, placement)?
        };
        let lit = match result {
            Ignition::Denied => {
                self.force_held_slot(session, index)?;
                return Ok(false);
            }
            Ignition::Cancelled | Ignition::Reverted => false,
            Ignition::Lit { pos, pitch } => {
                // The owner played the sound before the placement callback.
                debug_assert!(pos == against || pos == redstone::offset(against, face));
                debug_assert!((0.8..=1.2).contains(&pitch));
                true
            }
        };

        // Both cancellations follow hurtAndBreak. Its draw and break animation
        // survive, but ItemStack.useOn restores the count and components.
        let survival = self.abilities.mode == GameMode::Survival;
        let changed = if survival && flint {
            let restore = (!lit).then(|| stack.clone());
            let wear = self.wear_and_break(session, index, 1, meta.max_damage);
            if let Some(previous) = restore {
                self.inventory[index] = Some(previous);
            }
            wear? && lit
        } else if survival && lit {
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[index] = None;
            }
            true
        } else {
            false
        };
        if matches!(result, Ignition::Reverted) {
            self.force_held_slot(session, index)?;
        } else if lit {
            if !ignited_tnt {
                self.complete_block_action(session, index, &original)?;
            }
            session.flush()?;
            self.swing_interaction(session, hand == 1, true)?;
            if changed {
                self.send_slot(session.conn, registry, index)?;
            }
        }
        Ok(lit)
    }
}
