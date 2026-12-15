use rustolia::enchanting::{Enchanting, VANILLA_ENCHANTING};
use rustolia::experience::Experience;
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::player_data::Item;
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::{Arc, OnceLock};

fn tables() -> (&'static RegistrySnapshot, Arc<Enchanting>) {
    static TABLES: OnceLock<(RegistrySnapshot, Arc<Enchanting>)> = OnceLock::new();
    let (r, t) = TABLES.get_or_init(|| {
        let r = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let t = Arc::new(Enchanting::load(VANILLA_ENCHANTING, &r).unwrap());
        (r, t)
    });
    (r, t.clone())
}
fn stack(name: &str, count: u8) -> Option<Item> {
    Some(Item::new(name, count).unwrap())
}
fn click(menu: &mut Menu, inventory: &mut Inventory, slot: i16, input: ContainerInput) {
    let req = Click::new(menu.id(), menu.state_id().into(), slot, 0, input);
    let result = menu.click(inventory, &req, false, tables().0).unwrap();
    assert!(!result.ignored && result.dropped.is_empty());
}
fn table() -> (Menu, Inventory, Experience) {
    let (_, t) = tables();
    let mut menu = Menu::enchanting(21, t, 8921, 15).unwrap();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = stack("book", 4);
    inventory[1] = stack("lapis_lazuli", 3);
    let xp = Experience {
        level: 30,
        progress: 0.5,
        total: 1024,
        score: 12,
        seed: 8921,
    };
    click(&mut menu, &mut inventory, 29, ContainerInput::QuickMove);
    (menu, inventory, xp)
}

#[test]
fn button_codec_requires_one_complete_container_and_button() {
    assert_eq!(menu::decode_button(&[2, 1]).unwrap(), (2, 1));
    assert_eq!(menu::decode_button(&[128, 1, 129, 1]).unwrap(), (128, 129));
    for malformed in [
        &[][..],
        &[1],
        &[0, 0, 1],
        &[128, 2, 1],
        &[5, 128],
        &[1, 255, 255, 255, 255, 255, 1],
    ] {
        assert!(menu::decode_button(malformed).is_err());
    }
    assert_eq!(Menu::inventory().enchanting_data(), None);
    assert!(Menu::inventory().enchanting_data_packet(0, 1).is_err());
}

#[test]
#[ignore = "requires vanilla registry and enchanting snapshots"]
fn table_slots_enforce_single_input_and_lapis_and_return_everything_on_close() {
    let (r, t) = tables();
    assert_eq!(t.menu_id(), menu::ENCHANTMENT);
    assert_eq!(t.item_count(), 77);
    assert_eq!(t.rule_count(), 36);
    assert!(Menu::enchanting(0, t, 1, 1).is_err());
    let (mut menu, mut inventory, _) = table();
    assert!(menu.is_enchanting() && !menu.is_workbench());
    assert_eq!(menu.slot_count(), 38);
    assert_eq!(menu.player_index(29), Some(0));
    assert_eq!(menu.container()[0], stack("book", 1));
    assert_eq!(inventory[0], stack("book", 3));
    assert_eq!(menu.enchanting_data().unwrap()[2], 30);
    click(&mut menu, &mut inventory, 29, ContainerInput::Pickup);
    click(&mut menu, &mut inventory, 1, ContainerInput::Pickup);
    assert_eq!(menu.cursor(), stack("book", 3).as_ref());
    assert!(menu.container()[1].is_none());
    click(&mut menu, &mut inventory, 29, ContainerInput::Pickup);
    click(&mut menu, &mut inventory, 30, ContainerInput::QuickMove);
    assert_eq!(menu.container()[1], stack("lapis_lazuli", 3));
    assert!(menu.set_container_slot(0, None).is_err());
    assert!(menu.enchanting_data_packet(10, 0).is_err());
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
    assert_eq!(inventory[0], stack("book", 4));
    assert_eq!(inventory[1], stack("lapis_lazuli", 3));
    assert_eq!(menu.container(), [None, None]);
    assert_eq!(
        menu.enchanting_data().unwrap(),
        [0, 0, 0, 8921, -1, -1, -1, -1, -1, -1]
    );
    let (mut menu, mut inventory, _) = table();
    click(&mut menu, &mut inventory, 30, ContainerInput::QuickMove);
    inventory[..36].fill(stack("stone", 64));
    assert_eq!(
        menu.close(&mut inventory, r).unwrap(),
        [
            Item::new("book", 1).unwrap(),
            Item::new("lapis_lazuli", 3).unwrap()
        ]
    );
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
}

