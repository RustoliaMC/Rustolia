use rustolia::anvil::{Anvils, DENIED, VANILLA_ANVIL, filter_name};
use rustolia::experience::Experience;
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::{self, Compound, Tag};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::{Arc, OnceLock};

fn tables() -> (&'static RegistrySnapshot, Arc<Anvils>) {
    static DATA: OnceLock<(RegistrySnapshot, Arc<Anvils>)> = OnceLock::new();
    let (r, t) = DATA.get_or_init(|| {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let tables = Arc::new(Anvils::load(VANILLA_ANVIL, &registry).unwrap());
        (registry, tables)
    });
    (r, t.clone())
}

fn item(id: &str, count: u8) -> Item {
    Item::new(id, count).unwrap()
}

#[test]
fn rename_packets_filter_chat_characters_and_measure_utf16() {
    assert_eq!(menu::decode_rename(&[0]).unwrap(), "");
    assert_eq!(menu::decode_rename(&[2, b'a', b'b']).unwrap(), "ab");
    for malformed in [&[][..], &[1], &[1, 255], &[0, 0], &[3, 1, 2]] {
        assert!(menu::decode_rename(malformed).is_err());
    }
    assert_eq!(filter_name("a§\nb\t\x7f雪").as_deref(), Some("ab雪"));
    assert!(filter_name(&"🥕".repeat(25)).is_some());
    assert!(filter_name(&"🥕".repeat(26)).is_none());
    let mut tool = item("iron_pickaxe", 1);
    tool.set_custom_name(Some("New")).unwrap();
    assert!(tool.set_custom_name(Some("bad\nname")).is_err());
    assert_eq!(tool.custom_name().as_deref(), Some("New"));
    tool.set_custom_name(None).unwrap();
    assert!(!tool.has_components());
    tool.set_repair_cost(5).unwrap();
    assert!(tool.set_repair_cost(-1).is_err());
    assert_eq!(tool.repair_cost(), 5);
    tool.set_repair_cost(0).unwrap();
    assert!(!tool.has_components());
}

#[test]
#[ignore = "requires vanilla registry and anvil snapshots"]
fn wear_repair_cost_and_name_limits() {
    let (r, t) = tables();
    assert_eq!((t.item_count(), t.rule_count()), (1657, 43));
    let mut tool = item("iron_pickaxe", 1);
    let materials = item("iron_ingot", 6);
    let resolve = |tool: &Item, other: Option<&Item>, name: Option<&str>, creative: bool| {
        t.resolve(tool, other, name, creative, r).unwrap()
    };
    assert_eq!(
        resolve(&tool, Some(&materials), Some("Unneeded"), false).cost,
        DENIED
    );
    tool.set_damage(134).unwrap();
    tool.set_repair_cost(1).unwrap();
    let repair = resolve(&tool, Some(&materials), Some("New"), false);
    assert_eq!((repair.cost, repair.consumed), (5, 3));
    let mut output = repair.result.unwrap();
    assert_eq!((output.damage(), output.repair_cost()), (0, 3));
    assert_eq!(output.custom_name().as_deref(), Some("New"));
    assert_eq!(resolve(&output, None, Some("New"), false).cost, 0);
    output.set_repair_cost(i32::MAX).unwrap();
    let rename = resolve(&output, None, Some("  "), false);
    assert_eq!(rename.cost, 39);
    assert!(rename.result.unwrap().custom_name().is_none());
    output.set_damage(60).unwrap();
    let denied = resolve(&output, Some(&materials), None, false);
    assert_eq!(denied.cost, i32::MAX);
    assert!(denied.result.is_none());
    let creative = resolve(&output, Some(&materials), None, true)
        .result
        .unwrap();
    assert_eq!(creative.repair_cost(), i32::MAX);
    let stack = item("stone", 3);
    assert!(resolve(&stack, None, Some("Stone"), false).result.is_none());
    let mut expensive = item("iron_pickaxe", 1);
    expensive.set_repair_cost(39).unwrap();
    let rename = resolve(
        &expensive,
        Some(&item("iron_pickaxe", 1)),
        Some("Keep other"),
        false,
    );
    assert_eq!((rename.cost, rename.consumed), (39, 0));
}

