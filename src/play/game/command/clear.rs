//! Canvas ClearInventoryCommands. Keep the active menu and inventory in
//! one proposal so an expired request cannot consume a cursor or advance
//! a remote slot state ID.
use super::{Player, Session, mailbox::Receipt, team};
use crate::crafting::RecipeBook;
use crate::menu::{self, Inventory, Menu};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;

const ITEMS: &str = "minecraft:item";

enum Predicate {
    Ids(Vec<u32>),
    Components(Item),
}

impl Predicate {
    fn matches(&self, registry: &RegistrySnapshot, stack: &Item) -> bool {
        match self {
            Self::Ids(ids) => registry
                .id(ITEMS, &stack.id)
                .is_some_and(|id| ids.contains(&id)),
            Self::Components(expected) => {
                stack.id == expected.id
                    && expected.components().iter().all(|(key, value)| {
                        stack.components().get(&key.to_string_lossy()) == Some(value)
                    })
            }
        }
    }
}

fn members(registry: &RegistrySnapshot, item: &str) -> io::Result<Predicate> {
    if item.contains('[') {
        let stack = crate::commands::component_target(item, registry)
            .map_err(|_| invalid("unsupported item predicate"))?;
        return Ok(Predicate::Components(stack));
    }
    let ids = if let Some(tag) = item.strip_prefix('#') {
        registry
            .tag_ids(ITEMS, tag)?
            .ok_or_else(|| invalid("unknown item tag"))?
    } else {
        vec![
            registry
                .id(ITEMS, item)
                .ok_or_else(|| invalid("unknown item"))?,
        ]
    };
    Ok(Predicate::Ids(ids))
}

struct Edit {
    inventory: Inventory,
    menu: Menu,
    count: usize,
    packets: Vec<(u32, Vec<u8>)>,
}

impl Edit {
    fn clear(
        &mut self,
        filter: Option<&Predicate>,
        max_count: i32,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if max_count < -1 {
            return Err(invalid("invalid item limit"));
        }
        let mut count = 0;
        let mut remove = |slot: &mut Option<Item>| {
            let Some(stack) = slot else { return false };
            if filter.is_some_and(|f| !f.matches(registry, stack)) {
                return false;
            }
            let mut amount = usize::from(stack.count);
            if max_count > 0 {
                amount = amount.min(max_count as usize - count);
            }
            count += amount;
            if max_count == 0 || amount == 0 {
                return false;
            }
            stack.count -= amount as u8;
            if stack.count == 0 {
                *slot = None;
            }
            true
        };
        // Inventory.getItem uses hotbar first, then storage, feet-to-head
        // armor and offhand. There are no player body or saddle stacks.
        for slot in &mut self.inventory {
            remove(slot);
        }
        let previews = self
            .menu
            .clear_transient(remove, &self.inventory, recipes, registry)?;
        self.packets
            .extend(previews.into_iter().map(|p| (menu::SET_SLOT, p)));
        self.count = count;
        Ok(())
    }

    fn swap(&mut self, player: &mut Player) {
        std::mem::swap(&mut self.inventory, &mut player.inventory);
        std::mem::swap(&mut self.menu, &mut player.menus.active);
    }

    fn stage(&mut self, player: &mut Player, registry: &RegistrySnapshot) -> io::Result<()> {
        // AbstractContainerMenu.broadcastChanges traverses active screen
        // slots in wire order and then the carried item.
        let active = &player.menus.active;
        let inventory_menu = self.menu.id() == 0;
        for index in 0..self.menu.slot_count() {
            if (inventory_menu && index == 0)
                || (!inventory_menu && self.menu.player_index(index).is_none())
            {
                continue;
            }
            if self.menu.slot(index, &self.inventory) != active.slot(index, &player.inventory) {
                let packet = self.menu.slot_sync(index, &self.inventory, registry)?;
                self.packets.push((menu::SET_SLOT, packet));
            }
        }
        if self.menu.cursor() != active.cursor() {
            self.packets
                .push((menu::SET_CURSOR_ITEM, self.menu.cursor_sync(registry)?));
        }
        if inventory_menu {
            // InventoryMenu.slotsChanged also forces the result on misses.
            let packet = self.menu.slot_sync(0, &self.inventory, registry)?;
            self.packets.push((menu::SET_SLOT, packet));
        }
        self.swap(player);
        if self.count != 0
            && player.has_transient_items()
            && player.settled_inventory(registry).is_err()
        {
            self.swap(player);
            return Err(invalid("cannot return transient items"));
        }
        Ok(())
    }
}

