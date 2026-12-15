use rustolia::player_data::{PlayerData, PlayerPose, PlayerStore, RespawnExperience};
use rustolia::protocol::Profile;
use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn pose() -> PlayerPose {
    PlayerPose {
        pos: [41.5, 67.25, -27.],
        rotation: [-71.5, 2.25],
        grounded: false,
    }
}

fn equip(data: &mut PlayerData) {
    data.set_pose(pose()).unwrap();
    data.set_hotbar(8, Some("minecraft:iron_block"), 26)
        .unwrap();
    data.set_offhand(Some("minecraft:gold_block"), 7).unwrap();
    data.set_selected(8).unwrap();
    data.set_inventory(29, Some("minecraft:ender_pearl"), 16)
        .unwrap();
    data.set_inventory(38, Some("minecraft:iron_chestplate"), 1)
        .unwrap();
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_loads_rust_player_and_rust_edits_java_player_without_losing_other_data() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )
    .unwrap();
    let store = PlayerStore::open_disposable(root).unwrap();
    let profile = Profile::offline("RustFixture").unwrap();
    let mut data = PlayerData::new_creative(&profile.name, profile.id, pose()).unwrap();
    equip(&mut data);
    data.set_respawn_experience(RespawnExperience {
        keep_level: true,
        new_level: -77,
        new_total_exp: -123,
        new_exp: -31,
    })
    .unwrap();
    store.save(&data).unwrap();
    let log = root.join("gradle.log");
    let stdout = fs::File::create(&log).unwrap();
    let stderr = stdout.try_clone().unwrap();
    let mut child = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/player_data/trace.gradle",
        ":canvas-server:rustoliaPlayerTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .stdout(Stdio::from(stdout))
    .stderr(Stdio::from(stderr))
    .spawn()
    .expect("start Gradle wrapper");
    let start = Instant::now();
    while !root.join("ready").exists() {
        if child.try_wait().unwrap().is_some() {
            panic!(
                "Canvas fixture failed:\n{}",
                fs::read_to_string(&log).unwrap()
            );
        }
        if start.elapsed() > Duration::from_secs(240) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("Canvas fixture did not start");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let result = std::panic::catch_unwind(|| {
        let id = Profile::offline("JavaFixture").unwrap().id;
        let mut data = store.load(id).unwrap().unwrap();
        assert_eq!(data.name.as_deref(), Some("JavaFixture"));
        assert_eq!(
            data.respawn_experience().unwrap(),
            RespawnExperience {
                keep_level: true,
                new_level: -1234,
                new_total_exp: i32::MIN,
                new_exp: i32::MAX,
            }
        );
        data.set_respawn_experience(RespawnExperience {
            keep_level: false,
            new_level: 11,
            new_total_exp: 130,
            new_exp: -17,
        })
        .unwrap();
        assert_eq!(data.game_type, 1);
        assert_eq!(data.dimension, "minecraft:the_nether");
        assert_eq!(data.pose.pos, [-220.75, 73., 12000.5]);
        assert_eq!(data.pose.rotation, [-151.25, 61.5]);
        assert!(data.pose.grounded);
        assert_eq!(data.selected, 4);
        assert_eq!(data.hotbar[4].as_ref().unwrap().id, "minecraft:glass");
        assert_eq!(data.hotbar[4].as_ref().unwrap().count, 63);
        assert_eq!(data.inventory(15).unwrap().as_ref().unwrap().count, 44);
        assert_eq!(
            data.inventory(39).unwrap().as_ref().unwrap().id,
            "minecraft:diamond_helmet"
        );
        assert!(data.hotbar[0].as_ref().unwrap().has_components());
        assert_eq!(data.offhand.as_ref().unwrap().id, "minecraft:obsidian");
        assert_eq!(data.offhand.as_ref().unwrap().count, 9);
        data.set_hotbar(0, Some("minecraft:stone"), 12).unwrap();
        data.set_hotbar(4, None, 0).unwrap();
        equip(&mut data);
        store.save(&data).unwrap();
    });
    fs::write(root.join("done"), []).unwrap();
    let status = child.wait().unwrap();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
    let log = fs::read_to_string(log).unwrap();
    assert!(
        status.success() && log.lines().any(|line| line == "TRACE passed"),
        "Java verification failed:\n{log}"
    );
}
