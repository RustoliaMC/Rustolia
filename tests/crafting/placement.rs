use super::{Inventory, Item, Path, RecipeBook, RegistrySnapshot, Value, bytes, fs, saved_item};
use rustolia::menu::Menu;

fn slots(row: &Value) -> Vec<Option<Item>> {
    row.as_array()
        .unwrap()
        .iter()
        .map(|value| (!value.is_null()).then(|| saved_item(value)))
        .collect()
}

fn inventory(row: &Value) -> Inventory {
    let items = slots(row);
    // Canvas Inventory also exposes BODY and SADDLE, both empty here.
    assert!(items[41..].iter().all(Option::is_none));
    items[..41].to_vec().try_into().unwrap()
}

pub(super) fn check(dir: &Path, book: &RecipeBook, registry: &RegistrySnapshot) {
    let mut menu = Menu::inventory();
    let rows = fs::read_to_string(dir.join("placements.jsonl")).unwrap();
    assert_eq!(rows.lines().count(), 12);
    for (i, line) in rows.lines().enumerate() {
        let row: Value = serde_json::from_str(line).unwrap();
        if row["fresh"] == true {
            menu = match row["id"].as_u64().unwrap() {
                0 => Menu::inventory(),
                7 => Menu::workbench(7).unwrap(),
                _ => unreachable!(),
            };
        }
        let mut items = inventory(&row["before"]);
        let (packets, ghost) = menu
            .place_recipe(
                &mut items,
                row["recipe"].as_str().unwrap(),
                row["max"].as_bool().unwrap(),
                book,
                registry,
            )
            .unwrap();
        assert_eq!(row["ghost"], ghost, "request {i}");
        let expected: Vec<_> = row["packets"]
            .as_array()
            .unwrap()
            .iter()
            .map(bytes)
            .collect();
        assert_eq!(packets, expected, "preview sequence {i}");
        assert_eq!(items, inventory(&row["after"]), "inventory {i}");
        let grid = slots(&row["grid"]);
        if i < 10 {
            assert_eq!(menu.crafting(), grid, "grid {i}");
        } else {
            // The mixed-plank chest and its subsequent blocked return can
            // swap two interchangeable woods in Java's identity map order.
            let contents = |grid: &[Option<Item>]| {
                let counts: Vec<_> = grid.iter().map(|s| s.as_ref().map(|s| s.count)).collect();
                let mut stacks: Vec<_> = grid.iter().flatten().cloned().collect();
                stacks.sort_by(|a, b| a.id.cmp(&b.id));
                (counts, stacks)
            };
            assert_eq!(contents(menu.crafting()), contents(&grid), "grid {i}");
        }
    }
}
