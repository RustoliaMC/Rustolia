use rustolia::consumption::{Consumables, Hand, UseTick};
use rustolia::crafting::{RecipeBook, VANILLA_RECIPES};
use rustolia::effects::{ActiveEffects, Event};
use rustolia::menu::Inventory;
use rustolia::nbt::Tag;
use rustolia::player_data::{Item, Vitals};
use rustolia::random::LegacyRandomSource;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

#[path = "crafting/components.rs"]
mod crafting;
#[path = "crafting/placement.rs"]
mod placement;
#[path = "crafting/unlocks.rs"]
mod unlocks;
use crafting::{bytes, components, item, saved, saved_item};

fn stew(row: &Value, item: &Item, registry: &RegistrySnapshot, food: &Consumables) {
    const ENTITY: i32 = 16777;
    let mut held = Some(item.clone());
    let mut token = food.start(Hand::Main, item, 10, false).unwrap();
    let kind = token.veto_removal().unwrap();
    assert_eq!(
        kind.remove_packet(ENTITY, registry).unwrap(),
        bytes(&row["remove"])
    );
    for _ in 1..32 {
        assert!(matches!(token.tick(held.as_ref()), UseTick::Using { .. }));
    }
    assert_eq!(token.tick(held.as_ref()), UseTick::Complete);
    let mut consumed = token.finish(&mut held, false).unwrap();
    assert_eq!(held, Some(saved_item(&row["held"])));
    let mut state = Vitals {
        food: 10,
        saturation: 0.,
        ..Default::default()
    };
    let mut active = ActiveEffects::default();
    assert_eq!(
        consumed.before_food(&mut active).unwrap(),
        [Event::Added(kind)]
    );
    assert_eq!(state.food, row["food_at_effect"]);
    state.eat(consumed.nutrition, consumed.saturation);
    assert!(
        consumed
            .apply_effects(&mut active, &mut LegacyRandomSource::new(777))
            .unwrap()
            .is_empty()
    );
    let instance = active.get(kind).unwrap();
    assert_eq!(
        instance.packet(ENTITY, registry, true).unwrap(),
        bytes(&row["update"])
    );
    assert_eq!(Tag::Compound(instance.to_nbt()), saved(&row["active"]));
    assert_eq!(active.mobility_restricted(), row["mobility_restricted"]);
    assert_eq!(
        active.weakness_modifier(),
        row["attack_damage"].as_f64().unwrap()
    );
    let mut pulses = Vec::new();
    for remaining in (1..=instance.current().duration).rev() {
        for event in active.tick(0) {
            match event {
                Event::Removed(removed) => {
                    assert_eq!((remaining, removed), (1, kind));
                    continue;
                }
                Event::Saturation(amp) => {
                    let gain = i32::from(amp) + 1;
                    state.eat(gain, 2. * gain as f32);
                }
                Event::Regenerate | Event::Poison | Event::Wither => (),
                _ => panic!("unexpected stew event {event:?}"),
            }
            pulses.push(remaining);
        }
    }
    assert!(active.is_empty());
    assert!(!active.mobility_restricted());
    assert_eq!(active.weakness_modifier(), 0.);
    assert_eq!(
        pulses,
        serde_json::from_value::<Vec<i32>>(row["pulses"].clone()).unwrap()
    );
    assert_eq!(state.food, row["food"]);
    assert_eq!(state.saturation, row["saturation"].as_f64().unwrap() as f32);
}

