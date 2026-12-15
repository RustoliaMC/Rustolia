use rustolia::config::PurpurContainers;
use rustolia::menu::EnderRows;
use rustolia::nbt::{self, Limits, Tag};
use rustolia::player_data::{Item, PlayerData, PlayerPose};
use std::fs;
use std::process::Command;

const UUID: [u8; 16] = [5; 16];

fn profile() -> PlayerData {
    PlayerData::new_creative(
        "Ender",
        UUID,
        PlayerPose {
            pos: [40.5, 64., 40.5],
            rotation: [0., 0.],
            grounded: true,
        },
    )
    .unwrap()
}

#[test]
fn ender_items_roundtrip_hidden_components_and_reject_bad_input() {
    let mut player = profile();
    let mut slots = player.ender_items().unwrap();
    let mut tool = Item::new("iron_pickaxe", 1).unwrap();
    tool.set_damage(42).unwrap();
    slots[0] = Some(Item::new("gold_ingot", 3).unwrap());
    slots[53] = Some(tool.clone());
    player.set_ender_items(&slots).unwrap();
    let previous = player.clone().into_nbt();
    for size in [0, 8, 10, 53] {
        assert!(player.set_ender_items(&slots[..size]).is_err());
        assert_eq!(player.clone().into_nbt(), previous);
    }
    let mut player = PlayerData::from_nbt(previous.clone(), UUID).unwrap();
    assert_eq!(player.ender_items().unwrap(), slots);
    player.set_ender_items(&slots[..18]).unwrap();
    assert!(player.ender_items().unwrap()[53].is_none());
    assert_eq!(player.ender_items().unwrap()[0], slots[0]);
    assert!(player.inventory(0).unwrap().is_none());
    let mut duplicate = previous;
    if let Some(Tag::List(items)) = duplicate.get_mut("EnderItems") {
        items.push(items[0].clone());
    }
    let bad = PlayerData::from_nbt(duplicate, UUID).unwrap();
    assert!(bad.ender_items().is_err());
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn ender_chest_permission_precedence_and_storage_match_canvas() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut source = profile();
    let mut items = source.ender_items().unwrap();
    for (slot, item) in items.iter_mut().enumerate() {
        *item = Some(Item::new("diamond", slot as u8 + 1).unwrap());
    }
    let mut tool = Item::new("iron_pickaxe", 1).unwrap();
    tool.set_damage(31).unwrap();
    items[52] = Some(tool);
    source.set_ender_items(&items).unwrap();
    fs::write(
        root.join("input.nbt"),
        nbt::write_file(&source.clone().into_nbt()).unwrap(),
    )
    .unwrap();

    let mut expected = Vec::new();
    let mut cases = String::new();
    for (expanded, permissions) in [(false, true), (true, false), (true, true)] {
        for persist in [false, true] {
            for grants in [
                "",
                "one",
                "two",
                "three",
                "four",
                "five",
                "six",
                "one three five",
            ] {
                let config = PurpurContainers {
                    ender_chest_six_rows: expanded,
                    ender_chest_permission_rows: permissions,
                    ender_chest_persist_hidden_rows: persist,
                    ..Default::default()
                };
                let granted: Vec<_> = grants
                    .split_whitespace()
                    .map(|s| format!("purpur.enderchest.rows.{s}"))
                    .collect();
                cases.push_str(&format!(
                    "{expanded} {permissions} {persist} {}\n",
                    granted.join(" ")
                ));
                expected.push(EnderRows::resolve(&config, |key| {
                    granted.iter().any(|s| s == key)
                }));
            }
        }
    }
    fs::write(root.join("cases"), cases).unwrap();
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
        "parity/ender_chest/trace.gradle",
    ])
    .arg(format!("-PrustoliaEnder={}", root.display()))
    .arg(":canvas-server:rustoliaEnderTrace")
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let rows = fs::read_to_string(root.join("rows")).unwrap();
    assert_eq!(rows.lines().count(), expected.len());
    for (id, (actual, rows)) in rows.lines().zip(expected).enumerate() {
        assert_eq!(actual.parse::<u8>().unwrap(), rows.visible, "case {id}");
        let mut updated = items.clone();
        updated[usize::from(rows.visible) * 9 - 1] = Some(Item::new("gold_ingot", 9).unwrap());
        let mut rust = source.clone();
        rust.set_ender_items(&updated[..usize::from(rows.stored) * 9])
            .unwrap();
        let bytes = fs::read(root.join(format!("{id}.nbt"))).unwrap();
        let mut java = profile().into_nbt();
        let result = nbt::read_file(&bytes, Limits::default()).unwrap();
        java.insert("EnderItems", result.get("EnderItems").unwrap().clone());
        let java = PlayerData::from_nbt(java, UUID).unwrap();
        assert_eq!(
            java.ender_items().unwrap(),
            rust.ender_items().unwrap(),
            "case {id}"
        );
    }
}