#[test]
#[ignore = "requires vanilla registry and anvil snapshots"]
fn book_escalation_conflicts_and_survival_restrictions() {
    let (r, t) = tables();
    let mut tool = item("diamond_pickaxe", 1);
    tool.set_enchantment("fortune", 3, r).unwrap();
    tool.set_enchantment("efficiency", 3, r).unwrap();
    let mut book = item("enchanted_book", 1);
    book.set_stored_enchantment("silk_touch", 1, r).unwrap();
    let apply = |a: &Item, b: &Item, creative| t.resolve(a, Some(b), None, creative, r).unwrap();
    assert_eq!(apply(&tool, &book, false).cost, DENIED);
    assert_eq!(apply(&tool, &book, true).cost, DENIED);
    book.set_stored_enchantment("efficiency", 3, r).unwrap();
    let partial = apply(&tool, &book, false);
    assert_eq!((partial.cost, partial.consumed), (5, 1));
    let result = partial.result.unwrap();
    assert_eq!(result.enchantment("efficiency"), 4);
    assert_eq!(result.enchantment("silk_touch"), 0);
    assert_eq!(result.enchantment("fortune"), 3);
    let output = apply(&book, &book, false).result.unwrap();
    assert_eq!(output.stored_enchantment("efficiency"), 4);
    assert_eq!(output.enchantment("efficiency"), 0);
    let stack = item("stone", 32);
    assert_eq!(apply(&stack, &book, false).cost, DENIED);
    let special = apply(&stack, &book, true);
    assert_eq!(special.cost, 40);
    assert_eq!(special.result.unwrap().enchantment("silk_touch"), 1);
}

fn staged() -> (Menu, Inventory, Experience) {
    let (r, t) = tables();
    let mut menu = Menu::anvil(23, t).unwrap();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(item("stone", 8));
    let click = Click::new(23, 0, 30, 0, ContainerInput::QuickMove);
    menu.click(&mut inventory, &click, false, r).unwrap();
    assert!(menu.rename("Named", false, r).unwrap());
    assert!(!menu.rename("Named", false, r).unwrap());
    assert!(!menu.rename(&"n".repeat(51), false, r).unwrap());
    let xp = Experience {
        level: 4,
        progress: 0.5,
        total: 40,
        seed: 9,
        score: 3,
    };
    (menu, inventory, xp)
}

#[test]
#[ignore = "requires vanilla registry and anvil snapshots"]
fn take_requires_xp_and_full_capacity_and_cannot_be_replayed() {
    let (r, t) = tables();
    assert!(Menu::anvil(0, t).is_err());
    let (mut menu, mut inventory, mut xp) = staged();
    assert!(!menu.is_workbench() && menu.is_anvil());
    assert_eq!(menu.slot_count(), 39);
    assert!(menu.set_container_slot(2, None).is_err());
    let take = Click::new(23, -1, 2, 0, ContainerInput::QuickMove);
    assert!(
        !menu
            .click(&mut inventory, &take, false, r)
            .unwrap()
            .anvil_taken
    );
    let mut poor = Experience::default();
    assert!(
        !menu
            .click_anvil(&mut inventory, &take, false, r, &mut poor)
            .unwrap()
            .anvil_taken
    );
    let original = menu.container().to_vec();
    inventory[..36].fill(Some(item("dirt", 64)));
    let mut almost_full = original[2].clone().unwrap();
    almost_full.count = 62;
    inventory[8] = Some(almost_full);
    let before = inventory.clone();
    assert!(
        !menu
            .click_anvil(&mut inventory, &take, false, r, &mut xp)
            .unwrap()
            .anvil_taken
    );
    assert_eq!(before, inventory);
    assert_eq!(original, menu.container());
    assert_eq!(xp.level, 4);
    inventory[7] = None;
    assert!(
        menu.click_anvil(&mut inventory, &take, false, r, &mut xp)
            .unwrap()
            .anvil_taken
    );
    assert_eq!(inventory[8].as_ref().unwrap().count, 64);
    assert_eq!(inventory[7].as_ref().unwrap().count, 6);
    assert_eq!((xp.level, xp.total, xp.seed), (3, 40, 9));
    assert!(menu.container().iter().all(Option::is_none));
    assert!(
        !menu
            .click_anvil(&mut inventory, &take, false, r, &mut xp)
            .unwrap()
            .anvil_taken
    );
    assert_eq!(xp.level, 3);
}

