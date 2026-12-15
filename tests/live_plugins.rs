//! A real API-only JavaPlugin vetoes and accepts TCP player edits on Rust
//! owners. The JVM drives two complete LocalServer lifetimes in one test.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use rustolia::player_data::{PlayerData, player_path};
use rustolia::protocol::Profile;
use rustolia::region::ChunkPos;
use rustolia::storage::{RegionFile, RegionPos};
use std::process::Command;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn folia_plugin_controls_live_edits_and_only_approved_changes_persist() {
    let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let world = temp.path().canonicalize().unwrap().join("live-world");
    let run = Command::new("bash")
        .args(["parity/plugins/test.sh", "--live"])
        .env("RUSTOLIA_PLUGIN_SAVE", &world)
        .output()
        .expect("run the JVM-hosted loopback server");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success()
            && !stdout.contains("Could not pass event")
            && !stderr.contains("Could not pass event")
            && stdout.contains(
                "TRACE LiveEdits verified 5 network actions, 2 visits, 75 chunks, 25 forgotten"
            )
            && stdout
                .contains("TRACE LiveSession verified join, client loaded and quit on two owners")
            && stdout.contains(
                "TRACE LiveEntity verified 11 observations across migration and retirement"
            )
            && stdout.contains(
                "TRACE LiveScheduler verified 5 task observations and 3 cancellation states"
            ),
        "{stdout}\n{stderr}"
    );
    let mut file = RegionFile::open(&world, RegionPos { x: 0, z: 0 }).unwrap();
    let center = file.read_chunk(ChunkPos::new(2, 2)).unwrap().unwrap();
    for (y, z, expected) in [
        (63, 40, "minecraft:air"),
        (63, 41, "minecraft:grass_block"),
        (64, 41, "minecraft:stone"),
    ] {
        assert_eq!(
            center.block(42, y, z).unwrap().name().to_string_lossy(),
            expected
        );
    }
    let uuid = Profile::offline("PluginPlayer").unwrap().id;
    let player = PlayerData::read(player_path(&world, uuid), uuid).unwrap();
    assert_eq!(player.pose.pos, [1576.5, 64., 40.5]);
    assert_eq!(player.hotbar[0].as_ref().unwrap().count, 5);
    assert_eq!(player.offhand.as_ref().unwrap().count, 3);
}
