use rustolia::config::PurpurContainers;
use rustolia::menu::{self, Click, ContainerInput as Mode, EnderRows, Inventory, Menu, OUTSIDE};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::OnceLock;

fn registry() -> &'static RegistrySnapshot {
    static VANILLA: OnceLock<RegistrySnapshot> = OnceLock::new();
    VANILLA.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}

fn item(count: u8) -> Option<Item> {
    Some(Item::new("stone", count).unwrap())
}
fn empty() -> Inventory {
    std::array::from_fn(|_| None)
}
fn click(
    menu: &mut Menu,
    inventory: &mut Inventory,
    slot: i16,
    button: i8,
    mode: Mode,
) -> menu::Changes {
    let request = Click::new(menu.id(), i32::from(menu.state_id()), slot, button, mode);
    menu.click(inventory, &request, false, registry()).unwrap()
}

#[test]
fn player_and_chest_layouts_map_distinct_inventory_slot_orders() {
    let menu = Menu::inventory();
    assert_eq!(menu.slot_count(), 46);
    assert_eq!(menu.player_index(5), Some(39));
    assert_eq!(menu.player_index(8), Some(36));
    assert_eq!(menu.player_index(9), Some(9));
    assert_eq!(menu.player_index(44), Some(8));
    assert_eq!(menu.player_index(45), Some(40));
    let mut all = (0..46)
        .filter_map(|i| menu.player_index(i))
        .collect::<Vec<_>>();
    all.sort();
    assert_eq!(all, (0..41).collect::<Vec<_>>());
    for rows in 1..=6 {
        let menu = Menu::chest(7, rows, vec![]).unwrap();
        let top = rows as usize * 9;
        assert_eq!(menu.slot_count(), top + 36);
        assert_eq!(menu.player_index(top - 1), None);
        assert_eq!(menu.player_index(top), Some(9));
        assert_eq!(menu.player_index(top + 26), Some(35));
        assert_eq!(menu.player_index(top + 27), Some(0));
        assert_eq!(menu.player_index(top + 35), Some(8));
        assert_eq!(menu.player_index(top + 36), None);
    }
    assert!(Menu::chest(0, 3, vec![]).is_err());
    assert!(Menu::chest(1, 7, vec![]).is_err());
    assert!(Menu::chest(1, 3, vec![None; 28]).is_err());
}

