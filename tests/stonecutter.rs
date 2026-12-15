use rustolia::menu::{Changes, Click, ContainerInput, Inventory, Menu};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::stonecutter::{Stonecutters, VANILLA_STONECUTTER};
use std::sync::{Arc, OnceLock};

fn tables() -> (&'static RegistrySnapshot, Arc<Stonecutters>) {
    static DATA: OnceLock<(RegistrySnapshot, Arc<Stonecutters>)> = OnceLock::new();
    let (r, t) = DATA.get_or_init(|| {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let tables = Arc::new(Stonecutters::load(VANILLA_STONECUTTER, &registry).unwrap());
        (registry, tables)
    });
    (r, t.clone())
}

fn stack(name: &str, count: u8) -> Option<Item> {
    Some(Item::new(name, count).unwrap())
}

fn click(
    menu: &mut Menu,
    inventory: &mut Inventory,
    slot: i16,
    button: i8,
    mode: ContainerInput,
) -> Changes {
    let c = Click::new(menu.id(), -1, slot, button, mode);
    menu.click(inventory, &c, false, tables().0).unwrap()
}
fn shift(menu: &mut Menu, inventory: &mut Inventory, slot: i16) -> Changes {
    click(menu, inventory, slot, 0, ContainerInput::QuickMove)
}

fn grid(item: &str, count: u8, output: &str) -> (Menu, Inventory) {
    let mut menu = Menu::stonecutter(3, tables().1).unwrap();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[9] = stack(item, count);
    assert_eq!(menu.stonecutter_selection(), Some(0));
    shift(&mut menu, &mut inventory, 2);
    assert_eq!(menu.stonecutter_selection(), Some(-1));
    let selection = menu
        .stonecutter_options()
        .iter()
        .position(|r| r.result.id == output)
        .unwrap() as u32;
    assert!(menu.select_stonecutter(selection));
    assert!(!menu.select_stonecutter(selection));
    assert!(!menu.select_stonecutter(u32::MAX));
    (menu, inventory)
}

#[test]
#[ignore = "requires vanilla registry and stonecutter snapshots"]
fn selection_survives_stack_count_and_resets_after_swapping_the_input() {
    let (mut menu, mut inventory) = grid("stone", 4, "minecraft:stone_slab");
    let selection = menu.stonecutter_selection().unwrap();
    inventory[9] = stack("stone", 3);
    shift(&mut menu, &mut inventory, 2);
    assert_eq!(menu.stonecutter_selection(), Some(selection));
    assert_eq!(menu.container()[0], stack("stone", 7));
    click(&mut menu, &mut inventory, 1, 1, ContainerInput::Pickup);
    assert_eq!(menu.cursor(), stack("stone_slab", 2).as_ref());
    assert_eq!(menu.container()[0], stack("stone", 6));
    assert_eq!(menu.stonecutter_selection(), Some(selection));
    inventory[0] = stack("dirt", 8);
    click(&mut menu, &mut inventory, 0, 0, ContainerInput::Swap);
    assert_eq!(menu.stonecutter_selection(), Some(-1));
    assert!(menu.stonecutter_options().is_empty() && !menu.select_stonecutter(0));
    assert_eq!(menu.container(), [stack("dirt", 8), None]);
    assert_eq!(inventory[0], stack("stone", 6));
    assert!(menu.close(&mut inventory, tables().0).unwrap().is_empty());
    assert_eq!(inventory[1], stack("stone_slab", 2));
    assert_eq!(inventory[2], stack("dirt", 8));
    assert_eq!(inventory.iter().flatten().count(), 3);
}

#[test]
#[ignore = "requires vanilla registry and stonecutter snapshots"]
fn partial_shift_drops_only_the_part_that_did_not_fit() {
    let (mut menu, mut inventory) = grid("copper_block", 9, "minecraft:cut_copper_slab");
    inventory[..36].fill(stack("dirt", 64));
    assert!(shift(&mut menu, &mut inventory, 1).dropped.is_empty());
    assert_eq!(menu.container()[0], stack("copper_block", 9));
    inventory[17] = stack("cut_copper_slab", 61);
    let result = shift(&mut menu, &mut inventory, 1);
    assert_eq!(
        result.dropped,
        vec![Item::new("cut_copper_slab", 5).unwrap()]
    );
    assert_eq!(inventory[17], stack("cut_copper_slab", 64));
    assert_eq!(menu.container()[0], stack("copper_block", 8));
    assert!(shift(&mut menu, &mut inventory, 1).dropped.is_empty());
    inventory[20] = None;
    assert!(shift(&mut menu, &mut inventory, 1).dropped.is_empty());
    assert_eq!(inventory[20], stack("cut_copper_slab", 64));
    assert_eq!(menu.container(), [None, None]);
}

