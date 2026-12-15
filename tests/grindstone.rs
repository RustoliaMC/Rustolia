use rustolia::experience::{Orb, OrbOrigin};
use rustolia::grindstone::{Grindstones, VANILLA_GRINDSTONE};
use rustolia::menu::{Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::Tag;
use rustolia::player_data::Item;
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::{Arc, OnceLock};

fn tables() -> (&'static RegistrySnapshot, Arc<Grindstones>) {
    static DATA: OnceLock<(RegistrySnapshot, Arc<Grindstones>)> = OnceLock::new();
    let (r, t) = DATA.get_or_init(|| {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let tables = Arc::new(Grindstones::load(VANILLA_GRINDSTONE, &registry).unwrap());
        (registry, tables)
    });
    (r, t.clone())
}

#[test]
fn grinding_award_retains_player_and_reason_in_saved_orb() {
    let id = 0xABCDEF98_3210_4999_9ABC_3210FEDCBA98_u128.to_be_bytes();
    let mut random = LegacyRandomSource::new(43);
    let orb = Orb::spawn(42, [2; 16], 17, [12.5, 64.5, -21.5], [0.; 3], &mut random)
        .unwrap()
        .with_origin(OrbOrigin::Grindstone(id));
    let tag = orb.to_nbt().unwrap();
    let Some(Tag::Compound(data)) = tag.get("Paper.ExpData") else {
        panic!()
    };
    assert_eq!(data.get("reason"), Some(&Tag::String("GRINDSTONE".into())));
    assert_eq!(
        data.get("trigger"),
        Some(&Tag::IntArray(
            id.as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(i32::from_be_bytes)
                .collect()
        ))
    );
    assert!(data.get("source").is_none());
    let restored = Orb::from_nbt(82, &tag).unwrap().to_nbt().unwrap();
    assert_eq!(restored.get("Paper.ExpData"), tag.get("Paper.ExpData"));
}

#[test]
#[ignore = "requires vanilla registry and grindstone snapshots"]
fn named_books_reset_cost_and_retain_only_curses() {
    let (r, t) = tables();
    let mut book = Item::new("enchanted_book", 1).unwrap();
    book.set_custom_name(Some("Library")).unwrap();
    book.set_repair_cost(30).unwrap();
    book.set_stored_enchantment("efficiency", 1, r).unwrap();
    for (first, second) in [(Some(&book), None), (None, Some(&book))] {
        let out = t.resolve(first, second, r).unwrap().unwrap();
        assert_eq!(out.result.id, "minecraft:book");
        assert_eq!(out.result.repair_cost(), 0);
        assert_eq!(out.result.custom_name().as_deref(), Some("Library"));
        assert_eq!(out.result.stored_enchantment("efficiency"), 0);
        assert_eq!((out.experience.minimum(), out.experience.maximum()), (1, 1));
    }
    book.set_stored_enchantment("binding_curse", 2, r).unwrap();
    let out = t.resolve(Some(&book), None, r).unwrap().unwrap();
    assert_eq!(out.result.id, "minecraft:enchanted_book");
    assert_eq!(out.result.stored_enchantment("binding_curse"), 2);
    assert_eq!(out.result.stored_enchantment("efficiency"), 0);
    assert_eq!(out.result.repair_cost(), 1);
    let curse = t.resolve(None, Some(&out.result), r).unwrap().unwrap();
    let mut random = LegacyRandomSource::new(3);
    let before = random.state();
    assert_eq!(curse.experience.sample(&mut random), 0);
    assert_eq!(before, random.state());
    assert_eq!(curse.result, out.result);
    let mut ambiguous = book;
    ambiguous.set_enchantment("fortune", 3, r).unwrap();
    assert!(t.resolve(Some(&ambiguous), None, r).unwrap().is_none());
}

#[test]
#[ignore = "requires vanilla registry and grindstone snapshots"]
fn two_tools_merge_durability_keep_first_curse_and_award_both_inputs() {
    let (r, t) = tables();
    let mut a = Item::new("iron_pickaxe", 1).unwrap();
    a.set_damage(220).unwrap();
    a.set_repair_cost(24).unwrap();
    a.set_custom_name(Some("First")).unwrap();
    a.set_enchantment("efficiency", 3, r).unwrap();
    a.set_enchantment("binding_curse", 1, r).unwrap();
    let mut b = a.clone();
    b.set_damage(174).unwrap();
    b.set_custom_name(Some("Second")).unwrap();
    b.set_enchantment("binding_curse", 4, r).unwrap();
    b.set_enchantment("vanishing_curse", 1, r).unwrap();
    let out = t.resolve(Some(&a), Some(&b), r).unwrap().unwrap();
    assert_eq!(out.result.custom_name(), a.custom_name());
    assert_eq!(out.result.damage(), 132);
    assert_eq!(out.result.enchantment("efficiency"), 0);
    assert_eq!(out.result.enchantment("binding_curse"), 1);
    assert_eq!(out.result.enchantment("vanishing_curse"), 1);
    assert_eq!(out.result.repair_cost(), 3);
    assert_eq!(
        (out.experience.minimum(), out.experience.maximum()),
        (21, 41)
    );
    let mut random = LegacyRandomSource::new(277);
    let mut other = random.clone();
    for _ in 0..80 {
        assert_eq!(
            out.experience.sample(&mut random),
            21 + other.next_bounded(21)
        );
    }
    let reversed = t.resolve(Some(&b), Some(&a), r).unwrap().unwrap();
    assert_eq!(reversed.result.enchantment("binding_curse"), 4);
    assert_eq!(reversed.result.custom_name(), b.custom_name());
}

fn shift(menu: &mut Menu, inventory: &mut Inventory, slot: i16) -> rustolia::menu::Changes {
    let action = Click::new(menu.id(), -1, slot, 0, ContainerInput::QuickMove);
    menu.click(inventory, &action, false, tables().0).unwrap()
}

#[test]
#[ignore = "requires vanilla registry and grindstone snapshots"]
fn invalid_grids_and_full_destinations_do_not_spend_inputs() {
    let (r, t) = tables();
    let mut inventory = std::array::from_fn(|_| None);
    let mut stone = Item::new("stone", 2).unwrap();
    stone.set_enchantment("efficiency", 1, r).unwrap();
    assert!(t.resolve(Some(&stone), None, r).unwrap().is_none());
    stone.count = 1;
    let merged = t.resolve(Some(&stone), Some(&stone), r).unwrap().unwrap();
    assert_eq!(merged.result, Item::new("stone", 2).unwrap());
    let mut menu = Menu::grindstone(37, t).unwrap();
    assert!(menu.is_grindstone() && !menu.is_workbench() && !menu.is_anvil());
    assert!(menu.set_container_slot(0, None).is_err());
    inventory[0] = Some(Item::new("dirt", 7).unwrap());
    assert!(shift(&mut menu, &mut inventory, 30).slots.is_empty());
    assert!(menu.container().iter().all(Option::is_none));
    inventory[1] = Some(stone.clone());
    assert!(
        shift(&mut menu, &mut inventory, 31)
            .grindstone_taken
            .is_none()
    );
    inventory[..36].fill(Some(Item::new("dirt", 64).unwrap()));
    assert!(
        shift(&mut menu, &mut inventory, 2)
            .grindstone_taken
            .is_none()
    );
    assert_eq!(menu.container()[0], Some(stone.clone()));
    let mut copy = menu.clone();
    assert_eq!(copy.close(&mut inventory, r).unwrap(), vec![stone]);
    inventory[3] = None;
    let taken = shift(&mut menu, &mut inventory, 2);
    assert_eq!(taken.grindstone_taken.unwrap().minimum(), 1);
    assert_eq!(inventory[3], Some(Item::new("stone", 1).unwrap()));
    assert!(
        shift(&mut menu, &mut inventory, 2)
            .grindstone_taken
            .is_none()
    );
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
}

#[test]
#[ignore = "requires vanilla registry and grindstone snapshots"]
fn corrupt_grindstone_cost_tables_are_rejected() {
    use serde_json::json;
    let (r, _) = tables();
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(VANILLA_GRINDSTONE).unwrap()).unwrap();
    for (path, value) in [
        ("/protocol", json!(0)),
        ("/data_version", json!(0)),
        ("/menu_id", json!(0)),
        ("/rules/0/name", json!("missing:no_such_enchantment")),
        ("/rules/0/costs/2", json!(65536)),
        ("/rules/0/costs/2", json!(-5)),
        ("/rules/0/costs", json!([1])),
    ] {
        let mut bad = data.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(
            Grindstones::from_bytes(&serde_json::to_vec(&bad).unwrap(), r).is_err(),
            "{path}"
        );
    }
}