#[test]
fn expansion_and_ender_chest_permissions_keep_hidden_storage_distinct() {
    let mut top = vec![None; 27];
    top[26] = item(6);
    let mut menu = Menu::single_chest(4, true, top).unwrap();
    assert_eq!(menu.container().len(), 54);
    assert_eq!(menu.container()[26], item(6));
    assert!(menu.set_container_slot(53, item(9)).unwrap());
    assert!(!menu.set_container_slot(53, item(9)).unwrap());
    assert!(menu.set_container_slot(54, None).is_err());
    let mut config = PurpurContainers::default();
    assert_eq!(
        EnderRows::resolve(&config, |_| true),
        EnderRows {
            visible: 3,
            stored: 3
        }
    );
    config.ender_chest_six_rows = true;
    config.ender_chest_permission_rows = true;
    assert_eq!(
        EnderRows::resolve(&config, |_| false),
        EnderRows {
            visible: 6,
            stored: 6
        }
    );
    let allow = |p: &str| p.ends_with(".two") || p.ends_with(".four");
    assert_eq!(
        EnderRows::resolve(&config, allow),
        EnderRows {
            visible: 4,
            stored: 6
        }
    );
    config.ender_chest_persist_hidden_rows = false;
    assert_eq!(
        EnderRows::resolve(&config, allow),
        EnderRows {
            visible: 4,
            stored: 4
        }
    );
    assert_eq!(menu::decode_close(&[0x80, 1]).unwrap(), 128);
    assert_eq!(menu::decode_close(&[0]).unwrap(), 0);
    assert_eq!(menu::decode_close(&[0x80, 2]).unwrap(), 256);
    assert_eq!(menu::decode_close(&[255, 255, 255, 255, 15]).unwrap(), -1);
    for invalid in [&[][..], &[1, 0], &[0x80]] {
        assert!(menu::decode_close(invalid).is_err());
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn stale_clicks_apply_then_resync_invalid_slots_or_ids_do_nothing() {
    let registry = registry();
    let mut menu = Menu::chest(5, 3, vec![item(7)]).unwrap();
    let mut inventory = empty();
    menu.full_sync(&inventory, registry).unwrap();
    let stale = Click::new(5, 0, 0, 1, Mode::Pickup);
    let changes = menu.click(&mut inventory, &stale, false, registry).unwrap();
    assert!(changes.resync && changes.cursor_changed && changes.correct_cursor);
    assert_eq!(changes.slots, [0]);
    assert_eq!(menu.container()[0], item(3));
    assert_eq!(menu.cursor().unwrap().count, 4);
    for (id, slot) in [(0, 0), (6, 2), (5, -2), (5, 63)] {
        let request = Click::new(id, 1, slot, 0, Mode::Pickup);
        assert!(
            menu.click(&mut inventory, &request, false, registry)
                .unwrap()
                .ignored
        );
    }
    assert_eq!(menu.cursor().unwrap().count, 4);
    assert_eq!(menu.state_id(), 1);
    assert!(menu.slot_sync(63, &inventory, registry).is_err());
    for _ in 0..32767 {
        menu.slot_sync(5, &inventory, registry).unwrap();
    }
    assert_eq!(menu.state_id(), 0);
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn predicted_items_never_create_stacks_and_packet_collection_limits_are_checked() {
    let registry = registry();
    let mut menu = Menu::inventory();
    let mut inventory = empty();
    let stone = registry.id("minecraft:item", "minecraft:stone").unwrap();
    assert!(stone < 128);
    let body = [
        0,
        0,
        0,
        9,
        0,
        0,
        1,
        0,
        9,
        1,
        stone as u8,
        64,
        0,
        0,
        1,
        stone as u8,
        63,
        0,
        0,
    ];
    let request = Click::decode(&body, registry).unwrap();
    let changes = menu
        .click(&mut inventory, &request, false, registry)
        .unwrap();
    assert!(changes.slots.is_empty() && changes.correct_cursor);
    assert_eq!(changes.corrections, [9]);
    assert!(menu.cursor().is_none() && inventory.iter().all(Option::is_none));
    for n in 0..body.len() {
        assert!(Click::decode(&body[..n], registry).is_err());
    }
    let mut trailing = body.to_vec();
    trailing.push(0);
    assert!(Click::decode(&trailing, registry).is_err());
    for bad in [
        &[0, 0, 0, 9, 0, 0, 129, 2][..],
        &[0, 0, 0, 9, 0, 0, 0, 1, 1, 1, 129, 2],
        &[0, 0, 0, 9, 0, 0, 0, 1, 1, 1, 0, 129, 2],
    ] {
        assert!(Click::decode(bad, registry).is_err());
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn close_returns_crafting_inputs_and_carried_stack_with_selected_slot_priority() {
    let mut menu = Menu::inventory();
    menu.set_selected(2).unwrap();
    let mut inventory = empty();
    inventory[0] = item(10);
    inventory[2] = item(62);
    inventory[40] = item(62);
    inventory[9] = item(18);
    click(&mut menu, &mut inventory, 9, 0, Mode::Pickup);
    click(&mut menu, &mut inventory, 1, 1, Mode::Pickup);
    assert_eq!(menu.crafting()[0], item(1));
    assert!(menu.close(&mut inventory, registry()).unwrap().is_empty());
    assert_eq!(inventory[2], item(64));
    assert_eq!(inventory[40], item(64));
    assert_eq!(inventory[0], item(24));
    assert!(menu.crafting().iter().all(Option::is_none));
    assert!(menu.cursor().is_none());
    let mut chest = Menu::chest(5, 3, vec![item(17)]).unwrap();
    inventory.fill(item(64));
    click(&mut chest, &mut inventory, 0, 0, Mode::Pickup);
    let drop = click(&mut chest, &mut inventory, OUTSIDE, 1, Mode::Pickup);
    assert_eq!(drop.dropped, [item(1).unwrap()]);
    assert_eq!(
        chest.close(&mut inventory, registry()).unwrap(),
        [item(16).unwrap()]
    );
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn drag_rechecks_changed_viewer_slots_and_disabled_creative_mode() {
    let mut inventory = empty();
    let mut chest = Menu::chest(2, 3, vec![item(9)]).unwrap();
    click(&mut chest, &mut inventory, 0, 2, Mode::Clone);
    assert!(chest.cursor().is_none());
    click(&mut chest, &mut inventory, 0, 0, Mode::Pickup);
    for (slot, button) in [(OUTSIDE, 0), (1, 1), (2, 1), (2, 1), (3, 1)] {
        click(&mut chest, &mut inventory, slot, button, Mode::QuickCraft);
    }
    chest
        .set_container_slot(2, Some(Item::new("dirt", 1).unwrap()))
        .unwrap();
    let changes = click(&mut chest, &mut inventory, OUTSIDE, 2, Mode::QuickCraft);
    assert_eq!(changes.slots, [1, 3]);
    assert_eq!(chest.container()[1], item(3));
    assert_eq!(chest.container()[2].as_ref().unwrap().id, "minecraft:dirt");
    assert_eq!(chest.cursor().unwrap().count, 3);
    for (slot, button) in [(OUTSIDE, 8), (4, 9), (5, 9)] {
        chest
            .click(
                &mut inventory,
                &Click::new(2, 0, slot, button, Mode::QuickCraft),
                true,
                registry(),
            )
            .unwrap();
    }
    click(&mut chest, &mut inventory, OUTSIDE, 10, Mode::QuickCraft);
    assert!(chest.container()[4].is_none() && chest.container()[5].is_none());
    assert_eq!(chest.cursor().unwrap().count, 3);
}
