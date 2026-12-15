use rustolia::crafting::{RecipeBook, VANILLA_RECIPES};
use rustolia::maps::MapStore;
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::{self, Compound, Limits, Tag};
use rustolia::player_data::{Item, MapPostProcessing, PlayerData};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::Compression;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::sync::Arc;

#[path = "crafting/components.rs"]
mod crafting;
use crafting::{bytes, components, creative, item, saved, trace};

fn int(v: &Value) -> i32 {
    v.as_i64().unwrap().try_into().unwrap()
}

fn file(path: &Path) -> Compound {
    let nbt = Compression::Gzip
        .decode(&fs::read(path).unwrap(), 1 << 20)
        .unwrap();
    nbt::read_file(&nbt, Limits::default()).unwrap()
}

fn stack(stack: &Item, row: &Value, registry: &RegistrySnapshot) {
    // The scale marker reaches the preview packet, but has no saved codec.
    if stack.map_post_processing() == Some(MapPostProcessing::Scale) {
        let mut wire = Vec::new();
        menu::write_stack(&mut wire, registry, Some(stack)).unwrap();
        assert_eq!(wire, bytes(&row["wire"]));
        let mut incoming = Item::new(&stack.id, stack.count).unwrap();
        assert!(!menu::read_patch(&bytes(&row["creative"]), registry, &mut incoming).unwrap());
        assert!(!incoming.has_components());
    } else {
        components(row, stack, registry);
    }
    let mut player = PlayerData::new_creative("Mapper", [1; 16], Default::default()).unwrap();
    player.set_stack(40, Some(stack.clone())).unwrap();
    let root = player.into_nbt();
    let Some(Tag::Compound(equipment)) = root.get("equipment") else {
        panic!("missing saved map")
    };
    assert_eq!(equipment.get("offhand"), Some(&saved(&row["nbt"])));
}

fn craft(row: &Value, maps: &Arc<MapStore>, recipes: &RecipeBook, registry: &RegistrySnapshot) {
    let mut grid: Vec<_> = row["grid"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let input = item(v)?;
            Some(creative(v, &input, registry))
        })
        .collect();
    let recipe = recipes.resolve_with_maps(&grid, registry, maps).unwrap();
    assert_eq!(
        recipe.as_ref().map(|r| r.recipe.as_str()),
        row["recipe"].as_str()
    );
    let mut menu = match grid.len() {
        4 => Menu::inventory(),
        9 => Menu::workbench(1).unwrap(),
        _ => panic!("unexpected grid size"),
    };
    menu.set_maps(maps.clone());
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    inventory[..grid.len()].clone_from_slice(&grid);
    for (i, input) in grid.iter().enumerate() {
        if input.is_some() {
            let swap = Click::new(menu.id(), 0, i as i16 + 1, i as i8, ContainerInput::Swap);
            menu.click_with_recipes(&mut inventory, &swap, false, registry, Some(recipes))
                .unwrap();
        }
    }
    assert_eq!(menu.crafting(), grid);
    assert_eq!(
        menu.slot(0, &inventory).unwrap().as_ref(),
        recipe.as_ref().map(|r| &r.result)
    );
    if let Some(preview) = recipe {
        assert_eq!(
            preview.result.map_post_processing().is_some(),
            preview.recipe == "minecraft:map_extending"
        );
        stack(&preview.result, &row["result"], registry);
        let remaining: Vec<_> = row["remaining"]
            .as_array()
            .unwrap()
            .iter()
            .map(item)
            .collect();
        assert_eq!(preview.remainders, remaining);
        assert!(remaining.iter().all(Option::is_none));
        for slot in &mut grid {
            if let Some(s) = slot {
                s.count -= 1;
                if s.count == 0 {
                    *slot = None;
                }
            }
        }
    }
    let pickup = Click::new(menu.id(), 0, 0, 0, ContainerInput::Pickup);
    let result = menu
        .click_with_recipes(&mut inventory, &pickup, false, registry, Some(recipes))
        .unwrap();
    assert!(!result.ignored && result.dropped.is_empty());
    assert!(inventory.iter().all(Option::is_none));
    assert_eq!(menu.crafting(), grid);
    assert_eq!(menu.cursor(), item(&row["taken"]).as_ref());
    if let Some(taken) = menu.cursor() {
        stack(taken, &row["taken"], registry);
    }
}

