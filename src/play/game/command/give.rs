//! Stage gifts on the recipient's owner. The connection is the sole writer
//! of the live inventory and cannot switch slots during a command.
use super::{GameMode, Item, Player, Session, mailbox::Receipt, team};
use crate::menu::{self, Inventory, Menu};
use crate::play::world::ground::Source;
use crate::protocol::sound;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use crate::{drops, protocol::invalid};
use std::{io, sync::Arc};

mod display;
pub(super) use display::description as item_description;

struct Grant {
    inventory: Inventory,
    menu: Menu,
    stacks: Vec<(Item, bool)>,
    updates: Vec<Update>,
}

enum Update {
    Pickup(u32),
    Slot(Vec<u8>),
}

impl Grant {
    fn insert(
        &mut self,
        mut item: Item,
        count: u32,
        selected: usize,
        creative: bool,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let limit = u32::from(drops::stack_limit(&item, registry)?);
        if !(1..=limit * 100).contains(&count) {
            return Err(invalid("invalid give count"));
        }
        // Inventory.add only fills empty slots or increases a matching stack.
        // Keep the visible count after each broadcast, even if the next
        // stack changes that same slot again.
        let quantity = |slot: &Option<Item>| slot.as_ref().map_or(0, |i| i.count);
        let mut shown = self.inventory.each_ref().map(quantity);
        let mut remaining = count;
        while remaining > 0 {
            item.count = remaining.min(limit) as u8;
            remaining -= u32::from(item.count);
            let left = drops::give(&item, &mut self.inventory, selected, registry)?;
            // Inventory.add discards excess for players with instabuild.
            let fake = left == 0 || creative;
            item.count = if fake { 1 } else { left };
            self.stacks.push((item.clone(), fake));
            if fake {
                let id = registry
                    .id("minecraft:sound_event", "minecraft:entity.item.pickup")
                    .ok_or_else(|| invalid("missing item pickup sound"))?;
                self.updates.push(Update::Pickup(id));
            } else if remaining > 0 {
                // Partial insertion does not broadcast immediately. Flush
                // outstanding changes when the command finishes.
                continue;
            }
            for index in 0..self.menu.slot_count() {
                if let Some(slot) = self.menu.player_index(index)
                    && shown[slot] != quantity(&self.inventory[slot])
                {
                    let payload = self.menu.slot_sync(index, &self.inventory, registry)?;
                    self.updates.push(Update::Slot(payload));
                    shown[slot] = quantity(&self.inventory[slot]);
                }
            }
        }
        Ok(())
    }
}

fn reject(session: &mut Session<'_>, receipt: Option<&Receipt>, text: &str) -> io::Result<()> {
    let reply = team::failure(text);
    if let Some(receipt) = receipt {
        receipt.accept(reply, || {});
        Ok(())
    } else {
        session.command_reply(reply)
    }
}

impl Player {
    pub(super) fn apply_give(
        &mut self,
        session: &mut Session<'_>,
        item: Option<Item>,
        count: u32,
        receipt: Option<Receipt>,
    ) -> io::Result<()> {
        let Some(display) = display::description(session.registry, item.as_ref())
        else {
            return reject(session, receipt.as_ref(), "Unknown item");
        };
        let slot = session.slot;
        let entity = slot.entity_handle();
        let at = session.view.center;
        let registry = session.world.registry.clone();
        let selected = self.selected;
        let creative = self.abilities.mode == GameMode::Creative;
        let mut edit = Box::new(Grant {
            inventory: self.inventory.clone(),
            menu: self.menus.active.clone(),
            stacks: Vec::new(),
            updates: Vec::new(),
        });
        let staged = slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || {
                let registry = registry
                    .as_deref()
                    .ok_or_else(|| invalid("missing item registry"))?;
                // The air prototype is empty and never enters storage.
                if let Some(item) = item {
                    edit.insert(item, count, selected, creative, registry)?;
                } else if !(1..=100).contains(&count) {
                    return Err(invalid("invalid air give count"));
                }
                Ok::<_, io::Error>(edit)
            })
        });
        let Ok(Some(Ok(edit))) = staged else {
            return reject(
                session,
                receipt.as_ref(),
                "Cannot give this item to the player",
            );
        };
        let changed = edit.inventory != self.inventory;
        // Check close/disconnect capacity without giving directly to a
        // settled copy, which would duplicate the cursor and station inputs.
        if changed && self.has_transient_items() {
            let mut menu = self.menus.active.clone();
            let mut check = edit.inventory.clone();
            if !menu
                .set_selected(selected)
                .and_then(|()| menu.close(&mut check, session.registry))
                .is_ok_and(|overflow| overflow.is_empty())
            {
                return reject(
                    session,
                    receipt.as_ref(),
                    "Return carried items and crafting inputs before using /give",
                );
            }
        }
        let player = team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
        let reply = team::translated(
            "commands.give.success.single",
            "Gave %s %s to %s",
            [
                team::count(count as usize),
                display,
                player,
            ],
        );
        // The owner validates real and fake drops before acknowledging.
        // A cancellation also discards the private menu state and sounds.
        let receipt = receipt.map(Arc::new);
        let (local, approval) = match &receipt {
            Some(sender) => (None, Some((sender.clone(), reply))),
            None => (Some(reply), None),
        };
        let committed = session.world.give_stacks_if(
            &session.view,
            Some(slot),
            Source::Give(self.thrower(session)),
            edit.stacks,
            move || approval.is_none_or(|(sender, reply)| sender.accept(reply, || {})),
        );
        match committed {
            Ok(false) => return Ok(()),
            Err(error) => return reject(session, receipt.as_deref(), &error.to_string()),
            Ok(true) => {}
        }
        if changed {
            self.menus.queue_equipment(&self.inventory, &edit.inventory);
            self.inventory = edit.inventory;
            self.menus.active = edit.menu;
            session.publish(self);
        }
        for update in edit.updates {
            match update {
                Update::Pickup(id) => {
                    let pitch =
                        ((self.random.next_float() - self.random.next_float()) * 0.7 + 1.) * 2.;
                    session.world.effects.sound_at(
                        self.pose.pos,
                        id,
                        sound::PLAYERS,
                        0.2,
                        pitch,
                        None,
                    );
                    session.flush_effects(true)?;
                }
                Update::Slot(payload) => session.conn.send(menu::SET_SLOT, &payload)?,
            }
        }
        if let Some(reply) = local {
            session.command_reply(reply)?;
        }
        Ok(())
    }
}
