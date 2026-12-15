use rustolia::menu::{self, Click, Menu};
use rustolia::nbt::{self, Limits, Tag};
use rustolia::player_data::{Item, PlayerData};
use rustolia::registry::RegistrySnapshot;
use serde_json::Value;
use std::path::Path;
use std::process::Command;

pub(super) fn trace(path: &Path, script: &str, task: &str, property: &str) {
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
    .arg(format!("-P{property}={}", path.display()))
    .output()
    .expect("start Gradle");
    assert!(
        output.status.success(),
        "{task} failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(super) fn bytes(value: &Value) -> Vec<u8> {
    serde_json::from_value(value.clone()).unwrap()
}

pub(super) fn saved(value: &Value) -> Tag {
    nbt::read_network(&bytes(value), Limits::default()).unwrap()
}

pub(super) fn saved_item(value: &Value) -> Item {
    let mut profile = PlayerData::new_creative("Crafter", [1; 16], Default::default())
        .unwrap()
        .into_nbt();
    profile.insert("Inventory", Tag::List(vec![saved(value)]));
    PlayerData::from_nbt(profile, [1; 16]).unwrap().hotbar[0]
        .clone()
        .unwrap()
}

pub(super) fn item(value: &Value) -> Option<Item> {
    if value.is_null() {
        return None;
    }
    let name = value["id"].as_str().unwrap();
    let count = value["count"].as_u64().unwrap() as u8;
    if value["components"].is_object() {
        return Some(saved_item(&value["nbt"]));
    }
    Some(Item::new(name, count).unwrap())
}

pub(super) fn creative(row: &Value, item: &Item, registry: &RegistrySnapshot) -> Item {
    let mut copy = Item::new(&item.id, item.count).unwrap();
    assert!(menu::read_patch(&bytes(&row["creative"]), registry, &mut copy).unwrap());
    assert_eq!(&copy, item);
    copy
}

pub(super) fn components(row: &Value, item: &Item, registry: &RegistrySnapshot) {
    let mut wire = Vec::new();
    menu::write_stack(&mut wire, registry, Some(item)).unwrap();
    assert_eq!(wire, bytes(&row["wire"]));
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(creative(row, item, registry));
    let prediction = Click::decode(&bytes(&row["click"]), registry).unwrap();
    let mut menu = Menu::inventory();
    let changes = menu
        .click(&mut inventory, &prediction, false, registry)
        .unwrap();
    assert!(!changes.correct_cursor && changes.corrections.is_empty());
    assert_eq!(menu.cursor(), Some(item));
}
