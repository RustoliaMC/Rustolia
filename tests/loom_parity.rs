use rustolia::loom::Patterns;
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::player_data::{BannerLayer, Item};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::process::Command;
use std::sync::Arc;

#[derive(Deserialize)]
struct Scenario {
    template: String,
    layers: usize,
    open: Vec<u8>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    action: String,
    index: i16,
    accepted: bool,
    options: Vec<String>,
    selection: i16,
    data: Vec<u8>,
    content: Vec<u8>,
}

// Each of these pinned clientbound packet IDs fits in one VarInt byte.
fn payload(bytes: &[u8], id: u32) -> &[u8] {
    assert_eq!(u32::from(bytes[0]), id);
    &bytes[1..]
}

fn compare(rows: Vec<Scenario>) {
    let registry = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let patterns = Arc::new(Patterns::load(registry).unwrap());
    let mut selected = HashSet::new();
    let mut snapshots = 0;
    assert_eq!(rows.len(), 14);
    for (row, scenario) in rows.into_iter().enumerate() {
        let mut menu = Menu::loom(14, patterns.clone()).unwrap();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        let mut banner = Item::new("white_banner", 2).unwrap();
        let cross = BannerLayer {
            pattern: "minecraft:cross".into(),
            color: "red".into(),
        };
        banner
            .set_banner_patterns(&vec![cross; scenario.layers])
            .unwrap();
        inventory[0] = Some(banner);
        inventory[1] = Some(Item::new("light_blue_dye", 2).unwrap());
        if !scenario.template.is_empty() {
            inventory[2] = Some(Item::new(&scenario.template, 1).unwrap());
        }
        assert_eq!(
            payload(&scenario.open, menu::OPEN_SCREEN),
            menu.open_loom_packet(registry).unwrap()
        );
        for step in scenario.steps {
            let context = format!("case {row} {} {}", step.action, step.index);
            let accepted = match step.action.as_str() {
                "open" => false,
                "button" => menu.select_loom(step.index as u32).unwrap(),
                "shift" | "pickup" => {
                    let mode = if step.action == "shift" {
                        ContainerInput::QuickMove
                    } else {
                        ContainerInput::Pickup
                    };
                    let click = Click::new(14, -1, step.index, 0, mode);
                    menu.click(&mut inventory, &click, false, registry)
                        .unwrap()
                        .loom_taken
                }
                other => panic!("unknown loom action {other}"),
            };
            assert_eq!(accepted, step.accepted, "{context} button or take");
            assert_eq!(menu.loom_options(), step.options, "{context} patterns");
            assert_eq!(menu.loom_selection(), Some(step.selection), "{context}");
            assert_eq!(
                payload(&step.data, menu::SET_DATA),
                menu.loom_data_packet().unwrap(),
                "{context} selection"
            );
            assert_eq!(
                payload(&step.content, menu::SET_CONTENT),
                menu.full_sync(&inventory, registry).unwrap(),
                "{context} slots and cursor"
            );
            if step.action == "button" && accepted {
                let output = menu.container()[3].as_ref().unwrap();
                let layers = output.banner_patterns().unwrap();
                // clickMenuButton bypasses the six-layer check in slotsChanged.
                assert_eq!(layers.len(), scenario.layers + 1, "{context}");
                let top = layers.last().unwrap();
                assert_eq!(top.pattern, step.options[step.index as usize], "{context}");
                assert_eq!(top.color, "light_blue", "{context}");
                selected.insert(top.pattern.clone());
            }
            snapshots += 1;
        }
    }
    assert_eq!(selected.len(), 42);
    assert_eq!(snapshots, 194);
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_loom_options_buttons_templates_and_result_takes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loom.json");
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
        "parity/loom/trace.gradle",
        ":canvas-server:rustoliaLoomTrace",
    ])
    .arg(format!("-PrustoliaLoomTrace={}", path.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "loom trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    compare(serde_json::from_slice(&fs::read(path).unwrap()).unwrap());
}
