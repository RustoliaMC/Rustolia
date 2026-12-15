//! Compare the ordered results and random stream after each Java loot evaluation.

use rustolia::chunk::BlockState;
use rustolia::loot::{LootTables, VANILLA_LOOT};
use rustolia::nbt::Tag;
use rustolia::player_data::{Item, PlayerData, PlayerPose};
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::collections::{HashMap, HashSet};
use std::process::Command;

fn gradle(script: &str, task: &str, args: &[String]) {
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        script,
        task,
    ])
    .args(args)
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "Canvas loot fixture failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// Read patched tools through the real persisted inventory representation.
fn tool(spec: &str) -> Option<Item> {
    if spec == "-" {
        return None;
    }
    let Some((id, patch)) = spec.split_once('/') else {
        return Some(Item::new(spec, 1).unwrap());
    };
    let mut player = PlayerData::new_creative("Miner", [1; 16], PlayerPose::default()).unwrap();
    player.set_hotbar(0, Some(id), 1).unwrap();
    let mut root = player.into_nbt();
    let Some(Tag::List(inventory)) = root.get_mut("Inventory") else {
        panic!()
    };
    let Tag::Compound(entry) = &mut inventory[0] else {
        panic!()
    };
    let (ench, level) = patch.split_once('=').unwrap();
    let levels = [(
        format!("minecraft:{ench}"),
        Tag::Int(level.parse().unwrap()),
    )]
    .into_iter()
    .collect();
    let components = [("minecraft:enchantments", Tag::Compound(levels))]
        .into_iter()
        .collect();
    entry.insert("components", Tag::Compound(components));
    PlayerData::from_nbt(root, [1; 16]).unwrap().hotbar[0].clone()
}

fn result(items: &[Item]) -> String {
    items
        .iter()
        .map(|item| {
            assert!(!item.has_components());
            format!("{}={}", item.id, item.count)
        })
        .collect::<Vec<_>>()
        .join(",")
}