#[test]
#[ignore = "requires vanilla registry and enchanting snapshots"]
fn failed_offers_do_not_spend_and_a_successful_click_cannot_be_replayed() {
    let (r, t) = tables();
    let (mut menu, mut inventory, mut xp) = table();
    let mut random = LegacyRandomSource::new(727);
    let before = random.state();
    let initial = xp;
    assert!(!menu.enchant(2, &mut xp, false, r, &mut random).unwrap());
    assert_eq!(xp, initial);
    click(&mut menu, &mut inventory, 30, ContainerInput::QuickMove);
    let slots = menu.container().to_vec();
    let data = menu.enchanting_data();
    for (button, level, seed) in [
        (2, 29, 8921),
        (2, 30, 8920),
        (3, 40, 8921),
        (u32::MAX, 40, 8921),
    ] {
        let mut invalid = Experience { level, seed, ..xp };
        let previous = invalid;
        assert!(
            !menu
                .enchant(button, &mut invalid, false, r, &mut random)
                .unwrap()
        );
        assert_eq!(previous, invalid);
        assert_eq!(slots, menu.container());
        assert_eq!(data, menu.enchanting_data());
        assert_eq!(before, random.state());
    }
    let offers = t
        .offers(slots[0].as_ref().unwrap(), xp.seed, 15, r)
        .unwrap();
    assert!(menu.enchant(2, &mut xp, false, r, &mut random).unwrap());
    assert_eq!(xp.level, 27);
    assert_eq!(xp.total, initial.total);
    assert_eq!(xp.progress, initial.progress);
    assert_ne!(xp.seed, initial.seed);
    assert!(menu.container()[1].is_none());
    let result = menu.container()[0].as_ref().unwrap();
    assert_eq!(result.id, "minecraft:enchanted_book");
    for choice in &offers[2].enchantments {
        let key = r.name("minecraft:enchantment", choice.id).unwrap();
        assert_eq!(result.stored_enchantment(key), choice.level);
        assert_eq!(result.enchantment(key), 0);
    }
    let after = random.state();
    assert!(!menu.enchant(2, &mut xp, true, r, &mut random).unwrap());
    assert_eq!(after, random.state());
}

#[test]
#[ignore = "requires vanilla registry and enchanting snapshots"]
fn creative_rerolls_seed_and_bookcase_changes_recompute_on_slot_change() {
    let (r, _) = tables();
    let (mut menu, mut inventory, mut xp) = table();
    let old = menu.enchanting_data().unwrap();
    menu.set_bookshelves(0);
    assert_eq!(old, menu.enchanting_data().unwrap());
    click(&mut menu, &mut inventory, 30, ContainerInput::QuickMove);
    assert_ne!(old, menu.enchanting_data().unwrap());
    menu.set_bookshelves(32);
    click(&mut menu, &mut inventory, 1, ContainerInput::QuickMove);
    assert_eq!(old, menu.enchanting_data().unwrap());
    assert!(menu.container()[1].is_none());
    xp.level = 1;
    let mut random = LegacyRandomSource::new(92);
    let next = random.clone().next_int();
    assert!(menu.enchant(2, &mut xp, true, r, &mut random).unwrap());
    assert_eq!((xp.level, xp.total, xp.progress, xp.seed), (0, 0, 0., next));
    assert_eq!(menu.enchanting_data().unwrap()[3], next);
}