#[test]
#[ignore = "requires vanilla registry and stonecutter snapshots"]
fn one_stack_can_fill_eight_slots_without_exposing_a_result_on_close() {
    let (mut menu, mut inventory) = grid("copper_block", 64, "minecraft:cut_copper_slab");
    assert!(shift(&mut menu, &mut inventory, 1).dropped.is_empty());
    assert_eq!(inventory[0], None);
    assert_eq!(&inventory[1..=8], vec![stack("cut_copper_slab", 64); 8]);
    assert_eq!(menu.stonecutter_selection(), Some(-1));
    assert!(shift(&mut menu, &mut inventory, 1).slots.is_empty());
    let (mut menu, mut inventory) = grid("copper_block", 64, "minecraft:cut_copper_slab");
    assert!(menu.close(&mut inventory, tables().0).unwrap().is_empty());
    assert_eq!(inventory[0], stack("copper_block", 64));
    assert_eq!(inventory.iter().flatten().count(), 1);
    assert!(menu.container().iter().all(Option::is_none));
    assert_eq!(menu.stonecutter_selection(), Some(-1));
}

#[test]
#[ignore = "requires vanilla registry and stonecutter snapshots"]
fn full_cursor_does_not_lose_material_and_only_a_real_take_can_drop_items() {
    let (mut menu, mut inventory) = grid("stone", 4, "minecraft:stone_slab");
    inventory[9] = stack("stone_slab", 63);
    click(&mut menu, &mut inventory, 2, 0, ContainerInput::Pickup);
    click(&mut menu, &mut inventory, 1, 0, ContainerInput::Pickup);
    assert_eq!(menu.cursor(), stack("stone_slab", 63).as_ref());
    assert_eq!(menu.container()[0], stack("stone", 4));
    assert!(
        click(&mut menu, &mut inventory, 1, 1, ContainerInput::Throw)
            .dropped
            .is_empty()
    );
    click(&mut menu, &mut inventory, 2, 0, ContainerInput::Pickup);
    assert_eq!(
        click(&mut menu, &mut inventory, 1, 0, ContainerInput::Throw).dropped,
        vec![Item::new("stone_slab", 2).unwrap()]
    );
    assert_eq!(
        click(&mut menu, &mut inventory, 1, 1, ContainerInput::Throw).dropped,
        vec![Item::new("stone_slab", 2).unwrap(); 3]
    );
    assert_eq!(menu.container(), [None, None]);
    assert_eq!(inventory[9], stack("stone_slab", 63));
}

#[test]
#[ignore = "requires vanilla registry and stonecutter snapshots"]
fn stale_or_inconsistent_recipe_snapshot_cannot_supply_packet_data() {
    let (r, t) = tables();
    assert!(Menu::stonecutter(0, t).is_err());
    let original: serde_json::Value =
        serde_json::from_slice(&std::fs::read(VANILLA_STONECUTTER).unwrap()).unwrap();
    for (path, value) in [
        ("/packet", serde_json::json!(0)),
        ("/menu_id", serde_json::json!(1)),
        ("/protocol", serde_json::json!(2)),
        (
            "/properties/minecraft:smithing_base/0",
            serde_json::json!("minecraft:air"),
        ),
        (
            "/properties/minecraft:smithing_base/1",
            original["properties"]["minecraft:smithing_base"][0].clone(),
        ),
        ("/rules/1/name", original["rules"][0]["name"].clone()),
        ("/rules/0/count", serde_json::json!(99)),
        ("/rules/0/output", serde_json::json!("minecraft:missing")),
        ("/rules/0/input", serde_json::json!("minecraft:air")),
    ] {
        let mut modified = original.clone();
        *modified.pointer_mut(path).unwrap() = value;
        assert!(
            Stonecutters::from_bytes(&serde_json::to_vec(&modified).unwrap(), r).is_err(),
            "{path}"
        );
    }
    assert!(Stonecutters::from_bytes(&vec![0; 262145], r).is_err());
}
