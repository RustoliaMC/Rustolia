#![cfg(any(target_os = "linux", windows))]

use rustolia::level::{copy_world, dimension_path};
use rustolia::play::LocalServer;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

fn gradle(script: &str, task: &str, args: &[String]) -> String {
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
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{task}: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout.into_owned()
}

fn fixture(path: &Path, action: &str) {
    let result = gradle(
        "parity/copy/trace.gradle",
        ":canvas-server:rustoliaSaveFixture",
        &[
            format!("-PrustoliaWorld={}", path.display()),
            format!("-PrustoliaVisit={action}"),
        ],
    );
    assert!(result.contains(&format!("TRACE save {action}")));
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn java_can_reopen_the_disposable_copy_after_a_local_play_edit() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        gradle(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
            &[],
        );
    }
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let temp = tempfile::tempdir().unwrap();
    let world = temp.path().join("original");
    let lab = temp.path().join("local");
    fixture(&world, "create");
    let region = dimension_path(&world, "minecraft:overworld")
        .unwrap()
        .join("region/r.0.0.mca");
    let before = fs::read(&region).unwrap();
    let copy = copy_world(&world, &lab).unwrap();
    for visit in ["copyFresh", "copyReopen"] {
        let server = LocalServer::start(&lab, 0, registry.clone()).unwrap();
        let world = server.world_access();
        assert!(world.set_view_distance(2));
        assert!(world.set_simulation_distance(2));
        let result = gradle(
            "parity/play/trace.gradle",
            ":canvas-server:rustoliaLocalClient",
            &[
                format!("-PrustoliaPort={}", server.address().port()),
                format!("-PrustoliaVisit={visit}"),
            ],
        );
        server.shutdown().unwrap();
        assert!(result.contains(&format!("TRACE LocalClient {visit} verified 25 chunks")));
    }
    fixture(&copy, "verify");
    assert_eq!(fs::read(&region).unwrap(), before);
}