#[test]
#[ignore = "requires vanilla registry and recipe snapshots, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_map_creation_crafting_and_saved_ids_across_restart() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    trace(
        dir,
        "parity/crafting/maps.gradle",
        ":canvas-server:rustoliaMapTrace",
        "rustoliaTrace",
    );
    let registry = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let recipes = RecipeBook::load(VANILLA_RECIPES, registry).unwrap();
    let root = dir.join("native");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )
    .unwrap();
    let java = dir.join("java/data/minecraft/maps");
    let native = root.join("data/minecraft/maps");
    let mut maps = Arc::new(MapStore::open(&root).unwrap());
    let mut saved_seed = None;
    let (mut extended, mut cloned, mut rejected) = (0, 0, 0);
    for line in fs::read_to_string(dir.join("trace.jsonl")).unwrap().lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let map = &row["map"];
        match row["op"].as_str().unwrap() {
            "create" => {
                let id = maps.create(int(&row["x"]), int(&row["z"])).unwrap();
                assert_eq!(id, int(&map["id"]));
                let mut fresh = Item::new("filled_map", 1).unwrap();
                fresh.set_map_id(id).unwrap();
                stack(&fresh, &row["result"], registry);
            }
            "craft" => {
                craft(&row, &maps, &recipes, registry);
                match row["recipe"].as_str() {
                    Some("minecraft:map_extending") => extended += 1,
                    Some("minecraft:map_cloning") => cloned += 1,
                    None => rejected += 1,
                    other => panic!("unexpected recipe {other:?}"),
                }
            }
            "scale" => assert_eq!(maps.scale(int(&row["id"])).unwrap(), Some(int(&map["id"]))),
            "seed" => {
                // Replace one source with a Java locked map before reloading.
                // Scaling it must retain tracking flags and clear all pixels.
                maps.save().unwrap();
                let name = format!("{}.dat", int(&row["id"]));
                fs::copy(java.join(&name), native.join(name)).unwrap();
                saved_seed = Some(map.clone());
                continue;
            }
            "restart" => {
                if saved_seed.is_none() {
                    maps.save().unwrap();
                }
                drop(maps);
                maps = Arc::new(MapStore::open(&root).unwrap());
                for id in row["ids"].as_array().unwrap() {
                    assert!(maps.get(int(id)).unwrap().is_some());
                }
            }
            op => panic!("unexpected map operation {op}"),
        }
        let seed = saved_seed.take();
        let map = seed.as_ref().unwrap_or(map);
        if map.is_object() {
            let actual = maps.get(int(&map["id"])).unwrap().unwrap();
            assert_eq!((actual.x, actual.z), (int(&map["x"]), int(&map["z"])));
            assert_eq!(actual.scale, map["scale"]);
            assert_eq!(actual.tracking, map["tracking"]);
            assert_eq!(actual.unlimited, map["unlimited"]);
            assert_eq!(actual.locked, map["locked"]);
            assert_eq!(actual.dimension, "minecraft:overworld");
            let mut expected = [0; 128 * 128];
            if seed.is_some() {
                expected[0] = 17;
                expected[16383] = 83;
            }
            assert!(actual.colors == expected, "map pixels differed for {map}");
        }
    }
    assert_eq!((extended, cloned, rejected), (7, 1, 7));
    maps.save().unwrap();
    let files = |path: &Path| {
        fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let names = files(&java);
    assert_eq!(names.len(), 14); // 13 saved maps plus last_id.dat
    assert_eq!(names, files(&native));
    for name in names {
        assert!(
            file(&java.join(&name)) == file(&native.join(&name)),
            "map NBT mismatch {name:?}"
        );
    }
}