#[test]
#[ignore = "requires vanilla registry and enchanting snapshots"]
fn ordinary_tools_keep_damage_and_existing_enchantments_disable_new_offers() {
    let (r, t) = tables();
    let mut item = Item::new("iron_pickaxe", 1).unwrap();
    item.set_damage(89).unwrap();
    let mut menu = Menu::enchanting(42, t.clone(), i32::MAX, 15).unwrap();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(item);
    click(&mut menu, &mut inventory, 29, ContainerInput::QuickMove);
    let mut xp = Experience {
        level: 38,
        seed: i32::MAX,
        ..Default::default()
    };
    assert!(
        menu.enchant(2, &mut xp, true, r, &mut LegacyRandomSource::new(123))
            .unwrap()
    );
    let result = menu.container()[0].as_ref().unwrap();
    assert_eq!(result.damage(), 89);
    assert!(result.components().get("minecraft:enchantments").is_some());
    for item in [result.clone(), Item::new("stone", 1).unwrap()] {
        let offers = t.offers(&item, 512, 15, r).unwrap();
        assert!(
            offers
                .iter()
                .all(|o| o.cost == 0 && o.enchantments.is_empty() && o.clue.is_none())
        );
    }
}

#[test]
#[ignore = "requires vanilla registry and enchanting snapshots"]
fn snapshot_validation_rejects_bad_ids_duplicates_and_unbounded_selection() {
    use serde_json::json;
    let (r, _) = tables();
    let bytes = std::fs::read(VANILLA_ENCHANTING).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for (key, value) in [
        ("/format", json!(9)),
        ("/menu_id", json!(2)),
        ("/data_version", json!(1)),
        ("/items/0/value", json!(0)),
        ("/rules/0/name", json!("plugin:other")),
        ("/rules/0/weight", json!(-1)),
        ("/rules/0/conflicts", json!([])),
        ("/rules/0/primary", json!([99999])),
        ("/rules/0/costs", json!([])),
        ("/full", json!([0])),
        ("/transmitters", json!([1, 1])),
        ("/providers", json!([9999999])),
    ] {
        let mut modified = data.clone();
        *modified.pointer_mut(key).unwrap() = value;
        assert!(
            Enchanting::from_bytes(&serde_json::to_vec(&modified).unwrap(), r).is_err(),
            "{key}"
        );
    }
    assert!(Enchanting::from_bytes(&bytes[..bytes.len() / 2], r).is_err());
}

#[test]
fn table_entities_preserve_custom_data_and_reject_ambiguous_positions() {
    use rustolia::chunk::{BlockState, ChunkData};
    use rustolia::nbt::Tag;
    use rustolia::region::ChunkPos;
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), 4, 1, &[], "minecraft:plains").unwrap();
    assert!(chunk.set_enchanting_table(-17, 65, 33).is_err());
    chunk
        .set_block(-17, 65, 33, BlockState::new("minecraft:enchanting_table"))
        .unwrap();
    assert!(chunk.set_enchanting_table(-17, 65, 33).unwrap());
    assert!(!chunk.set_enchanting_table(-17, 65, 33).unwrap());
    let plain = chunk.enchanting_table(-17, 65, 33).unwrap().clone();
    assert!(plain.get("Items").is_none());
    for (field, value, readable) in [
        ("CustomName", Tag::String("Arcana".into()), true),
        ("plugin:test", Tag::Int(3), true),
        ("keepPacked", Tag::Byte(1), false),
        ("id", Tag::String("minecraft:chest".into()), false),
    ] {
        let mut fields = plain.clone();
        fields.insert(field, value);
        let mut raw = chunk.clone().into_nbt();
        raw.insert(
            "block_entities",
            Tag::List(vec![Tag::Compound(fields.clone())]),
        );
        let mut modified = ChunkData::from_nbt(raw.clone()).unwrap();
        assert_eq!(modified.enchanting_table(-17, 65, 33).is_ok(), readable);
        if readable {
            assert!(!modified.set_enchanting_table(-17, 65, 33).unwrap());
        } else {
            assert!(modified.set_enchanting_table(-17, 65, 33).is_err());
        }
        assert!(modified.remove_enchanting_table(-17, 65, 33).is_err());
        assert_eq!(modified.into_nbt(), raw);
    }
    let mut raw = chunk.clone().into_nbt();
    raw.insert("block_entities", Tag::List(vec![Tag::Compound(plain); 2]));
    let mut duplicate = ChunkData::from_nbt(raw).unwrap();
    assert!(duplicate.enchanting_table(-17, 65, 33).is_err());
    assert!(duplicate.remove_enchanting_table(-17, 65, 33).is_err());
    chunk.remove_enchanting_table(-17, 65, 33).unwrap();
    assert!(chunk.block_entities().unwrap().is_empty());
}
