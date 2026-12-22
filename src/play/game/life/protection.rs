//! LivingEntity.checkTotemDeathProtection runs before PlayerDeathEvent.
//! The item is selected in interaction hand order even during another use.
use super::*;
use crate::consumption::custom;
use crate::play::EffectCause;

impl Player {
    pub(super) fn check_death_protection(
        &mut self,
        session: &mut Session<'_>,
        cause: &str,
    ) -> io::Result<bool> {
        if crate::armor::tags::DamageTags::new(session.registry, cause)
            .has("minecraft:bypasses_invulnerability")
        {
            return Ok(false);
        }
        let protection = [self.selected, 40].into_iter().find_map(|slot| {
            let item = self.inventory[slot].as_ref()?;
            let effects = custom::death_protection(item, session.registry)?;
            Some((slot, item.clone(), effects))
        });
        if session.controls.is_some() {
            let hand = protection.as_ref().map(|(slot, ..)| u32::from(*slot == 40));
            let reply = self.life_event(session, PlayerControl::Resurrect { hand })?;
            if reply.cancelled
                || hand.is_none() && !matches!(reply.life, Some(LifeChange::Resurrect))
            {
                return Ok(false);
            }
        } else if protection.is_none() {
            return Ok(false);
        }

        let mut changed = None;
        let effects = if let Some((slot, original, effects)) = protection {
            let held = &mut self.inventory[slot];
            if held.as_ref() != Some(&original) {
                return Ok(false);
            }
            if original.count == 1 {
                *held = None;
            } else if let Some(stack) = held {
                stack.count -= 1;
            }
            changed = Some(slot);
            self.stats
                .increment(session, statistics::USED, &original.id, 1);
            self.advance_item_event(session, crate::advancements::Event::Totem, &original)?;
            if custom::use_vibrations(&original) {
                session.world.player_game_event(
                    session.slot.id,
                    self.pose.pos,
                    "minecraft:item_interact_finish",
                )?;
            }
            effects
        } else {
            // Paper restores the stock effect list when a plugin explicitly
            // allows resurrection without any item to consume or credit.
            custom::totem_effects()
        };
        self.life.state.health = 1.0_f32.min(self.max_health());
        self.custom_consume_effects(session, &effects, EffectCause::Totem)?;
        let mut event = session.slot.id.to_be_bytes().to_vec();
        event.push(35); // EntityEvent.PROTECTED_FROM_DEATH
        session.entity_event(34, &event)?;
        if let Some(slot) = changed {
            if slot == 40 {
                self.sync_inventory_hand(session, slot, false)?;
            } else {
                self.force_held_slot(session, slot)?;
            }
        }
        session.refresh(self)?;
        Ok(true)
    }
}
