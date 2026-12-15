use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::{Compound, Tag};
use rustolia::player_data::{Item, PlayerData, PlayerPose};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::smithing::{Smithing, VANILLA_SMITHING};
use std::sync::{Arc, OnceLock};

fn tables() -> (&'static RegistrySnapshot, Arc<Smithing>) {
    static DATA: OnceLock<(RegistrySnapshot, Arc<Smithing>)> = OnceLock::new();
    let (r, t) = DATA.get_or_init(|| {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let tables = Arc::new(Smithing::load(VANILLA_SMITHING, &registry).unwrap());
        (registry, tables)
    });
    (r, t.clone())
}

fn stack(name: &str, count: u8) -> Item {
    Item::new(name, count).unwrap()
}

fn action(
    menu: &mut Menu,
    inventory: &mut Inventory,
    slot: i16,
    button: i8,
    input: ContainerInput,
) -> menu::Changes {
    let click = Click::new(menu.id(), -1, slot, button, input);
    menu.click(inventory, &click, false, tables().0).unwrap()
}

fn shift(menu: &mut Menu, inventory: &mut Inventory, slot: i16) {
    action(menu, inventory, slot, 0, ContainerInput::QuickMove);
}

fn filled() -> (Menu, Inventory) {
    let mut menu = Menu::smithing(1, tables().1).unwrap();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[9] = Some(stack("coast_armor_trim_smithing_template", 3));
    inventory[10] = Some(stack("diamond_chestplate", 1));
    inventory[11] = Some(stack("resin_brick", 2));
    for slot in [4, 5, 6] {
        shift(&mut menu, &mut inventory, slot);
    }
    assert!(menu.container()[3].is_some());
    (menu, inventory)
}

#[test]
#[ignore = "requires vanilla registry and smithing snapshots"]
fn retrim_and_upgrade_preserve_patch_and_protect_duplicate_trim() {
    let (r, t) = tables();
    let mut base = stack("diamond_leggings", 1);
    base.set_custom_name(Some("Family heirloom")).unwrap();
    base.set_damage(143).unwrap();
    base.set_repair_cost(5).unwrap();
    base.set_enchantment("binding_curse", 1, r).unwrap();
    base.set_trim("resin", "flow", r).unwrap();
    let template = stack("flow_armor_trim_smithing_template", 4);
    assert!(
        t.resolve(&template, &base, &stack("resin_brick", 1), r)
            .unwrap()
            .is_none()
    );
    let changed = t
        .resolve(&template, &base, &stack("lapis_lazuli", 12), r)
        .unwrap()
        .unwrap();
    assert_eq!(base.trim().unwrap().material, "minecraft:resin");
    base.set_trim("lapis", "flow", r).unwrap();
    assert_eq!(base, changed);
    let transformed = t
        .resolve(
            &stack("netherite_upgrade_smithing_template", 2),
            &changed,
            &stack("netherite_ingot", 3),
            r,
        )
        .unwrap()
        .unwrap();
    assert_eq!(transformed.id, "minecraft:netherite_leggings");
    assert_eq!(transformed.components(), changed.components());
    assert!(
        t.resolve(
            &template,
            &stack("diamond_spear", 1),
            &stack("diamond", 1),
            r
        )
        .unwrap()
        .is_none()
    );
    assert!(
        t.resolve(
            &template,
            &stack("diamond_chestplate", 2),
            &stack("diamond", 1),
            r
        )
        .is_err()
    );
}

#[test]
#[ignore = "requires vanilla registry and smithing snapshots"]
fn no_preview_duplication_when_full_closing_or_throwing() {
    let (r, _) = tables();
    let (mut menu, mut inventory) = filled();
    inventory[..36].fill(Some(stack("stone", 64)));
    let before = menu.container().to_vec();
    shift(&mut menu, &mut inventory, 3);
    action(&mut menu, &mut inventory, 3, 0, ContainerInput::Swap);
    assert_eq!(menu.container(), before);
    let drops = menu.close(&mut inventory, r).unwrap();
    assert_eq!(
        drops,
        before[..3].iter().flatten().cloned().collect::<Vec<_>>()
    );
    assert!(menu.container().iter().all(Option::is_none));
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
    let (mut menu, mut inventory) = filled();
    let output = menu.container()[3].clone().unwrap();
    let change = action(&mut menu, &mut inventory, 3, 1, ContainerInput::Throw);
    assert_eq!(change.dropped, vec![output]);
    assert!(
        action(&mut menu, &mut inventory, 3, 1, ContainerInput::Throw)
            .dropped
            .is_empty()
    );
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
    assert_eq!(
        inventory[0],
        Some(stack("coast_armor_trim_smithing_template", 2))
    );
    assert_eq!(inventory[1], Some(stack("resin_brick", 1)));
    assert_eq!(inventory.iter().flatten().count(), 2);
}

