//! Player slots are not menu wire indices. Stage the complete replacement,
//! including recipe previews and cursor, before acknowledging a mailbox job.
use super::*;
use crate::crafting::RecipeBook;
use crate::menu::{self, Inventory, Menu};
use crate::play::roster::EnderSnapshot;

fn index(id: u16, selected: usize) -> Option<usize> {
    match id {
        0..=35 => Some(usize::from(id)),
        98 => Some(selected),
        99 => Some(40),
        100..=103 => Some(usize::from(id - 64)),
        _ => None,
    }
}

fn ender(player: &Player, slots: &Slots) -> Option<EnderSnapshot> {
    slots
        .ids
        .iter()
        .any(|id| (200..=226).contains(id))
        .then(|| player.ender.command_snapshot())
}

fn selected(player: &Player, slots: &Slots, ender: Option<&EnderSnapshot>) -> Vec<(u16, Stack)> {
    let active = &player.menus.active;
    slots
        .ids
        .iter()
        .filter_map(|&id| {
            let item = match id {
                200..=226 => ender?.slots.get(usize::from(id - 200))?.clone(),
                499 => active.cursor().cloned(),
                500..=503 if active.id() == 0 => {
                    active.crafting().get(usize::from(id - 500))?.clone()
                }
                _ => player.inventory.get(index(id, player.selected)?)?.clone(),
            };
            Some((id, item))
        })
        .collect()
}

pub(super) fn read(player: &Player, slots: &Slots) -> Vec<Stack> {
    let ender = ender(player, slots);
    selected(player, slots, ender.as_ref())
        .into_iter()
        .map(|(_, stack)| stack)
        .collect()
}

struct Changes {
    count: usize,
    loot: Option<Reply>,
    before: Inventory,
    active: Menu,
    packets: Vec<(u32, Vec<u8>)>,
    ender: Option<EnderSnapshot>,
}

impl Changes {
    fn propose(
        &mut self,
        selected: usize,
        slots: Vec<(u16, Stack)>,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let menu = self.active.clone();
        let mut after = self.before.clone();
        for (id, item) in slots {
            match id {
                200..=226 => self.ender.as_mut().unwrap().slots[usize::from(id - 200)] = item,
                499..=503 => {
                    let preview = self
                        .active
                        .replace_transient(id, item, &after, recipes, registry)?;
                    self.packets
                        .extend(preview.into_iter().map(|p| (menu::SET_SLOT, p)));
                }
                _ => after[index(id, selected).unwrap()] = item,
            }
        }
        // Include the personal crafting grid and carried stack, never issue
        // a fake write to a chest or another active station's input slots.
        for slot in 0..self.active.slot_count() {
            if self.active.id() != 0 && self.active.player_index(slot).is_none() {
                continue;
            }
            if self.active.slot(slot, &after) == menu.slot(slot, &self.before) {
                continue;
            }
            if slot == 0 && self.active.id() == 0 && !self.packets.is_empty() {
                continue;
            }
            let body = self.active.slot_sync(slot, &after, registry)?;
            self.packets.push((menu::SET_SLOT, body));
        }
        if self.active.cursor() != menu.cursor() {
            self.packets
                .push((menu::SET_CURSOR_ITEM, self.active.cursor_sync(registry)?));
        }
        self.before = after;
        Ok(())
    }

    fn swap(&mut self, player: &mut Player) {
        std::mem::swap(&mut player.inventory, &mut self.before);
        std::mem::swap(&mut player.menus.active, &mut self.active);
    }
}

pub(super) fn write(
    player: &mut Player,
    session: &mut Session<'_>,
    edit: Arc<Edit>,
    receipt: mailbox::Receipt,
) -> io::Result<()> {
    player.refresh_crafting_limit(session)?;
    let ender = ender(player, &edit.slots);
    let mut values = selected(player, &edit.slots, ender.as_ref());
    let mut changes = Box::new(Changes {
        count: 0,
        loot: None,
        before: player.inventory.clone(),
        active: player.menus.active.clone(),
        packets: Vec::new(),
        ender,
    });
    let handle = session.slot.entity_handle();
    let center = session.view.center;
    let selected = player.selected;
    let recipes = session.world.recipes.clone();
    let registry = session.world.registry.clone();
    let task = edit.clone();
    let creative = player.abilities.mode == super::super::GameMode::Creative;
    let staged = session
        .slot
        .on_owner(&session.world.live, move || {
            handle.while_attached(center, || {
                let registry = registry
                    .as_deref()
                    .ok_or_else(|| invalid("Missing item registry"))?;
                if let Some(loot) = &task.loot {
                    changes.loot = Some(loot.player(
                        &task,
                        &changes.before,
                        selected,
                        creative,
                        &mut values,
                        registry,
                    )?);
                } else {
                    changes.count = task.select(&mut values, registry)?;
                }
                changes.propose(selected, values, recipes.as_deref(), registry)?;
                Ok::<_, io::Error>(changes)
            })
        })
        .ok()
        .flatten();
    let mut proposed = match staged {
        None => {
            receipt.accept(mailbox::missing_entity(), || {});
            return Ok(());
        }
        Some(Err(error)) => {
            receipt.accept(failure(error.to_string()), || {});
            return Ok(());
        }
        Some(Ok(changes)) => changes,
    };
    proposed.swap(player);
    if player.has_transient_items() && player.settled_inventory(session.registry).is_err() {
        proposed.swap(player);
        receipt.accept(
            failure("Cannot return carried items and crafting inputs"),
            || {},
        );
        return Ok(());
    }
    let name = &session.slot.name;
    let label = team::member(name, true, session.time.teams().by_member(name));
    let reply = proposed
        .loot
        .take()
        .unwrap_or_else(|| response::entity(&edit, session.registry, label, proposed.count));
    let accepted = if let Some(ender) = proposed.ender.take() {
        player
            .ender
            .command_commit(ender, || receipt.accept(reply, || {}))
    } else {
        receipt.accept(reply, || {})
    };
    if !accepted {
        proposed.swap(player);
        if receipt.pending() {
            receipt.accept(failure("Ender chest contents changed"), || {});
        }
        return Ok(());
    }
    player
        .menus
        .queue_equipment(&proposed.before, &player.inventory);
    session.publish(player);
    for (id, body) in proposed.packets {
        session.conn.send(id, &body)?;
    }
    Ok(())
}
