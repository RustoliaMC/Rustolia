use rustolia::books::{WRITABLE, WRITTEN};
use rustolia::crafting::{RecipeBook, VANILLA_RECIPES};
use rustolia::menu::{Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::Tag;
use rustolia::player_data::{Item, PlayerData};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde_json::Value;
use std::fs;

#[path = "crafting/components.rs"]
mod crafting;
use crafting::{bytes, components, creative, item, saved, trace};

// Offhand equipment uses the same unslotted ItemStack codec as the fixture.
fn check_save(stack: &Item, encoded: &Value) {
    let mut player = PlayerData::new_creative("Crafter", [1; 16], Default::default()).unwrap();
    player.set_stack(40, Some(stack.clone())).unwrap();
    let root = player.into_nbt();
    let Some(Tag::Compound(equipment)) = root.get("equipment") else {
        panic!("missing equipment")
    };
    assert_eq!(equipment.get("offhand"), Some(&saved(encoded)));
    let loaded = PlayerData::from_nbt(root, [1; 16]).unwrap();
    assert_eq!(loaded.offhand.as_ref(), Some(stack));
}

// Populate each grid slot from the server's hotbar. The result is a preview
// until a click pays for it and restores the written source in place.
fn menu_take(
    inputs: &[Option<Item>],
    expected: &[Option<Item>],
    result: Option<&Item>,
    recipes: &RecipeBook,
    registry: &RegistrySnapshot,
) {
    let mut menu = match inputs.len() {
        4 => Menu::inventory(),
        9 => Menu::workbench(1).unwrap(),
        _ => panic!("invalid crafting grid"),
    };
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    inventory[..inputs.len()].clone_from_slice(inputs);
    for (i, slot) in inputs.iter().enumerate() {
        if slot.is_some() {
            let swap = Click::new(menu.id(), 0, i as i16 + 1, i as i8, ContainerInput::Swap);
            let changes = menu
                .click_with_recipes(&mut inventory, &swap, false, registry, Some(recipes))
                .unwrap();
            assert!(!changes.ignored && changes.dropped.is_empty());
        }
    }
    assert_eq!(menu.crafting(), inputs);
    assert_eq!(menu.slot(0, &inventory).unwrap().as_ref(), result);
    let take = Click::new(menu.id(), 0, 0, 0, ContainerInput::Pickup);
    let changes = menu
        .click_with_recipes(&mut inventory, &take, false, registry, Some(recipes))
        .unwrap();
    assert!(!changes.ignored && changes.dropped.is_empty());
    assert_eq!(menu.cursor(), result);
    assert_eq!(menu.crafting(), expected);
    assert!(menu.slot(0, &inventory).unwrap().is_none());
    assert!(inventory.iter().all(Option::is_none));
}

#[test]
#[ignore = "requires vanilla registry and recipe snapshots, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_book_cloning_grids_saves_and_stack_predictions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("books.jsonl");
    trace(
        &path,
        "parity/crafting/books.gradle",
        ":canvas-server:rustoliaBookTrace",
        "rustoliaTrace",
    );
    let registry = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let recipes = RecipeBook::load(VANILLA_RECIPES, registry).unwrap();
    let ingredient = |value: &Value| {
        let stack = item(value)?;
        if !matches!(stack.id.as_str(), WRITTEN | WRITABLE) {
            return Some(stack);
        }
        // Use the incoming patch order for items with a custom name.
        let stack = creative(value, &stack, registry);
        components(value, &stack, registry);
        check_save(&stack, &value["nbt"]);
        Some(stack)
    };
    let (mut matched, mut rejected) = ([0; 2], [0; 2]);
    for (index, line) in fs::read_to_string(path).unwrap().lines().enumerate() {
        let row: Value = serde_json::from_str(line).unwrap();
        let mut grid: Vec<_> = row["grid"]
            .as_array()
            .unwrap()
            .iter()
            .map(ingredient)
            .collect();
        let workbench = usize::from(grid.len() == 9);
        let before = grid.clone();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        let preview = recipes.resolve(&grid, registry).unwrap();
        let actual = recipes
            .take(&mut grid, &mut inventory, 0, registry)
            .unwrap();
        assert_eq!(actual, preview, "case {index}");
        assert!(inventory.iter().all(Option::is_none));
        let result = item(&row["result"]);
        menu_take(&before, &grid, result.as_ref(), &recipes, registry);
        let Some(recipe) = row["recipe"].as_str() else {
            assert!(actual.is_none() && result.is_none(), "case {index}");
            assert_eq!(grid, before, "case {index}");
            rejected[workbench] += 1;
            continue;
        };

        let craft = actual.unwrap_or_else(|| panic!("missing book recipe in case {index}"));
        assert_eq!(recipe, "minecraft:book_cloning");
        assert_eq!(craft.recipe, recipe);
        assert_eq!(craft.result, result.unwrap(), "case {index}");
        components(&row, &craft.result, registry);
        check_save(&craft.result, &row["result"]["nbt"]);
        let remaining: Vec<_> = row["remaining"]
            .as_array()
            .unwrap()
            .iter()
            .map(item)
            .collect();
        assert_eq!(craft.remainders, remaining, "case {index}");
        assert!(craft.dropped.is_empty());
        let source = before
            .iter()
            .position(|s| s.as_ref().is_some_and(|i| i.id == WRITTEN))
            .unwrap();
        assert_eq!(grid[source], before[source]);
        assert_eq!(grid.iter().flatten().count(), 1);
        assert_eq!(remaining[source].as_ref().unwrap().count, 1);

        // A client predicting the copied generation cannot replace the
        // original, even when item ID and count agree.
        let mut original = grid[source].clone().unwrap();
        original.count = craft.result.count;
        inventory[0] = Some(original.clone());
        let click = Click::decode(&bytes(&row["click"]), registry).unwrap();
        let mut menu = Menu::inventory();
        let changes = menu.click(&mut inventory, &click, false, registry).unwrap();
        assert!(changes.correct_cursor);
        assert_eq!(menu.cursor(), Some(&original));
        matched[workbench] += 1;
    }
    assert_eq!(matched, [8, 7]);
    assert_eq!(rejected, [7, 6]);
}