fn renamed_stone(dir: &Path, registry: &RegistrySnapshot) {
    // Only this predicate (stack.is(Items.STONE)) is equivalent to a
    // regular stone choice. Keep the synthetic recipe out of vanilla data.
    let path = dir.join("renamed-stone-book.json");
    let snapshot = json!({
        "format": 1,
        "protocol": registry.protocol_version(),
        "data_version": registry.data_version(),
        "item_tags": {},
        "recipes": [{
            "recipe": "minecraft:renamed_stone_fixture",
            "type": "minecraft:crafting_shapeless",
            "ingredients": ["minecraft:stone", "minecraft:stone"],
            "result": {"id": "minecraft:diamond"}
        }]
    });
    fs::write(&path, snapshot.to_string()).unwrap();
    let book = RecipeBook::load(path, registry).unwrap();
    let rows: [Value; 3] =
        serde_json::from_slice(&fs::read(dir.join("renamed-stone.json")).unwrap()).unwrap();
    let stone = |name| {
        let mut item = Item::new("stone", 1).unwrap();
        item.set_custom_name(name).unwrap();
        item
    };
    // Pin both the upstream JUnit expectation and the independently
    // observed Canvas behavior, including the disagreement in row two.
    let cases = [
        (stone(Some("Fancy")), stone(None), true, true),
        (stone(Some("Fancy")), stone(Some("Fancy2")), false, true),
        (stone(None), Item::new("dirt", 1).unwrap(), false, false),
    ];
    for (row, (first, second, junit, canvas)) in rows.into_iter().zip(cases) {
        let inputs = [saved_item(&row["first"]), saved_item(&row["second"])];
        assert_eq!(inputs, [first, second]);
        assert_eq!(row["junit_expected"], junit);
        assert_eq!(row["canvas_matches"], canvas);
        let [a, b] = inputs;
        let mut grid = [Some(a), Some(b), None, None];
        let before = grid.clone();
        let mut inventory = std::array::from_fn(|_| None);
        let preview = book.resolve(&grid, registry).unwrap();
        assert_eq!(preview.is_some(), canvas);
        assert_eq!(
            book.take(&mut grid, &mut inventory, 0, registry).unwrap(),
            preview
        );
        if let Some(craft) = preview {
            assert_eq!(craft.result, Item::new("diamond", 1).unwrap());
            assert!(grid.iter().all(Option::is_none));
        } else {
            assert_eq!(grid, before);
        }
        assert!(inventory.iter().all(Option::is_none));
    }
}

