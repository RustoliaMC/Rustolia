//! Compare the assembled GameRuleMap and live TCP command / UI state.
use rustolia::clocks::WorldClocks;
use rustolia::gamerules::{GameRules, Rule, SavedRules, Value};
use rustolia::play::LocalServer;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

fn visit(state: &Path, port: u16, name: &str) {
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
        "parity/gamerules/trace.gradle",
        ":canvas-server:rustoliaRuleClient",
    ])
    .arg(format!("-PrustoliaState={}", state.display()))
    .arg(format!("-PrustoliaPort={port}"))
    .arg(format!("-PrustoliaVisit={name}"))
    .output()
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains(&format!("RULES VERIFIED {name}")),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn java_saved(root: &Path) -> GameRules {
    std::fs::write(
        root.join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )
    .unwrap();
    SavedRules::open_disposable(root).unwrap().values
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn java_rule_defaults_saved_data_global_commands_ui_and_restart() {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let live = root.join("world");
    std::fs::create_dir(&live).unwrap();
    let server = LocalServer::start(&live, 0, registry.clone()).unwrap();
    let world = server.world_access();
    assert!(world.set_view_distance(2));
    assert!(world.set_simulation_distance(2));
    assert_eq!(server.game_rules(), GameRules::default());
    let access = server.game_rule_access();
    assert_eq!(access.read(), Some(GameRules::default()));
    assert_eq!(
        access
            .set(Rule::KeepInventory, Value::Bool(true))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
    visit(root, server.address().port(), "first");
    assert_eq!(java_saved(&root.join("defaults")), GameRules::default());
    let expected = java_saved(&root.join("expected"));
    assert_eq!(server.game_rules(), expected);
    assert_eq!(access.read(), Some(expected));
    server.shutdown().unwrap();
    assert!(access.read().is_none());
    assert_eq!(SavedRules::open_disposable(&live).unwrap().values, expected);
    assert!(
        !WorldClocks::open_disposable(&live, &registry)
            .unwrap()
            .advance_time()
    );

    let server = LocalServer::start(&live, 0, registry.clone()).unwrap();
    let world = server.world_access();
    assert!(world.set_view_distance(2));
    assert!(world.set_simulation_distance(2));
    assert_eq!(server.game_rules(), expected);
    visit(root, server.address().port(), "restart");
    server.shutdown().unwrap();
    assert!(
        WorldClocks::open_disposable(&live, &registry)
            .unwrap()
            .advance_time()
    );
    assert_eq!(
        SavedRules::open_disposable(&live).unwrap().values,
        GameRules {
            immediate_respawn: false,
            advance_time: true,
            ..expected
        }
    );
}