#[test]
#[ignore = "requires vanilla registry and smithing snapshots"]
fn occupied_inputs_reroute_quick_moves_and_reject_manual_misplacement() {
    let (mut menu, mut inventory) = filled();
    inventory[0] = Some(stack("resin_brick", 4));
    shift(&mut menu, &mut inventory, 31);
    assert_eq!(inventory[9], Some(stack("resin_brick", 4)));
    assert_eq!(menu.container()[2], Some(stack("resin_brick", 2)));
    action(&mut menu, &mut inventory, 4, 0, ContainerInput::Pickup);
    let before = menu.container().to_vec();
    for slot in [0, 1, 3] {
        action(&mut menu, &mut inventory, slot, 0, ContainerInput::Pickup);
        assert_eq!(menu.container(), before);
        assert_eq!(menu.cursor(), Some(&stack("resin_brick", 4)));
    }
    action(&mut menu, &mut inventory, 2, 1, ContainerInput::Pickup);
    assert_eq!(menu.container()[2], Some(stack("resin_brick", 3)));
    assert_eq!(menu.cursor(), Some(&stack("resin_brick", 3)));
    assert!(menu.set_container_slot(3, None).is_err());
}

#[test]
#[ignore = "requires vanilla registry and smithing snapshots"]
fn creative_trim_requires_complete_registered_holders() {
    let (r, _) = tables();
    let id = u8::try_from(
        r.id("minecraft:data_component_type", "minecraft:trim")
            .unwrap(),
    )
    .unwrap();
    assert!(id < 128);
    let mut armor = stack("iron_chestplate", 1);
    let before = armor.clone();
    for bytes in [
        vec![1, 0, id, 1, 0],
        vec![1, 0, id, 2, 1, 0],
        vec![1, 0, id, 2, 127, 1],
    ] {
        assert!(!menu::read_patch(&bytes, r, &mut armor).unwrap());
        assert_eq!(armor, before);
    }
    for bytes in [
        vec![1, 0, id, 1, 1],
        vec![1, 0, id, 3, 1, 1, 1],
        vec![2, 0, id, 2, 1, 1, id, 2, 1, 1],
    ] {
        assert!(menu::read_patch(&bytes, r, &mut armor).is_err());
        assert_eq!(armor, before);
    }
    assert!(menu::read_patch(&[1, 0, id, 2, 1, 1], r, &mut armor).unwrap());
    let valid = armor.clone();
    assert!(armor.set_trim("invalid", "coast", r).is_err());
    assert_eq!(armor, valid);
    assert!(menu::read_patch(&[1, 0, id, 2, 2, 2], r, &mut armor).is_err());
    assert_eq!(armor, valid);
}

#[test]
fn inline_material_survives_read_and_is_ineligible_for_regular_menus() {
    let uuid = [3; 16];
    let mut profile = PlayerData::new_creative("LocalPlayer", uuid, PlayerPose::default()).unwrap();
    profile.set_stack(0, Some(stack("iron_helmet", 1))).unwrap();
    let mut data = profile.into_nbt();
    let Some(Tag::List(items)) = data.get_mut("Inventory") else {
        panic!()
    };
    let Tag::Compound(item) = &mut items[0] else {
        panic!()
    };
    let mut trim = Compound::new();
    trim.insert("material", Tag::Compound(Compound::new()));
    trim.insert("pattern", Tag::String("minecraft:bolt".into()));
    let mut patch = Compound::new();
    patch.insert("minecraft:trim", Tag::Compound(trim));
    item.insert("components", Tag::Compound(patch));
    let loaded = PlayerData::from_nbt(data.clone(), uuid).unwrap();
    let stack = loaded.inventory(0).unwrap().as_ref().unwrap();
    assert!(stack.trim().is_none());
    assert!(!menu::supported(stack));
    assert_eq!(loaded.into_nbt(), data);
}

#[test]
#[ignore = "requires vanilla registry and smithing snapshots"]
fn invalid_snapshot_rejects_mismatched_versions_and_slot_references() {
    let (r, _) = tables();
    let original: serde_json::Value =
        serde_json::from_slice(&std::fs::read(VANILLA_SMITHING).unwrap()).unwrap();
    for (path, replacement) in [
        ("/protocol", serde_json::json!(1)),
        ("/menu_id", serde_json::json!(0)),
        ("/slots/1/0", serde_json::json!("minecraft:apple")),
        (
            "/materials/minecraft:redstone",
            serde_json::json!("minecraft:stone"),
        ),
        ("/rules/0/inputs/1/0", serde_json::json!("minecraft:stone")),
        (
            "/rules/0/pattern",
            serde_json::json!("minecraft:no_such_pattern"),
        ),
    ] {
        let mut modified = original.clone();
        *modified.pointer_mut(path).unwrap() = replacement;
        assert!(
            Smithing::from_bytes(&serde_json::to_vec(&modified).unwrap(), r).is_err(),
            "{path}"
        );
    }
    assert!(Smithing::from_bytes(&vec![0; 131073], r).is_err());
    assert!(Menu::smithing(0, tables().1).is_err());
}
