use rustolia::consumption::{Consumables, Hand, UseTick, VANILLA_CONSUMABLES};
use rustolia::crafting::{RecipeBook, VANILLA_RECIPES};
use rustolia::effects::{ActiveEffects, Event, Kind};
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::Tag;
use rustolia::player_data::{BannerLayer, Item, PlayerData, PlayerStore};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde_json::json;
use std::fs;
use std::sync::OnceLock;

fn data() -> (&'static RegistrySnapshot, &'static RecipeBook) {
    static DATA: OnceLock<(RegistrySnapshot, RecipeBook)> = OnceLock::new();
    let (registry, book) = DATA.get_or_init(|| {
        let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
        let book = RecipeBook::load(VANILLA_RECIPES, &registry).unwrap();
        (registry, book)
    });
    (registry, book)
}
fn stack(name: &str, n: u8) -> Option<Item> {
    Some(Item::new(name, n).unwrap())
}
fn grid(names: &str) -> Vec<Option<Item>> {
    names
        .split_whitespace()
        .map(|n| if n == "_" { None } else { stack(n, 1) })
        .collect()
}
fn empty() -> Inventory {
    std::array::from_fn(|_| None)
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn trims_outer_space_keeps_holes_and_recognizes_mirrors() {
    let (registry, book) = data();
    for (names, result, count) in [
        ("_ _ _ oak_log", "oak_planks", 4),
        ("_ spruce_planks _ birch_planks", "stick", 4),
        ("_ _ _ _ _ stripped_oak_log _ _ _", "oak_planks", 4),
        (
            "_ cobblestone cobblestone _ stick cobblestone _ stick _",
            "stone_axe",
            1,
        ),
        (
            "cobblestone cobblestone _ cobblestone stick _ _ stick _",
            "stone_axe",
            1,
        ),
        (
            "stripped_oak_log stripped_oak_log stripped_oak_log _ _ _ stripped_oak_log stripped_oak_log stripped_oak_log",
            "oak_shelf",
            6,
        ),
    ] {
        let craft = book
            .resolve(&grid(names), registry)
            .unwrap()
            .unwrap_or_else(|| panic!("{names}"));
        assert_eq!(Some(craft.result), stack(result, count));
    }
    for names in [
        "_ _ _ _",
        "_ oak_planks oak_planks _",
        "_ _ birch_planks _ _ _ _ _ birch_planks",
        "_ cobblestone cobblestone _ stick cobblestone _ stick dirt",
    ] {
        assert_eq!(book.resolve(&grid(names), registry).unwrap(), None);
    }
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn consumption_routes_containers_by_slot_inventory_then_drop() {
    let (registry, book) = data();
    let mut table = grid("milk_bucket milk_bucket milk_bucket sugar egg sugar wheat wheat wheat");
    table[8] = stack("wheat", 2);
    let mut inventory = empty();
    let cake = book
        .take(&mut table, &mut inventory, 4, registry)
        .unwrap()
        .unwrap();
    assert_eq!(Some(cake.result), stack("cake", 1));
    assert_eq!(table, grid("bucket bucket bucket _ _ _ _ _ wheat"));
    assert!(inventory.iter().all(Option::is_none));
    let mut bottles = vec![stack("honey_bottle", 3); 4];
    inventory[4] = stack("glass_bottle", 63);
    inventory[40] = stack("glass_bottle", 63);
    inventory[31] = stack("glass_bottle", 60);
    let first = book
        .take(&mut bottles, &mut inventory, 4, registry)
        .unwrap()
        .unwrap();
    assert_eq!(Some(first.result), stack("honey_block", 1));
    assert!(first.dropped.is_empty());
    assert_eq!(inventory[4], stack("glass_bottle", 64));
    assert_eq!(inventory[40], stack("glass_bottle", 64));
    assert_eq!(inventory[31], stack("glass_bottle", 62));
    assert_eq!(bottles, vec![stack("honey_bottle", 2); 4]);
    inventory.fill(stack("dirt", 64));
    let second = book
        .take(&mut bottles, &mut inventory, 4, registry)
        .unwrap()
        .unwrap();
    assert_eq!(
        second.dropped,
        vec![Item::new("glass_bottle", 1).unwrap(); 4]
    );
    let third = book
        .take(&mut bottles, &mut inventory, 4, registry)
        .unwrap()
        .unwrap();
    assert!(third.dropped.is_empty());
    assert_eq!(bottles, vec![stack("glass_bottle", 1); 4]);
    assert!(
        book.take(&mut bottles, &mut inventory, 4, registry)
            .unwrap()
            .is_none()
    );
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn transmute_repair_and_unsupported_results() {
    let (registry, book) = data();
    let mut tools = grid("diamond_pickaxe _ _ diamond_pickaxe");
    for (tool, damage) in tools.iter_mut().flatten().zip([1540, 1500]) {
        tool.set_damage(damage).unwrap();
    }
    let fixed = book.resolve(&tools, registry).unwrap().unwrap();
    assert_eq!(fixed.result.damage(), 1401);
    for (names, result, n) in [
        ("_ blue_bundle red_dye _", "red_bundle", 1),
        ("map filled_map map map", "filled_map", 4),
        ("paper gunpowder _ _", "firework_rocket", 3),
        ("_ brick _ brick _ brick _ brick _", "decorated_pot", 1),
    ] {
        let craft = book.resolve(&grid(names), registry).unwrap().unwrap();
        assert_eq!(Some(craft.result), stack(result, n));
    }
    for (names, component) in [
        ("leather_boots red_dye _ _", "minecraft:dyed_color"),
        ("gunpowder red_dye _ _", "minecraft:firework_explosion"),
        (
            "firework_star green_dye _ _",
            "minecraft:firework_explosion",
        ),
        ("paper gunpowder gunpowder _", "minecraft:fireworks"),
        (
            "_ brick _ brick _ brick _ angler_pottery_sherd _",
            "minecraft:pot_decorations",
        ),
    ] {
        let craft = book.resolve(&grid(names), registry).unwrap().unwrap();
        assert!(craft.result.components().get(component).is_some());
    }
    for names in [
        "red_dye red_bundle _ _",
        "paper gunpowder gunpowder gunpowder gunpowder _ _ _ _",
        "gunpowder red_dye diamond diamond",
        "bowl red_mushroom brown_mushroom oak_sapling",
    ] {
        let mut inputs = grid(names);
        let original = inputs.clone();
        assert!(
            book.take(&mut inputs, &mut empty(), 0, registry)
                .unwrap()
                .is_none()
        );
        assert_eq!(inputs, original);
    }
    assert!(book.unavailable().is_empty());
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn stacked_banner_duplication_returns_the_patterned_source_and_consumes_only_blanks() {
    let (registry, book) = data();
    let mut source = Item::new("red_banner", 16).unwrap();
    source.set_custom_name(Some("Harbor")).unwrap();
    source.set_repair_cost(4).unwrap();
    let layer = BannerLayer {
        pattern: "minecraft:stripe_bottom".into(),
        color: "cyan".into(),
    };
    source.set_banner_patterns(&vec![layer.clone(); 6]).unwrap();
    let mut copy = source.clone();
    copy.count = 1;
    let mut slots = [None, stack("red_banner", 2), None, Some(source.clone())];
    let mut inventory = empty();
    for blank in [stack("red_banner", 1), None] {
        let craft = book
            .take(&mut slots, &mut inventory, 0, registry)
            .unwrap()
            .unwrap();
        assert_eq!(craft.recipe, "minecraft:red_banner_duplicate");
        assert_eq!(craft.result, copy);
        assert_eq!(craft.remainders, [None, None, None, Some(copy.clone())]);
        assert_eq!(slots, [None, blank, None, Some(source.clone())]);
        assert!(craft.dropped.is_empty() && inventory.iter().all(Option::is_none));
    }
    assert!(book.resolve(&slots, registry).unwrap().is_none());
    source
        .set_banner_patterns(&[BannerLayer {
            pattern: "minecraft:unknown".into(),
            ..layer
        }])
        .unwrap();
    let mut invalid = [Some(source), stack("red_banner", 1), None, None];
    let before = invalid.clone();
    assert!(
        book.take(&mut invalid, &mut inventory, 0, registry)
            .is_err()
    );
    assert_eq!(invalid, before);
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn shield_decoration_consumes_one_banner_and_keeps_the_shield_patch() {
    let (registry, book) = data();
    let mut shield = Item::new("shield", 1).unwrap();
    shield.set_custom_name(Some("Harbor")).unwrap();
    shield.set_damage(13).unwrap();
    shield.set_repair_cost(4).unwrap();
    shield.set_base_color(Some("red")).unwrap();
    let mut banner = Item::new("light_blue_banner", 2).unwrap();
    let layers = [BannerLayer {
        pattern: "minecraft:stripe_bottom".into(),
        color: "cyan".into(),
    }];
    banner.set_banner_patterns(&layers).unwrap();
    banner.set_repair_cost(9).unwrap();
    let mut slots = [Some(shield.clone()), None, None, Some(banner.clone())];
    let mut inventory = empty();
    let craft = book
        .take(&mut slots, &mut inventory, 0, registry)
        .unwrap()
        .unwrap();
    assert_eq!(craft.recipe, "minecraft:shield_decoration");
    shield.set_base_color(Some("light_blue")).unwrap();
    shield.set_banner_patterns(&layers).unwrap();
    assert_eq!(craft.result, shield);
    banner.count = 1;
    assert_eq!(slots, [None, None, None, Some(banner)]);
    assert!(craft.remainders.iter().all(Option::is_none));
    assert!(craft.dropped.is_empty() && inventory.iter().all(Option::is_none));
    slots[0] = Some(craft.result);
    assert!(book.resolve(&slots, registry).unwrap().is_none());
}

#[test]
#[ignore = "requires vanilla registry, crafting and consumption snapshots"]
fn shift_crafted_stews_survive_restart_and_use_is_bound_to_the_flower_effect() {
    let (registry, book) = data();
    let mut menu = Menu::inventory();
    let mut inventory = empty();
    let mut click = |inventory: &mut Inventory, slot, input| {
        let click = Click::new(0, 0, slot, 0, input);
        let changes = menu
            .click_with_recipes(inventory, &click, false, registry, Some(book))
            .unwrap();
        assert!(!changes.ignored && changes.dropped.is_empty());
    };
    for (i, name) in ["bowl", "red_mushroom", "red_mushroom", "allium"]
        .into_iter()
        .enumerate()
    {
        inventory[0] = stack(name, 2);
        click(&mut inventory, 36, ContainerInput::Pickup);
        click(&mut inventory, i as i16 + 1, ContainerInput::Pickup);
    }
    click(&mut inventory, 0, ContainerInput::QuickMove);
    assert!(menu.crafting().iter().all(Option::is_none));
    assert_eq!(inventory[8], inventory[7]);
    let stew = inventory[8].clone().unwrap();
    assert_eq!(stew.id, "minecraft:suspicious_stew");
    assert_eq!(stew.count, 1);
    let poison = book
        .resolve(
            &grid("bowl red_mushroom brown_mushroom lily_of_the_valley"),
            registry,
        )
        .unwrap()
        .unwrap()
        .result;
    assert_ne!(stew, poison);

    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )
    .unwrap();
    let store = PlayerStore::open_disposable(dir.path()).unwrap();
    let mut profile = PlayerData::new_creative("Crafter", [1; 16], Default::default()).unwrap();
    profile.set_stack(8, Some(stew.clone())).unwrap();
    profile.set_stack(40, Some(poison.clone())).unwrap();
    store.save(&profile).unwrap();
    let mut profile = store.load([1; 16]).unwrap().unwrap();
    assert_eq!(profile.inventory(8).unwrap().as_ref(), Some(&stew));
    assert_eq!(profile.offhand.as_ref(), Some(&poison));

    let food = Consumables::load(VANILLA_CONSUMABLES, registry).unwrap();
    let mut use_item = food.start(Hand::Off, &poison, 20, false).unwrap();
    assert_eq!(use_item.tick(Some(&stew)), UseTick::Cancelled);
    assert!(use_item.finish(&mut Some(stew), false).is_none());
    let mut held = profile.offhand.clone();
    let mut use_item = food.start(Hand::Off, &poison, 20, false).unwrap();
    for _ in 0..32 {
        use_item.tick(held.as_ref());
    }
    let mut consumed = use_item.finish(&mut held, false).unwrap();
    assert_eq!(held, stack("bowl", 1));
    let mut effects = ActiveEffects::default();
    assert_eq!(
        consumed.before_food(&mut effects).unwrap(),
        [Event::Added(Kind::Poison)]
    );
    assert_eq!(effects.get(Kind::Poison).unwrap().current().duration, 220);
    profile.set_stack(40, held).unwrap();
    profile.set_active_effects(&effects).unwrap();
    store.save(&profile).unwrap();
    let profile = store.load([1; 16]).unwrap().unwrap();
    assert_eq!(profile.offhand, stack("bowl", 1));
    assert_eq!(profile.active_effects().unwrap(), effects);
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn stew_patch_preserves_multiple_effects_and_rejects_bad_ids_and_truncation() {
    let (registry, _) = data();
    let component = registry
        .id(
            "minecraft:data_component_type",
            "minecraft:suspicious_stew_effects",
        )
        .unwrap() as u8;
    let effect = registry
        .id("minecraft:mob_effect", "minecraft:fire_resistance")
        .unwrap() as u8;
    let bytes = [1, 0, component, 3, 1, effect, 60];
    let original = Item::new("suspicious_stew", 1).unwrap();
    let mut stew = original.clone();
    for len in 0..bytes.len() {
        assert!(menu::read_patch(&bytes[..len], registry, &mut stew).is_err());
        assert_eq!(stew, original);
    }
    for bad in [
        vec![1, 0, component, 3, 1, 127, 60],
        vec![1, 0, component, 3, 1, effect, 0],
    ] {
        assert!(!menu::read_patch(&bad, registry, &mut stew).unwrap());
        assert_eq!(stew, original);
    }
    assert!(!menu::read_patch(&bytes, registry, &mut Item::new("bowl", 1).unwrap()).unwrap());
    let combined = [1, 0, component, 5, 2, effect, 60, effect, 90];
    let mut multi = original.clone();
    assert!(menu::read_patch(&combined, registry, &mut multi).unwrap());
    let Some(Tag::List(effects)) = multi.components().get("minecraft:suspicious_stew_effects")
    else {
        panic!("missing stew effects");
    };
    assert_eq!(effects.len(), 2);
    for (entry, duration) in effects.iter().zip([60, 90]) {
        let Tag::Compound(entry) = entry else {
            panic!("invalid stew effect")
        };
        assert_eq!(
            entry.get("id"),
            Some(&Tag::String("minecraft:fire_resistance".into()))
        );
        assert_eq!(entry.get("duration"), Some(&Tag::Int(duration)));
    }
    assert!(menu::read_patch(&bytes, registry, &mut stew).unwrap());
    let before = stew.clone();
    assert!(menu::read_patch(&bytes, registry, &mut stew).is_err());
    assert_eq!(stew, before);
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn imbue_requires_a_centered_lingering_potion_and_copies_only_potion_contents() {
    let (registry, book) = data();
    let mut table = vec![stack("arrow", 2); 9];
    let mut source = Item::new("lingering_potion", 1).unwrap();
    source.set_potion("long_weakness", registry).unwrap();
    source.set_custom_name(Some("Label")).unwrap();
    table[0] = Some(source);
    assert!(book.resolve(&table, registry).unwrap().is_none());
    table.swap(0, 4);
    let crafted = book
        .take(&mut table, &mut empty(), 0, registry)
        .unwrap()
        .unwrap();
    let mut expected = Item::new("tipped_arrow", 8).unwrap();
    expected.set_potion("long_weakness", registry).unwrap();
    assert_eq!(crafted.result, expected);
    assert_eq!(
        table,
        grid("arrow arrow arrow arrow _ arrow arrow arrow arrow")
    );
}

#[test]
#[ignore = "requires vanilla registry and crafting snapshots"]
fn bad_grids_and_snapshot_versions_fail_without_consumption() {
    let (registry, book) = data();
    assert!(book.resolve(&grid("oak_log"), registry).is_err());
    let mut grid = grid("oak_log _ _ _");
    assert!(book.take(&mut grid, &mut empty(), 9, registry).is_err());
    assert_eq!(grid[0], stack("oak_log", 1));
    grid[0] = stack("oak_log", 65);
    assert!(book.take(&mut grid, &mut empty(), 0, registry).is_err());
    assert_eq!(grid[0], stack("oak_log", 65));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book");
    let valid = json!({"format":1,"protocol":registry.protocol_version(),"data_version":registry.data_version(),"item_tags":{},
        "recipes":[{"type":"minecraft:crafting_shaped","recipe":"minecraft:fixture","key":{"a":"minecraft:oak_log"},"pattern":["a"],"result":{"id":"minecraft:oak_planks","count":4}}]});
    fs::write(&path, valid.to_string()).unwrap();
    assert_eq!(RecipeBook::load(&path, registry).unwrap().len(), 1);
    for (pointer, value) in [
        ("/protocol", json!(1)),
        ("/data_version", json!(1)),
        ("/recipes/0/pattern", json!(["aaaa"])),
        ("/recipes/0/pattern", json!(["ab"])),
        ("/recipes/0/key/a", json!("#minecraft:missing")),
        ("/recipes/0/result/count", json!(65)),
        ("/recipes/0/type", json!("unknown")),
    ] {
        let mut broken = valid.clone();
        *broken.pointer_mut(pointer).unwrap() = value;
        fs::write(&path, broken.to_string()).unwrap();
        assert!(RecipeBook::load(&path, registry).is_err(), "{pointer}");
    }
}