impl Player {
    pub(super) fn apply_clear(
        &mut self,
        session: &mut Session<'_>,
        item: Option<String>,
        max_count: i32,
        receipt: Option<Receipt>,
    ) -> io::Result<()> {
        self.refresh_crafting_limit(session)?;
        let slot = session.slot;
        let entity = slot.entity_handle();
        let at = session.view.center;
        let registry = session.world.registry.clone();
        let recipes = session.world.recipes.clone();
        // Resolve the synced tag off the region thread.
        let ids = item
            .as_deref()
            .map(|id| members(session.registry, id))
            .transpose();
        let mut edit = Box::new(Edit {
            inventory: self.inventory.clone(),
            menu: self.menus.active.clone(),
            count: 0,
            packets: Vec::new(),
        });
        let result = slot.on_owner(&session.world.live, move || {
            entity.while_attached(at, || {
                let registry = registry
                    .as_deref()
                    .ok_or_else(|| invalid("missing item registry"))?;
                edit.clear(ids?.as_ref(), max_count, recipes.as_deref(), registry)?;
                Ok::<_, io::Error>(edit)
            })
        })?;

        let mut staged = None;
        let reply = match result {
            None => team::failure("No player was found"),
            Some(Err(_)) => team::failure("Cannot clear this inventory"),
            Some(Ok(mut edit)) => {
                let player =
                    team::member(&slot.name, true, session.time.teams().by_member(&slot.name));
                let count = edit.count;
                if max_count != 0 && edit.stage(self, session.registry).is_err() {
                    team::failure("Cannot clear this inventory")
                } else {
                    if max_count != 0 {
                        staged = Some(edit);
                    }
                    if count == 0 {
                        team::failure(format!("No items were found on player {}", player.1))
                    } else if max_count == 0 {
                        team::translated(
                            "commands.clear.test.single",
                            "Found %s matching item(s) on player %s",
                            [team::count(count), player],
                        )
                    } else {
                        team::translated(
                            "commands.clear.success.single",
                            "Removed %s item(s) from player %s",
                            [team::count(count), player],
                        )
                    }
                }
            }
        };
        let local = if let Some(receipt) = receipt {
            if !receipt.accept(reply, || {
                if let Some(old) = &mut staged {
                    old.swap(self);
                }
            }) {
                return Ok(());
            }
            None
        } else {
            Some(reply)
        };
        if let Some(old) = staged {
            if old.count != 0 {
                session.publish(self);
            }
            for (id, packet) in old.packets {
                session.conn.send(id, &packet)?;
            }
            // ClearInventoryCommands forces the personal grid result even
            // when the active screen has a separate grid and state ID.
            if old.menu.id() != 0 {
                let packet = self
                    .menus
                    .hidden_preview(&self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
                self.menus.queue_equipment(&old.inventory, &self.inventory);
            }
        }
        if let Some(reply) = local {
            session.command_reply(reply)?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn clear_personal_grid_before_cursor_and_restore_on_rollback() -> io::Result<()> {
    use menu::{Click, ContainerInput};
    let registry = &RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let book = RecipeBook::load(crate::crafting::VANILLA_RECIPES, registry)?;
    let recipes = Some(&book);
    for mut menu in [Menu::inventory(), Menu::workbench(1)?] {
        let mut player = Player::default();
        let bench = menu.is_workbench();
        player.inventory[0] = Some(Item::new("oak_log", 2)?);
        player.inventory[1] = Some(Item::new("oak_log", 3)?);
        for (slot, input) in [
            (1, ContainerInput::Swap),
            (if bench { 38 } else { 37 }, ContainerInput::Pickup),
        ] {
            let click = Click::new(menu.id(), 0, slot, 0, input);
            menu.click_with_recipes(&mut player.inventory, &click, false, registry, recipes)?;
        }
        player.inventory[0] = Some(Item::new("oak_log", 1)?);
        player.inventory[40] = Some(Item::new("oak_log", 1)?);
        player.menus.active = menu.clone();
        let original = player.settled_inventory(registry)?;
        let mut edit = Edit {
            inventory: player.inventory.clone(),
            menu,
            count: 0,
            packets: Vec::new(),
        };
        edit.clear(None, 0, recipes, registry)?;
        assert_eq!(edit.count, if bench { 5 } else { 7 });
        assert!(edit.packets.is_empty());
        assert_eq!(
            edit.menu.slot(0, &edit.inventory).unwrap(),
            &Some(Item::new("oak_planks", 4)?)
        );
        edit.clear(None, 4, recipes, registry)?;
        assert_eq!(edit.packets.len(), usize::from(!bench));
        edit.stage(&mut player, registry)?;
        assert!(player.inventory.iter().all(Option::is_none));
        let active = &player.menus.active;
        assert_eq!(active.crafting()[0].is_some(), bench);
        assert_eq!(active.slot(0, &player.inventory).unwrap().is_some(), bench);
        assert_eq!(active.cursor().unwrap().count, if bench { 1 } else { 3 });
        edit.swap(&mut player);
        assert_eq!(player.menus.active.state_id(), 0);
        assert_eq!(player.menus.active.cursor().unwrap().count, 3);
        assert_eq!(player.settled_inventory(registry)?, original);
    }
    Ok(())
}