#[test]
#[ignore = "requires vanilla registry and anvil snapshots"]
fn close_and_collect_never_return_an_unpaid_preview() {
    let (r, _) = tables();
    let (mut menu, mut inventory, mut xp) = staged();
    let mut same = menu.container()[2].clone().unwrap();
    same.count = 3;
    inventory[1] = Some(same);
    for (slot, mode) in [
        (31, ContainerInput::Pickup),
        (32, ContainerInput::PickupAll),
    ] {
        let action = Click::new(23, 0, slot, 0, mode);
        menu.click_anvil(&mut inventory, &action, false, r, &mut xp)
            .unwrap();
    }
    assert_eq!(menu.cursor().unwrap().count, 3);
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
    let all: Vec<_> = inventory.iter().flatten().collect();
    assert_eq!(all.len(), 2);
    assert_eq!(all.iter().map(|i| i.count).sum::<u8>(), 11);
    assert_eq!(xp.level, 4);
    assert!(menu.container().iter().all(Option::is_none));
    assert!(menu.close(&mut inventory, r).unwrap().is_empty());
}

#[test]
#[ignore = "requires vanilla registry and anvil snapshots"]
fn rich_and_malformed_name_components_are_rejected_atomically() {
    let (r, _) = tables();
    let id = r
        .id("minecraft:data_component_type", "minecraft:custom_name")
        .unwrap() as u8;
    let mut source = item("stone", 2);
    let original = source.clone();
    let mut rich = Compound::new();
    rich.insert("text", Tag::String("bold".into()));
    rich.insert("bold", Tag::Byte(1));
    for tag in [
        Tag::Compound(rich),
        Tag::String("x".repeat(51).into()),
        Tag::String("§".into()),
        Tag::String(nbt::NbtString::from_utf16(&[0xd800])),
    ] {
        let encoded = nbt::write_network(&tag).unwrap();
        let mut bytes = vec![1, 0, id, encoded.len() as u8];
        bytes.extend(encoded);
        assert!(!menu::read_patch(&bytes, r, &mut source).unwrap());
        assert_eq!(source, original);
    }
}

#[test]
#[ignore = "requires vanilla registry and anvil snapshots"]
fn malformed_snapshots_cannot_redefine_rule_and_item_identities() {
    use serde_json::json;
    let (r, _) = tables();
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(VANILLA_ANVIL).unwrap()).unwrap();
    for (path, value) in [
        ("/format", json!(2)),
        ("/menu_id", json!(3)),
        ("/items/0/name", json!("missing:unknown")),
        ("/rules/0/fee", json!(-1)),
        ("/rules/0/max", json!(0)),
        ("/rules/0/conflicts", json!(["x"])),
        (
            "/items/0/materials",
            json!(["minecraft:stone", "minecraft:stone"]),
        ),
        (
            "/items/0/accepts",
            json!(["minecraft:fortune", "minecraft:fortune"]),
        ),
    ] {
        let mut changed = data.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(
            Anvils::from_bytes(&serde_json::to_vec(&changed).unwrap(), r).is_err(),
            "{path}"
        );
    }
    assert!(Anvils::from_bytes(&vec![b' '; 1024 * 1024 + 1], r).is_err());
}