fn display_packets(dir: &Path, book: &RecipeBook) {
    use rustolia::crafting::{
        PLACE_GHOST_RECIPE, RECIPE_BOOK_ADD, RECIPE_BOOK_REMOVE, book_add, book_remove,
    };
    let trace: Value =
        serde_json::from_slice(&fs::read(dir.join("displays.json")).unwrap()).unwrap();
    let rows = trace["entries"].as_array().unwrap();
    assert_eq!(rows.len(), 1249);
    assert_eq!(rows.len(), book.displays().len());
    assert_eq!(book.displays_for("minecraft:map_cloning").len(), 8);
    assert!(book.displays_for("minecraft:book_cloning").is_empty());
    let packet = |id: u32, body: Vec<u8>, java: &Value, name: &str| {
        let java = bytes(java);
        assert_eq!(u32::from(java[0]), id, "{name}");
        assert_eq!(body, &java[1..], "{name}");
    };
    let mut initial = Vec::new();
    let mut remove = Vec::new();
    for (row, display) in rows.iter().zip(book.displays()) {
        assert_eq!(row["recipe"], display.recipe);
        assert_eq!(row["id"], display.id);
        assert_eq!(book.display(display.id).unwrap().recipe, display.recipe);
        packet(
            RECIPE_BOOK_ADD,
            book_add(&[(display, true)], false),
            &row["add"],
            &display.recipe,
        );
        packet(
            PLACE_GHOST_RECIPE,
            display.ghost(7),
            &row["ghost"],
            &display.recipe,
        );
        initial.push((display, display.id.is_multiple_of(2)));
        remove.push(display);
    }
    packet(
        RECIPE_BOOK_ADD,
        book_add(&initial, true),
        &trace["initial"],
        "initial",
    );
    packet(
        RECIPE_BOOK_REMOVE,
        book_remove(&remove),
        &trace["remove"],
        "remove",
    );
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_ordered_recipe_manager_assembly_and_remainders() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("trace.jsonl");
    crafting::trace(
        &trace,
        "parity/crafting/trace.gradle",
        ":canvas-server:rustoliaCraftingDump",
        "rustoliaCraftingTrace",
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    renamed_stone(dir.path(), &registry);
    let food = Consumables::load(dir.path().join("consumption.json"), &registry).unwrap();
    let book = RecipeBook::load(VANILLA_RECIPES, &registry).unwrap();
    display_packets(dir.path(), &book);
    placement::check(dir.path(), &book, &registry);
    unlocks::check(dir.path(), &registry, book.unlocks(), 1242);
    let mut matched = HashSet::new();
    let mut compared = 0;
    let mut stews = 0;
    let mut banners = 0;
    let mut shields = 0;
    let mut potions = HashSet::new();
    for line in fs::read_to_string(trace).unwrap().lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let mut grid: Vec<_> = row["grid"].as_array().unwrap().iter().map(item).collect();
        let preview = book
            .resolve(&grid, &registry)
            .unwrap_or_else(|e| panic!("{line} {e}"));
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        let before = grid.clone();
        let actual = book.take(&mut grid, &mut inventory, 0, &registry).unwrap();
        assert_eq!(actual, preview, "{line}");
        assert!(inventory.iter().all(Option::is_none));
        compared += 1;
        let unsupported = row["result"]["components"]
            .as_object()
            .is_some_and(|patch| {
                patch.keys().any(|name| {
                    !matches!(
                        name.as_str(),
                        "minecraft:damage"
                            | "minecraft:banner_patterns"
                            | "minecraft:base_color"
                            | "minecraft:dyed_color"
                            | "minecraft:written_book_content"
                            | "minecraft:firework_explosion"
                            | "minecraft:fireworks"
                            | "minecraft:repair_cost"
                            | "minecraft:pot_decorations"
                            | "minecraft:suspicious_stew_effects"
                            | "minecraft:potion_contents"
                    )
                })
            });
        if row["recipe"].is_null() || unsupported {
            assert!(actual.is_none(), "{line}");
            assert_eq!(grid, before);
        } else {
            let craft = actual.unwrap_or_else(|| panic!("missing result for {line}"));
            assert_eq!(craft.recipe, row["recipe"].as_str().unwrap(), "{line}");
            if craft.result.id == "minecraft:suspicious_stew" {
                components(&row, &craft.result, &registry);
                stew(&row, &craft.result, &registry, &food);
                stews += 1;
            } else if craft.result.id == "minecraft:tipped_arrow" {
                components(&row, &craft.result, &registry);
                potions.insert(craft.result.potion());
            } else if craft.recipe.ends_with("_banner_duplicate") {
                components(&row, &craft.result, &registry);
                banners += 1;
            } else if craft.recipe == "minecraft:shield_decoration" {
                components(&row, &craft.result, &registry);
                shields += 1;
            } else if matches!(
                craft.result.id.as_str(),
                "minecraft:decorated_pot"
                    | "minecraft:written_book"
                    | "minecraft:firework_star"
                    | "minecraft:firework_rocket"
            ) || craft
                .result
                .components()
                .get("minecraft:dyed_color")
                .is_some()
            {
                components(&row, &craft.result, &registry);
            }
            assert_eq!(Some(craft.result), item(&row["result"]), "{line}");
            let remaining: Vec<_> = row["remaining"]
                .as_array()
                .unwrap()
                .iter()
                .map(item)
                .collect();
            assert_eq!(craft.remainders, remaining, "{line}");
            assert_eq!(grid, remaining, "{line}");
            assert!(craft.dropped.is_empty());
            matched.insert(craft.recipe);
        }
    }
    assert_eq!(stews, 52);
    assert_eq!(banners, 16);
    assert_eq!(shields, 3);
    assert_eq!(potions.len(), 47); // 46 registered potions and empty contents
    assert_eq!(compared, 3114);
    assert_eq!((book.len(), book.unavailable().len()), (1266, 0));
    // Java's earlier dynamic recipes win over both plain alternatives.
    assert!(
        matched.contains("minecraft:decorated_pot")
            && matched.contains("minecraft:firework_rocket")
    );
    assert!(
        !matched.contains("minecraft:decorated_pot_simple")
            && !matched.contains("minecraft:firework_rocket_simple")
    );
    // Map extension additionally requires a saved map. The map replay
    // checks its preview and post-processing with a live world index.
    assert_eq!(matched.len() + 3, book.len());
}
