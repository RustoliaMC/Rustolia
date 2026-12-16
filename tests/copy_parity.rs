#![cfg(any(target_os = "linux", windows))]

use rustolia::chunk_wire::ChunkIds;
use rustolia::level::{copy_world, dimension_path};
use rustolia::play::LocalServer;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::{RegionFile, RegionPos};
use rustolia::worldgen_core::heightmap::{Heightmap, HeightmapType, LIVE_TYPES};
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

fn verify_live_heightmaps(copy: &Path, registry: &RegistrySnapshot) {
    let directory = dimension_path(copy, "minecraft:overworld")
        .unwrap()
        .join("region");
    let pos = ChunkPos::new(2, 2);
    let chunk = RegionFile::open(&directory, RegionPos::from(pos))
        .unwrap()
        .read_chunk(pos)
        .unwrap()
        .unwrap();
    for kind in LIVE_TYPES {
        let mut expected = Heightmap::new(kind, -64, 384);
        expected.prime(304, |kind, [x, y, z]| {
            let state = chunk.block(32 + x, y, 32 + z).unwrap();
            match kind {
                HeightmapType::WorldSurface => !registry.is_air(state),
                HeightmapType::OceanFloor => registry.blocks_motion(state),
                HeightmapType::MotionBlocking => {
                    registry.blocks_motion(state) || registry.has_fluid(state)
                }
                HeightmapType::MotionBlockingNoLeaves => {
                    registry.blocks_motion_no_leaves(state) || registry.has_fluid(state)
                }
                _ => unreachable!(),
            }
        });
        let words = chunk.stored_heightmap(kind.name()).unwrap();
        assert_eq!(
            words,
            expected
                .raw_data()
                .iter()
                .map(|&word| word as i64)
                .collect::<Vec<_>>()
        );
    }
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
        verify_live_heightmaps(&copy, &registry);
        assert!(result.contains(&format!("TRACE LocalClient {visit} verified 25 chunks")));
    }
    fixture(&copy, "verify");
    assert_eq!(fs::read(&region).unwrap(), before);
}
