//! ServerPlayer.containerListener observes player slots only. Watching
//! committed inventory also covers pickups, commands and shared menus,
//! excluding result previews, the cursor and unsuccessful transactions.
use super::*;
use crate::menu::{Inventory, Menu, inventory_index};
use std::collections::HashSet;

#[derive(Default)]
pub(in crate::play::game) struct Watch {
    inventory: Option<Box<Inventory>>,
    tick: bool,
    water: bool,
    tick_done: bool,
    water_done: bool,
    // An advancement was completed even if PlayerRecipeDiscoverEvent
    // cancelled its reward. Do not retry it on every passive update.
    vetoed: HashSet<String>,
}

impl Watch {
    pub(in crate::play::game) fn active_tick(&mut self, water_block: bool) {
        self.tick |= !self.tick_done;
        self.water |= water_block && !self.water_done;
    }

    fn changes(&mut self, inventory: &Inventory, menu: &Menu) -> Vec<(usize, usize, Option<Item>)> {
        let previous = self
            .inventory
            .get_or_insert_with(|| Box::new(std::array::from_fn(|_| None)));
        if previous.as_ref() == inventory {
            return Vec::new();
        }
        let mut changes = Vec::new();
        let mut inspect = |slot: usize, index: usize| {
            if previous[index] != inventory[index] {
                let old = std::mem::replace(&mut previous[index], inventory[index].clone());
                changes.push((slot, index, old));
            }
        };
        for slot in 0..menu.slot_count() {
            if let Some(index) = menu.player_index(slot) {
                inspect(slot, index);
            }
        }
        // InventoryMenu.broadcastNonContainerSlotChanges handles these
        // slots even while another menu is active.
        if menu.id() != 0 {
            for slot in [5, 6, 7, 8, 45] {
                inspect(slot, inventory_index(slot as i16).expect("equipment slot"));
            }
        }
        changes
    }
}

impl Player {
    pub(in crate::play::game) fn check_recipe_triggers(
        &mut self,
        session: &mut Session<'_>,
        disabled: bool,
    ) -> io::Result<()> {
        if self.recipe_book.is_none() && self.advancements.is_none() {
            return Ok(());
        }
        let watch = &mut session.recipe_watch;
        let tick = std::mem::take(&mut watch.tick) && !disabled;
        let water = std::mem::take(&mut watch.water) && !disabled;
        // With live progress a criterion may be vetoed or revoked and must be
        // listened for again. The legacy recipe-only table has no revocation.
        watch.tick_done |= tick && self.advancements.is_none();
        watch.water_done |= water && self.advancements.is_none();
        let changes = watch.changes(&self.inventory, &self.menus.active);
        if changes.is_empty() && !tick && !water {
            return Ok(());
        }
        let tables = session.world.active_recipes();
        let sources = [
            tables.crafting.as_ref().map(|book| book.unlocks()),
            tables.cooking.as_ref().map(|tables| tables.unlocks()),
            tables.crafting.as_ref().map(|book| book.station_unlocks()),
        ];
        let occupied = self.inventory.iter().flatten().count();
        let mut awards = Vec::new();
        for (slot, index, old) in changes {
            // Paper's slot event may suppress this criterion without
            // reverting the inventory transaction that already happened.
            if session.controls.is_some()
                && self
                    .life_event(
                        session,
                        PlayerControl::InventorySlotChange {
                            slot: slot as i32,
                            index,
                            old,
                            new: self.inventory[index].clone(),
                        },
                    )?
                    .cancelled
            {
                continue;
            }
            if disabled {
                continue;
            }
            if self.advancements.is_some() {
                self.advance_inventory(session, index, occupied)?;
                continue;
            }
            let item = self.inventory[index].as_ref().map(|item| item.id.as_str());
            for source in sources.into_iter().flatten() {
                awards.extend(source.inventory(item, occupied));
            }
        }
        if self.advancements.is_some() {
            return self.advance_tick(session, tick, water);
        }
        for source in sources.into_iter().flatten() {
            if tick {
                awards.extend(source.tick().iter().map(String::as_str));
            }
            if water {
                awards.extend(source.water().iter().map(String::as_str));
            }
        }
        // Each completed advancement grants its own list of reward recipes.
        for name in awards {
            if session.recipe_watch.vetoed.contains(name)
                || self
                    .recipe_book
                    .as_ref()
                    .is_some_and(|state| state.contains(name))
            {
                continue;
            }
            self.award_recipes(session, std::iter::once(name))?;
            if self
                .recipe_book
                .as_ref()
                .is_some_and(|state| !state.contains(name))
            {
                session.recipe_watch.vetoed.insert(name.to_owned());
            }
        }
        Ok(())
    }
}
