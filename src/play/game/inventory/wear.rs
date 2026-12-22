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
    ) -> impl FnMut(&Inventory, usize, &Item, Event) -> io::Result<Option<i32>> + use<'a, 'b> {
        let roster::DetailSource {
            selected,
            vitals,
            max_health,
            experience,
            xp_delay,
            sleep_ticks,
            ..
        } = self.details();
        move |inventory, slot, item: &Item, event| {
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
            let item = item.clone();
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

    fn worn_stack(&self, slot: usize) -> Option<&Item> {
        if slot < self.inventory.len() {
            self.inventory[slot].as_ref()
        } else {
            self.hidden_equipment[slot - self.inventory.len()].as_ref()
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
        let hidden = slot >= self.inventory.len();
        let index = if hidden {
            slot - self.inventory.len()
        } else {
            slot
        };
        let Some(stack) = self.worn_stack(slot) else {
            return Ok(false);
        };
        let prior = stack.id.clone();
        let wear = Wear {
            slot: index,
            amount,
            max_damage,
            armor: session
                .armor
                .is_some_and(|armor| armor.armor_enchantable(stack, session.registry)),
        };
        let mut events = self.wear_events(session);
        let changed = if hidden {
            wear.apply(&mut self.hidden_equipment, &mut self.random, |items, i, event| {
                events(&self.inventory, slot, items[i].as_ref().unwrap(), event)
            })?
        } else {
            wear.apply(&mut self.inventory, &mut self.random, |items, i, event| {
                events(items, slot, items[i].as_ref().unwrap(), event)
            })?
        };
        drop(events);
        if changed && self.worn_stack(slot).is_none() {
            self.stats.increment(session, statistics::BROKEN, &prior, 1);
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
        if changed && self.worn_stack(slot).is_none() {
            let mut body = session.slot.id.to_be_bytes().to_vec();
            body.push(match slot {
                40 => 48,
                41 => 65,
                42 => 68,
                _ => crate::armor::break_event(slot).unwrap_or(47),
            });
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
            self.send_slot_value(session.conn, session.registry, slot, self.worn_stack(slot))?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn hurt_armor(
        &mut self,
        session: &mut Session<'_>,
        armor: &Armor,
        cause: &str,
        outcome: crate::armor::DamageOutcome,
    ) -> io::Result<ArmorHit> {
        let registry = session.registry;
        let mut broken = Vec::new();
        let mut events = self.wear_events(session);
        let result = armor.apply_wear(
            &mut self.inventory,
            registry,
            cause,
            outcome,
            |inventory, wear| {
                let slot = wear.slot;
                let prior = inventory[slot].as_ref().map(|stack| stack.id.clone());
                let changed = wear.apply(inventory, &mut self.random, |items, i, event| {
                    events(items, i, items[i].as_ref().unwrap(), event)
                })?;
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
