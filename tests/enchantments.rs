use rustolia::enchantments::{Passives, tool_wear};
use rustolia::menu::{self, Click, ContainerInput as Mode, Inventory, Menu};
use rustolia::nbt::{Compound, Tag};
use rustolia::player_data::{Item, PlayerData, PlayerPose};
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::OnceLock;

fn registry() -> &'static RegistrySnapshot {
    static SNAPSHOT: OnceLock<RegistrySnapshot> = OnceLock::new();
    SNAPSHOT.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}
fn empty() -> Inventory {
    std::array::from_fn(|_| None)
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn enchanted_book_is_distinct_from_active_gear_and_maps_preserve_identity() {
    let r = registry();
    let mut book = Item::new("enchanted_book", 1).unwrap();
    let mut active = Item::new("diamond_pickaxe", 1).unwrap();
    assert!(active.set_stored_enchantment("efficiency", 5, r).is_err());
    for name in r.entries("minecraft:enchantment").unwrap() {
        book.set_stored_enchantment(name, 255, r).unwrap();
        active.set_enchantment(name, 128, r).unwrap();
        assert_eq!(book.stored_enchantment(name), 255);
        assert_eq!(book.enchantment(name), 0);
        assert_eq!(active.enchantment(name), 128);
        assert_eq!(active.stored_enchantment(name), 0);
    }
    assert!(menu::supported(&book));
    assert!(menu::supported_with_registry(&active, r));
    assert_eq!(book.stored_enchantment("efficiency"), 255);
    assert_eq!(active.enchantment("minecraft:efficiency"), 128);
    let mut inventory = empty();
    inventory[2] = Some(book.clone());
    inventory[4] = Some(active.clone());
    assert_eq!(Passives::from_inventory(&inventory, 2), Passives::default());
    let values = Passives::from_inventory(&inventory, 4);
    assert_eq!(values.mining_speed(8., false), 1032.);
    assert_eq!(values.mining_speed(1., true), 0.2);
    assert_eq!(values.respiration, 0);
    assert!(active.set_enchantment("custom:no_entry", 0, r).is_err());
    assert_eq!(inventory[4].as_ref(), Some(&active));
    for name in r.entries("minecraft:enchantment").unwrap() {
        book.set_stored_enchantment(name, 0, r).unwrap();
        active.set_enchantment(name, 0, r).unwrap();
    }
    assert!(!book.has_components() && !active.has_components());
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn malformed_delimited_component_cannot_partially_update_a_stack() {
    let r = registry();
    let component =
        |name: &str| u8::try_from(r.id("minecraft:data_component_type", name).unwrap()).unwrap();
    let e = component("minecraft:enchantments");
    let repair = component("minecraft:repair_cost");
    let damage = component("minecraft:damage");
    assert!(e < 128 && repair < 128 && damage < 128);
    let mut stack = Item::new("diamond_boots", 1).unwrap();
    stack.set_damage(5).unwrap();
    for patch in [
        vec![1, 0, e, 3, 1, 0, 0],
        vec![1, 0, e, 4, 1, 0, 128, 2],
        vec![1, 0, e, 3, 1, 126, 1],
        vec![1, 0, e, 5, 2, 0, 1, 0, 2],
        vec![1, 0, e, 1, 127],
        vec![1, 0, e, 2, 1, 0, 1],
        vec![1, 0, e, 4, 1, 0, 1, 0],
        vec![1, 0, e, 3, 1, 0, 1, 0],
        vec![1, 0, damage, 1, 3],
        vec![2, 0, e, 1, 0, e, 1, 0],
        vec![2, 0, repair, 1, 1, e, 3, 1, 0],
        vec![2, 0, repair, 1, 1, 127, 0],
        vec![0, 1, e],
        vec![5, 0],
    ] {
        let old = stack.clone();
        assert!(
            !menu::read_patch(&patch, r, &mut stack).unwrap_or(false),
            "{patch:?}"
        );
        assert_eq!(stack, old);
    }
    assert!(menu::read_patch(&[1, 0, e, 4, 1, 0, 255, 1], r, &mut stack).unwrap());
    assert_eq!(
        stack.enchantment(r.name("minecraft:enchantment", 0).unwrap()),
        255
    );
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn unsupported_saved_maps_are_preserved_and_never_encoded() {
    let r = registry();
    const ID: [u8; 16] = 0xfedcba98_7654_4abc_8def_001122334455_u128.to_be_bytes();
    for (name, tag) in [
        ("minecraft:protection", Tag::Int(-1)),
        ("minecraft:efficiency", Tag::Int(256)),
        ("minecraft:silk_touch", Tag::Byte(1)),
        ("minecraft:missing", Tag::Int(3)),
        ("plugin:fortune", Tag::Int(1)),
        ("levels", Tag::Compound(Compound::new())),
    ] {
        let mut profile =
            PlayerData::new_creative("LocalPlayer", ID, PlayerPose::default()).unwrap();
        profile.set_hotbar(0, Some("diamond_pickaxe"), 1).unwrap();
        let mut root = profile.into_nbt();
        let Some(Tag::List(items)) = root.get_mut("Inventory") else {
            panic!()
        };
        let Tag::Compound(entry) = &mut items[0] else {
            panic!()
        };
        let levels = Tag::Compound([(name, tag)].into_iter().collect());
        entry.insert(
            "components",
            Tag::Compound([("minecraft:enchantments", levels)].into_iter().collect()),
        );
        let data = PlayerData::from_nbt(root, ID).unwrap();
        let mut stack = data.hotbar[0].clone().unwrap();
        assert!(!menu::supported_with_registry(&stack, r));
        let mut bytes = vec![1, 2];
        assert!(menu::write_stack(&mut bytes, r, Some(&stack)).is_err());
        assert_eq!(bytes, [1, 2]);
        assert!(stack.set_enchantment("efficiency", 1, r).is_err());
        assert_eq!(data.hotbar[0].as_ref(), Some(&stack));
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn binding_curse_prevents_survival_inventory_extraction() {
    let r = registry();
    let mut item = Item::new("diamond_helmet", 1).unwrap();
    item.set_enchantment("binding_curse", 1, r).unwrap();
    let mut inventory = empty();
    inventory[39] = Some(item.clone());
    let mut menu = Menu::inventory();
    for input in [Mode::Pickup, Mode::QuickMove, Mode::Swap, Mode::Throw] {
        let changes = menu
            .click(&mut inventory, &Click::new(0, 0, 5, 0, input), false, r)
            .unwrap();
        assert!(changes.dropped.is_empty() && changes.slots.is_empty() && menu.cursor().is_none());
        assert_eq!(inventory[39].as_ref(), Some(&item));
    }
    menu.click(
        &mut inventory,
        &Click::new(0, 0, 5, 0, Mode::Pickup),
        true,
        r,
    )
    .unwrap();
    assert_eq!(menu.cursor(), Some(&item));
    assert!(inventory[39].is_none());
}

#[test]
fn inactive_passive_effects_leave_rng_and_base_attributes_unchanged() {
    let p = Passives::default();
    let mut random = LegacyRandomSource::new(12);
    let before = random.state();
    assert_eq!(p.decrease_air_supply(-19, &mut random), -20);
    assert_eq!(p.ignite_ticks(300), 300);
    assert_eq!(p.mining_speed(5., false), 5.);
    assert_eq!(p.mining_speed(5., true), 1.);
    assert_eq!(p.sneaking_speed(), 0.3);
    assert_eq!(
        tool_wear(&Item::new("iron_shovel", 1).unwrap(), 4, &mut random),
        4
    );
    assert_eq!(before, random.state());
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn mending_validates_first_and_leaves_storage_and_books_untouched() {
    use rustolia::enchantments::mend;
    let r = registry();
    let mut inventory = empty();
    let mut rng = LegacyRandomSource::new(111);
    let mut tool = Item::new("diamond_pickaxe", 1).unwrap();
    tool.set_damage(1).unwrap();
    tool.set_enchantment("mending", 1, r).unwrap();
    inventory[0] = Some(tool.clone());
    inventory[1] = Some(tool.clone());
    tool.set_damage(10000).unwrap();
    inventory[40] = Some(tool.clone());
    let old = inventory.clone();
    let before = rng.state();
    assert!(mend(&mut inventory, 0, 3, r, &mut rng).is_err());
    assert!(mend(&mut inventory, 0, -1, r, &mut rng).is_err());
    assert!(mend(&mut inventory, 9, 1, r, &mut rng).is_err());
    assert_eq!(inventory, old);
    assert_eq!(rng.state(), before);
    let mut book = Item::new("enchanted_book", 1).unwrap();
    book.set_stored_enchantment("mending", 1, r).unwrap();
    inventory[40] = Some(book);
    let result = mend(&mut inventory, 0, 1, r, &mut rng).unwrap();
    assert_eq!(result.remaining, 1);
    assert_eq!(result.changed, [0]);
    assert_eq!(inventory[0].as_ref().unwrap().damage(), 0);
    assert_eq!(inventory[1].as_ref().unwrap().damage(), 1);
    assert_eq!(inventory[0].as_ref().unwrap().enchantment("mending"), 1);
    tool.set_damage(1349).unwrap();
    inventory[40] = Some(tool);
    let result = mend(&mut inventory, 0, 1_000_000_000, r, &mut rng).unwrap();
    assert_eq!(result.remaining, 1_000_000_000 - 674);
    assert_eq!(result.changed, [40]);
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn equipped_enchantments_roundtrip_in_chests_and_distinct_levels_do_not_merge() {
    use rustolia::chunk::{BlockState, CHEST_SLOTS, ChunkData};
    use rustolia::region::ChunkPos;
    let r = registry();
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(0, 0), 4, 1, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(5, 64, 5, BlockState::new("minecraft:chest"))
        .unwrap();
    let mut slots = vec![None; CHEST_SLOTS];
    let mut item = Item::new("diamond_helmet", 1).unwrap();
    item.set_enchantment("protection", 4, r).unwrap();
    item.set_enchantment("respiration", 3, r).unwrap();
    slots[4] = Some(item);
    let mut a = Item::new("stone", 3).unwrap();
    a.set_enchantment("efficiency", 1, r).unwrap();
    let mut b = a.clone();
    b.set_enchantment("efficiency", 2, r).unwrap();
    slots[1] = Some(a.clone());
    slots[2] = Some(b.clone());
    chunk.set_chest(5, 64, 5, &slots, r).unwrap();
    assert_eq!(chunk.chest(5, 64, 5, r).unwrap(), slots);
    let mut menu = Menu::chest(7, 3, slots).unwrap();
    let mut inventory = empty();
    for index in [1, 2] {
        menu.click(
            &mut inventory,
            &Click::new(7, 0, index, 0, Mode::Pickup),
            false,
            r,
        )
        .unwrap();
    }
    assert_eq!(menu.container()[2].as_ref(), Some(&a));
    assert_eq!(menu.cursor(), Some(&b));
}
