//! Canvas ClearInventoryCommands. Keep the active menu and inventory in
//! one proposal so an expired request cannot consume a cursor or advance
//! a remote slot state ID.
use super::{Player, Session, mailbox::Receipt, team};
use crate::command_args::item::ItemPredicate;
use crate::crafting::RecipeBook;
use crate::menu::{self, Inventory, Menu};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::io;

fn predicate(registry: &RegistrySnapshot, item: &str) -> io::Result<ItemPredicate> {
    let (predicate, tail) = crate::commands::read_clear_predicate(item, registry)
        .map_err(|_| invalid("invalid item predicate"))?;
    if !tail.is_empty() {
        return Err(invalid("trailing item predicate input"));
    }
    Ok(predicate)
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
        filter: Option<&ItemPredicate>,
        max_count: i32,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
        brewing: Option<&crate::brewing::Brewing>,
    ) -> io::Result<()> {
        if max_count < -1 {
            return Err(invalid("invalid item limit"));
        }
        let mut count = 0;
        let mut remove = |slot: &mut Option<Item>| {
            let Some(stack) = slot else { return false };
            if filter.is_some_and(|f| !f.matches_stack(stack, registry, brewing)) {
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
        let brewing = session.world.brewing().cloned();
        // Resolve and decode the predicate off the region thread.
        let filter = item
            .as_deref()
            .map(|item| predicate(session.registry, item))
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
                edit.clear(
                    filter?.as_ref(),
                    max_count,
                    recipes.as_deref(),
                    registry,
                    brewing.as_deref(),
                )?;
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
        edit.clear(None, 0, recipes, registry, None)?;
        assert_eq!(edit.count, if bench { 5 } else { 7 });
        assert!(edit.packets.is_empty());
        assert_eq!(
            edit.menu.slot(0, &edit.inventory).unwrap(),
            &Some(Item::new("oak_planks", 4)?)
        );
        edit.clear(None, 4, recipes, registry, None)?;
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

#[test]
fn clear_predicate_queries_original_counts_and_effective_components() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    let sword = Item::new("diamond_sword", 1)?;
    let mut damaged = sword.clone();
    damaged.set_damage(7)?;
    inventory[0] = Some(sword);
    inventory[1] = Some(damaged);
    inventory[2] = Some(Item::new("stone", 2)?);
    let mut edit = Edit {
        inventory: inventory.clone(),
        menu: Menu::inventory(),
        count: 0,
        packets: Vec::new(),
    };
    for (input, count) in [
        ("*[count=1]", 2),
        ("*[count~{min:2},!damage]", 2),
        ("*[damage]", 2),
        ("*[damage=0]", 1),
        ("*[!damage|damage~{damage:{min:5}}]", 3),
        ("minecraft:stone[max_stack_size~{},!damage,count=2]", 2),
    ] {
        let filter = predicate(&registry, input)?;
        edit.clear(Some(&filter), 0, None, &registry, None)?;
        assert_eq!(edit.count, count, "{input}");
        assert_eq!(edit.inventory, inventory);
        assert!(edit.packets.is_empty());
    }
    let filter = predicate(&registry, "*[count=2,!damage]")?;
    edit.clear(Some(&filter), 1, None, &registry, None)?;
    assert_eq!(edit.count, 1);
    assert_eq!(edit.inventory[2].as_ref().unwrap().count, 1);
    assert_eq!(edit.inventory[..2], inventory[..2]);
    Ok(())
}
