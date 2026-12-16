//! Deliver wear events on the player's owner. Each callback sees the
//! current inventory, including changes to earlier pieces of armor.
use super::*;
use crate::armor::wear::{Event, Wear};
use crate::armor::{Armor, ArmorHit};
use crate::menu::Inventory;

impl Player {
    fn wear_events<'a, 'b>(
        &self,
        session: &'a mut Session<'b>,
    ) -> impl FnMut(&Inventory, usize, Event) -> io::Result<Option<i32>> + use<'a, 'b> {
        let roster::DetailSource {
            selected,
            vitals,
            max_health,
            experience,
            xp_delay,
            sleep_ticks,
            ..
        } = self.details();
        move |inventory, slot, event| {
            if session.controls.is_none() {
                return Ok(None);
            }
            if session.player_details {
                session.slot.refresh_details(roster::DetailSource {
                    inventory,
                    selected,
                    vitals,
                    max_health,
                    experience,
                    xp_delay,
                    sleep_ticks,
                });
            }
            let item = inventory[slot].as_ref().unwrap().clone();
            let control = match event {
                Event::Damage { damage, original } => PlayerControl::ItemDamage {
                    slot,
                    item,
                    damage,
                    original,
                },
                Event::Break => PlayerControl::ItemBreak { slot, item },
            };
            let reply = session.control(control)?;
            Ok(if reply.cancelled {
                Some(0)
            } else if let Some(LifeChange::ItemDamage(amount)) = reply.life {
                Some(amount)
            } else {
                None
            })
        }
    }

    /// The interaction controls when to send the changed slot. Items with
    /// a break replacement must also transform the stack before publication.
    pub(in crate::play::game) fn apply_wear(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        amount: u32,
        max_damage: u32,
    ) -> io::Result<bool> {
        if !self.vulnerable() || amount == 0 || max_damage == 0 {
            return Ok(false);
        }
        let wear = Wear {
            slot,
            amount,
            max_damage,
            // Elytra occupies the chest slot but is outside the armor
            // enchantable tag used by Unbreaking's extra protection roll.
            armor: (36..=39).contains(&slot)
                && self.inventory[slot]
                    .as_ref()
                    .is_none_or(|item| item.id != "minecraft:elytra"),
        };
        let prior = self.inventory[slot].as_ref().map(|stack| stack.id.clone());
        let events = self.wear_events(session);
        let changed = wear.apply(&mut self.inventory, &mut self.random, events)?;
        if changed
            && self.inventory[slot].is_none()
            && let Some(key) = prior
        {
            self.stats.increment(session, statistics::BROKEN, &key, 1);
        }
        Ok(changed)
    }

    pub(in crate::play::game) fn wear_and_break(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        amount: u32,
        max_damage: u32,
    ) -> io::Result<bool> {
        let changed = self.apply_wear(session, slot, amount, max_damage)?;
        if changed && self.inventory[slot].is_none() {
            let mut body = session.slot.id.to_be_bytes().to_vec();
            body.push(crate::armor::break_event(slot).unwrap_or(if slot == 40 { 48 } else { 47 }));
            session.entity_event(crate::armor::ENTITY_EVENT, &body)?;
        }
        Ok(changed)
    }

    pub(in crate::play::game) fn wear_equipment(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        amount: u32,
        max_damage: u32,
    ) -> io::Result<()> {
        if self.wear_and_break(session, slot, amount, max_damage)? {
            self.send_slot(session.conn, session.registry, slot)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn hurt_armor(
        &mut self,
        session: &mut Session<'_>,
        armor: &Armor,
        cause: &str,
        amount: f32,
    ) -> io::Result<ArmorHit> {
        let registry = session.registry;
        let mut broken = Vec::new();
        let mut events = self.wear_events(session);
        let result = armor.hurt_with_wear(
            &mut self.inventory,
            registry,
            cause,
            amount,
            &mut self.life.effects,
            &self.attributes,
            |inventory, wear| {
                let slot = wear.slot;
                let prior = inventory[slot].as_ref().map(|stack| stack.id.clone());
                let changed = wear.apply(inventory, &mut self.random, &mut events)?;
                if changed
                    && inventory[slot].is_none()
                    && let Some(key) = prior
                {
                    broken.push(key);
                }
                Ok(changed)
            },
        )?;
        drop(events);
        for key in broken {
            self.stats.increment(session, statistics::BROKEN, &key, 1);
        }
        Ok(result)
    }
}