const ENTITY_TABLES: [&str; 8] = [
    "minecraft:lectern",
    "minecraft:chiseled_bookshelf",
    "minecraft:comparator",
    "minecraft:barrel",
    "minecraft:hopper",
    "minecraft:brewing_stand",
    "minecraft:enchanting_table",
    "minecraft:ender_chest",
];

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn player_harvest_matches_loaded_vanilla_tables() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        gradle(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
            &[],
        );
    }
    let output = tempfile::tempdir().unwrap();
    let trace = output.path().join("harvest.tsv");
    gradle(
        "parity/loot/trace.gradle",
        ":canvas-server:rustoliaLootDump",
        &[format!("-PrustoliaLootTrace={}", trace.display())],
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let loot = LootTables::load(VANILLA_LOOT).unwrap();
    let mut earlier: serde_json::Value =
        serde_json::from_slice(&std::fs::read(VANILLA_LOOT).unwrap()).unwrap();
    assert_eq!(earlier["format"], 3);
    assert_eq!(earlier["blocks"].as_object().unwrap().len(), 1159);
    // Check the exact v1/v2 template substitution against the real export.
    let mut shelf = earlier["blocks"]["minecraft:glass"].clone();
    shelf["random_sequence"] = "minecraft:blocks/chiseled_bookshelf".into();
    shelf["pools"][0]["entries"][0]["name"] = "minecraft:chiseled_bookshelf".into();
    assert_eq!(shelf, earlier["blocks"]["minecraft:chiseled_bookshelf"]);
    let previous_path = output.path().join("previous.json");
    let load = |dump: &serde_json::Value| {
        std::fs::write(&previous_path, serde_json::to_vec(dump).unwrap()).unwrap();
        LootTables::load(&previous_path).unwrap()
    };
    let unsupported_shelf = |dump: &serde_json::Value| {
        assert!(
            load(dump)
                .drops(
                    &registry,
                    &BlockState::new("minecraft:chiseled_bookshelf"),
                    None
                )
                .is_none()
        );
    };
    // The first v2 snapshot differs only by the missing shelf. Losing that
    // same key in a v3 export must not cause a repair.
    let tables = earlier["blocks"].as_object_mut().unwrap();
    assert_eq!(tables.remove("minecraft:chiseled_bookshelf"), Some(shelf));
    assert_eq!(tables.len(), 1158);
    unsupported_shelf(&earlier);
    earlier["format"] = 2.into();
    let v2 = load(&earlier);
    // Neither counts alone nor a modified glass rule are sufficient.
    for key in ["minecraft:oak_wall_sign", "minecraft:lectern"] {
        let mut changed = earlier.clone();
        let tables = changed["blocks"].as_object_mut().unwrap();
        let rule = tables.remove(key).unwrap();
        tables.insert(key.replacen("minecraft:", "test:", 1), rule);
        unsupported_shelf(&changed);
    }
    let mut changed = earlier.clone();
    changed["blocks"]["minecraft:glass"]["random_sequence"] = "test:glass".into();
    unsupported_shelf(&changed);

    earlier["format"] = 3.into();
    for id in ENTITY_TABLES {
        if id != "minecraft:chiseled_bookshelf" {
            earlier["blocks"]
                .as_object_mut()
                .unwrap()
                .remove(id)
                .unwrap();
        }
    }
    // A damaged current export must not be upgraded as if it were v1.
    let partial = load(&earlier);
    for name in ["minecraft:lectern", "minecraft:chiseled_bookshelf"] {
        assert!(
            partial
                .drops(&registry, &BlockState::new(name), None)
                .is_none()
        );
    }
    earlier["format"] = 1.into();
    let v1 = [true, false].map(|with_signs| {
        if !with_signs {
            earlier["blocks"]
                .as_object_mut()
                .unwrap()
                .retain(|name, _| !name.ends_with("_sign"));
        }
        load(&earlier)
    });
    let mut signs = 0;
    let mut expanded = 0;
    let mut shelf_states = HashSet::new();
    let mut tools = HashMap::new();
    let mut blocks = HashSet::new();
    let mut cases = 0;
    let mut random_cases = 0;
    let mut empty = 0;
    let mut awards = 0;
    let mut spawner = HashMap::new();
    for line in std::fs::read_to_string(trace).unwrap().lines() {
        let columns = line.split('\t').collect::<Vec<_>>();
        let &[id, held, seed, expected, next, xp, xp_next] = columns.as_slice() else {
            panic!("bad trace: {line}")
        };
        let id = id.parse().unwrap();
        let state = registry.block_state(id).unwrap();
        let block = state.pairs().fold(
            BlockState::new(state.name.as_str()),
            |block, (key, value)| block.with_property(key, value),
        );
        let mut random = LegacyRandomSource::new(seed.parse().unwrap());
        let item = tools
            .entry(held.to_owned())
            .or_insert_with(|| tool(held))
            .as_ref();
        let mut xp_random = random.clone();
        let award = loot
            .experience(&registry, &block, item, &mut xp_random)
            .unwrap_or_else(|| panic!("unsupported experience: {state:?} {held}"));
        awards += usize::from(award > 0);
        assert_eq!(
            award,
            xp.parse::<i32>().unwrap(),
            "{state:?} {held} experience"
        );
        assert_eq!(
            xp_random.next_int(),
            xp_next.parse::<i32>().unwrap(),
            "{state:?} {held} experience stream"
        );
        let actual = loot
            .drops_with_random(&registry, &block, item, &mut random)
            .unwrap_or_else(|| panic!("unsupported: {state:?} {held}"));
        let sign = state.name.ends_with("_sign");
        let entity = ENTITY_TABLES.contains(&state.name.as_str());
        if sign || entity {
            for (version, previous) in [("v2", &v2), ("v1 signs", &v1[0]), ("v1", &v1[1])] {
                assert_eq!(
                    previous.drops(&registry, &block, item).as_ref(),
                    Some(&actual),
                    "{version} {state:?} {held}"
                );
            }
            signs += usize::from(sign);
            expanded += usize::from(entity);
        }
        if state.name == "minecraft:chiseled_bookshelf" {
            shelf_states.insert(id);
            assert_eq!(
                expected,
                if held == "minecraft:diamond_pickaxe/silk_touch=1" {
                    "minecraft:chiseled_bookshelf=1"
                } else {
                    ""
                }
            );
        }
        if state.name == "minecraft:spawner" {
            assert!(actual.is_empty());
            spawner.insert(held.to_owned(), award);
        }
        assert_eq!(result(&actual), expected, "{state:?} {held}");
        assert_eq!(
            random.next_int(),
            next.parse::<i32>().unwrap(),
            "{state:?} {held} stream"
        );
        if let Some(deterministic) = loot.drops(&registry, &block, item) {
            assert_eq!(deterministic, actual, "{state:?} {held}");
        } else {
            random_cases += 1;
        }
        empty += usize::from(actual.is_empty());
        blocks.insert(&state.name);
        cases += 1;
    }
    assert_eq!(shelf_states.len(), 256);
    assert_eq!((signs, expanded), (468, 2502));
    assert_eq!((blocks.len(), tools.len(), cases), (1158, 9, 14481));
    assert_eq!((random_cases, empty, awards), (290, 5827, 46));
    assert_eq!(spawner.len(), 9);
    assert_eq!(spawner["-"], 0);
    assert_eq!(spawner["minecraft:diamond_pickaxe/fortune=3"], 15);
    assert_eq!(spawner["minecraft:diamond_pickaxe/silk_touch=1"], 43);
    assert_eq!(spawner["minecraft:diamond_pickaxe"], 37); // first sample rejected
    eprintln!(
        "{cases} harvests on {} block types, {random_cases} random branches, {empty} empty results",
        blocks.len()
    );

    // Exercise default palette lookup and distinguish real empty from
    // unsupported without relying on the structure of the trace.
    for (name, held, expected) in [
        ("oak_log", "-", Some("minecraft:oak_log=1")),
        ("stone", "-", Some("")),
        (
            "stone",
            "minecraft:wooden_pickaxe",
            Some("minecraft:cobblestone=1"),
        ),
        (
            "stone",
            "minecraft:diamond_pickaxe/silk_touch=1",
            Some("minecraft:stone=1"),
        ),
        ("diamond_ore", "minecraft:wooden_pickaxe", Some("")),
        (
            "diamond_ore",
            "minecraft:iron_pickaxe",
            Some("minecraft:diamond=1"),
        ),
        ("glass", "-", Some("")),
        ("grass_block", "-", Some("minecraft:dirt=1")),
        ("vine", "-", Some("")),
        ("vine", "minecraft:shears", Some("minecraft:vine=1")),
        ("cobweb", "minecraft:iron_sword", Some("minecraft:string=1")),
        ("bedrock", "-", Some("")),
        ("cake", "-", Some("")),
        ("chest", "-", Some("minecraft:chest=1")),
        (
            "spawner",
            "minecraft:diamond_pickaxe/silk_touch=1",
            Some(""),
        ),
        ("furnace", "-", Some("")),
        (
            "blast_furnace",
            "minecraft:iron_pickaxe",
            Some("minecraft:blast_furnace=1"),
        ),
        (
            "smoker",
            "minecraft:wooden_pickaxe",
            Some("minecraft:smoker=1"),
        ),
        ("lectern", "-", Some("minecraft:lectern=1")),
        ("chiseled_bookshelf", "-", Some("")),
        (
            "chiseled_bookshelf",
            "minecraft:diamond_pickaxe/silk_touch=1",
            Some("minecraft:chiseled_bookshelf=1"),
        ),
        ("hopper", "-", Some("")),
        (
            "hopper",
            "minecraft:wooden_pickaxe",
            Some("minecraft:hopper=1"),
        ),
        ("barrel", "-", Some("minecraft:barrel=1")),
        ("brewing_stand", "-", Some("minecraft:brewing_stand=1")),
        ("enchanting_table", "-", Some("")),
        ("comparator", "-", Some("minecraft:comparator=1")),
        ("ender_chest", "-", Some("minecraft:obsidian=8")),
        (
            "ender_chest",
            "minecraft:diamond_pickaxe/silk_touch=1",
            Some("minecraft:ender_chest=1"),
        ),
        // VanillaBlockLoot uses the same named-container rule as chest.
        ("trapped_chest", "-", Some("minecraft:trapped_chest=1")),
        ("tall_grass", "minecraft:shears", None),
        ("gravel", "-", None),
        ("unknown_block", "-", None),
    ] {
        let state = BlockState::new(format!("minecraft:{name}"));
        let item = tool(held);
        let actual = loot.drops(&registry, &state, item.as_ref());
        assert_eq!(
            actual.as_deref().map(result).as_deref(),
            expected,
            "{name} {held}"
        );
    }
}
