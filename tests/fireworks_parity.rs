use rustolia::crafting::{RecipeBook, VANILLA_RECIPES};
use rustolia::menu::Inventory;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde_json::Value;
use std::fs;

#[path = "crafting/components.rs"]
mod crafting;
use crafting::{components, item};

#[test]
#[ignore = "requires vanilla registry and recipe snapshots, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_firework_stars_fades_rockets_and_stack_predictions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fireworks.jsonl");
    crafting::trace(
        &path,
        "parity/crafting/fireworks.gradle",
        ":canvas-server:rustoliaFireworkTrace",
        "rustoliaTrace",
    );
    let registry = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let book = RecipeBook::load(VANILLA_RECIPES, registry).unwrap();
    // NBT compounds can reorder keys. Use the live patch order for a star
    // with multiple components, checking it agrees with the saved stack.
    let ingredient = |value: &Value| {
        let saved = item(value)?;
        if saved.components().len() > 1 {
            return Some(crafting::creative(value, &saved, registry));
        }
        Some(saved)
    };
    let (mut stars, mut fades, mut rockets, mut rejected) = (0, 0, 0, 0);
    for line in fs::read_to_string(path).unwrap().lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let mut grid: Vec<_> = row["grid"]
            .as_array()
            .unwrap()
            .iter()
            .map(ingredient)
            .collect();
        let mut expected = grid.clone();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        let preview = book.resolve(&grid, registry).unwrap();
        let actual = book.take(&mut grid, &mut inventory, 0, registry).unwrap();
        assert_eq!(actual, preview, "{line}");
        assert!(inventory.iter().all(Option::is_none), "{line}");
        let Some(recipe) = row["recipe"].as_str() else {
            assert!(actual.is_none(), "{line}");
            assert_eq!(grid, expected, "{line}");
            rejected += 1;
            continue;
        };
        let craft = actual.unwrap_or_else(|| panic!("missing recipe for {line}"));
        assert_eq!(craft.recipe, recipe, "{line}");
        assert_eq!(craft.result, item(&row["result"]).unwrap(), "{line}");
        components(&row, &craft.result, registry);
        let remaining: Vec<_> = row["remaining"]
            .as_array()
            .unwrap()
            .iter()
            .map(item)
            .collect();
        assert_eq!(craft.remainders, remaining, "{line}");
        assert!(remaining.iter().all(Option::is_none) && craft.dropped.is_empty());
        // Stacked ingredients retain their original component patch after a take.
        for slot in &mut expected {
            if let Some(stack) = slot {
                stack.count -= 1;
                if stack.count == 0 {
                    *slot = None;
                }
            }
        }
        assert_eq!(grid, expected, "{line}");
        match recipe {
            "minecraft:firework_star" => stars += 1,
            "minecraft:firework_star_fade" => fades += 1,
            "minecraft:firework_rocket" => rockets += 1,
            _ => panic!("unexpected recipe {recipe}"),
        }
    }
    assert_eq!((stars, fades, rockets, rejected), (62, 65, 32, 20));
}
