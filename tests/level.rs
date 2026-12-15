use rustolia::chunk::DATA_VERSION;
use rustolia::level::{
    ANVIL_VERSION, Compatibility, LevelMetadata, LevelOverrides, LevelSave, LevelSource,
    MCREGION_VERSION, SessionLock, Spawn, dimension_path, discover_dimensions,
};
use rustolia::nbt::{self, Compound, Tag};
use rustolia::storage::Compression;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "level-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture(version: i32, id: i32, series: &str, storage: i32) -> Compound {
    let release: Compound = [
        ("Id", Tag::Int(id)),
        ("Series", Tag::String(series.into())),
        ("Name", Tag::String("26.3".into())),
        ("Snapshot", Tag::Byte(0)),
    ]
    .into_iter()
    .collect();
    let fields: Compound = [
        ("version", Tag::Int(storage)),
        ("DataVersion", Tag::Int(version)),
        ("LevelName", Tag::String("Fixture".into())),
        ("Version", Tag::Compound(release)),
        ("GameType", Tag::Int(1)),
        ("custom:data", Tag::Double(0x7ff0_0000_1234_0000)),
    ]
    .into_iter()
    .collect();
    [
        ("Data", Tag::Compound(fields)),
        ("custom:root", Tag::Long(i64::MIN)),
    ]
    .into_iter()
    .collect()
}

fn current() -> LevelMetadata {
    LevelMetadata::from_nbt(fixture(DATA_VERSION, DATA_VERSION, "main", ANVIL_VERSION)).unwrap()
}

#[test]
fn backup_inspection_does_not_modify_or_restore_the_original() {
    let dir = Fixture::new();
    let primary = dir.0.join("level.dat");
    let backup = dir.0.join("level.dat_old");
    let original = current();
    original.write_new(&backup).unwrap();
    let bytes = fs::read(&backup).unwrap();
    for bad in [
        None,
        Some(&[0u8, 1, 2][..]),
        Some(&bytes[..bytes.len() - 4]),
    ] {
        if let Some(contents) = bad {
            fs::write(&primary, contents).unwrap();
        }
        let save = LevelSave::inspect(&dir.0).unwrap();
        assert_eq!(save.source, LevelSource::Backup);
        assert!(save.primary_error.is_some());
        assert_eq!(save.metadata.as_nbt(), original.as_nbt());
        assert_eq!(fs::read(&primary).ok().as_deref(), bad);
        assert_eq!(fs::read(&backup).unwrap(), bytes);
        assert!(!dir.0.join("session.lock").exists());
    }
    fs::write(&backup, b"broken").unwrap();
    let error = LevelSave::inspect(&dir.0).unwrap_err();
    assert!(error.to_string().contains("level.dat_old"));
}

#[test]
fn unsupported_versions_remain_inspectable_but_cannot_be_exported() {
    let dir = Fixture::new();
    current().write_new(dir.0.join("level.dat_old")).unwrap();
    let v = DATA_VERSION;
    for (version, id, series, storage, expected) in [
        (v - 1, v - 1, "main", ANVIL_VERSION, Compatibility::Older),
        (v + 1, v + 1, "main", ANVIL_VERSION, Compatibility::Newer),
        (v, v + 1, "main", ANVIL_VERSION, Compatibility::Newer),
        (v, v - 1, "main", ANVIL_VERSION, Compatibility::Inconsistent),
        (
            v,
            v,
            "alternate",
            ANVIL_VERSION,
            Compatibility::DifferentSeries,
        ),
        (
            v,
            v,
            "main",
            MCREGION_VERSION,
            Compatibility::ConversionRequired,
        ),
    ] {
        let raw = fixture(version, id, series, storage);
        let compressed = Compression::Gzip
            .encode(&nbt::write_file(&raw).unwrap())
            .unwrap();
        fs::write(dir.0.join("level.dat"), compressed).unwrap();
        let save = LevelSave::inspect(&dir.0).unwrap();
        assert_eq!(save.source, LevelSource::Primary);
        assert_eq!(save.metadata.compatibility(), expected);
        assert!(save.metadata.require_current().is_err());
        assert!(save.metadata.write_new(dir.0.join("copy")).is_err());
        assert!(!dir.0.join("copy").exists());
    }
}

#[test]
fn future_schema_cannot_hide_behind_a_current_backup() {
    let dir = Fixture::new();
    let file = dir.0.join("level.dat");
    current().write_new(dir.0.join("level.dat_old")).unwrap();
    assert_eq!(
        current().write_new(&file).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    let mut raw = fixture(DATA_VERSION + 1, DATA_VERSION + 1, "main", ANVIL_VERSION);
    let Some(Tag::Compound(fields)) = raw.get_mut("Data") else {
        unreachable!()
    };
    fields.insert("spawn", Tag::String("future".into()));
    fs::write(
        file,
        Compression::Gzip
            .encode(&nbt::write_file(&raw).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        LevelSave::inspect(&dir.0).unwrap_err().kind(),
        ErrorKind::Unsupported
    );
}

#[test]
fn current_metadata_roundtrips_custom_fields_and_rejects_overwrite() {
    let dir = Fixture::new();
    let file = dir.0.join("level.dat");
    let mut metadata = current();
    metadata.require_current().unwrap();
    assert!(metadata.initialized && metadata.allow_commands);
    assert_eq!(metadata.difficulty, "normal");
    assert_eq!(metadata.spawn, Spawn::default());
    metadata.set_name("Renamed");
    metadata.set_game_time(800);
    let spawn = Spawn {
        dimension: "example:caves/frozen".into(),
        pos: [-1, 60, 34],
        yaw: 70.5,
        pitch: 89.0,
    };
    metadata.set_spawn(spawn.clone()).unwrap();
    assert!(
        metadata
            .set_spawn(Spawn {
                pitch: f32::NAN,
                ..spawn.clone()
            })
            .is_err()
    );
    metadata.write_new(&file).unwrap();
    let old = fs::read(&file).unwrap();
    let level = LevelSave::inspect(&dir.0).unwrap();
    assert_eq!(level.source, LevelSource::Primary);
    assert_eq!(level.metadata.name, "Renamed");
    assert_eq!(level.metadata.spawn, spawn);
    assert_eq!(level.metadata.paper_spawn_dimension, spawn.dimension);
    assert_eq!(level.metadata.game_time, 800);
    assert_eq!(level.metadata.as_nbt(), metadata.as_nbt());
    assert_eq!(
        level.metadata.as_nbt().get("custom:root"),
        Some(&Tag::Long(i64::MIN))
    );
    assert_eq!(
        current().write_new(&file).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(
        current()
            .write_new(dir.0.join("level.dat_old"))
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&file).unwrap(), old);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn declared_dimensions_and_missing_or_corrupt_generator_settings_are_distinct() {
    let dir = Fixture::new();
    let overworld = dimension_path(&dir.0, "overworld").unwrap();
    fs::create_dir_all(overworld.join("data/minecraft")).unwrap();
    let dimension = discover_dimensions(&dir.0).unwrap().remove(0);
    assert!(dimension.world_gen_settings().unwrap().is_none());
    let file = dimension.world_gen_settings_path();
    fs::write(&file, b"invalid").unwrap();
    assert_eq!(
        dimension.world_gen_settings().unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    let stem: Compound = [
        ("type", Tag::String("minecraft:overworld".into())),
        ("generator", Tag::Compound(Compound::new())),
    ]
    .into_iter()
    .collect();
    for key in ["mod:sky", "overworld"] {
        let dimensions: Compound = [(key, Tag::Compound(stem.clone()))].into_iter().collect();
        let data: Compound = [
            ("dimensions", Tag::Compound(dimensions)),
            ("seed", Tag::Long(i64::MIN)),
        ]
        .into_iter()
        .collect();
        let root: Compound = [("data", Tag::Compound(data)), ("custom", Tag::Int(17))]
            .into_iter()
            .collect();
        fs::write(
            &file,
            Compression::Gzip
                .encode(&nbt::write_file(&root).unwrap())
                .unwrap(),
        )
        .unwrap();
        if key == "overworld" {
            let settings = dimension.world_gen_settings().unwrap().unwrap();
            assert_eq!(settings.seed, i64::MIN);
            assert_eq!(settings.dimensions, ["minecraft:overworld"]);
            assert!(settings.generate_structures && !settings.bonus_chest);
            assert_eq!(settings.as_nbt(), &root);
        } else {
            assert_eq!(
                dimension.world_gen_settings().unwrap_err().kind(),
                ErrorKind::InvalidData
            );
        }
    }
}

#[test]
fn paper_spawn_is_local_and_canvas_distances_accept_legacy_unset() {
    let spawn: Compound = [
        ("pos", Tag::IntArray(vec![-11, 72, -19])),
        ("yaw", Tag::Float(180_f32.to_bits())),
        ("pitch", Tag::Float(0)),
    ]
    .into_iter()
    .collect();
    let difficulty: Compound = [
        ("difficulty", Tag::String("hard".into())),
        ("hardcore", Tag::Byte(1)),
        ("locked", Tag::Byte(0)),
    ]
    .into_iter()
    .collect();
    let distances: Compound = [
        ("ViewDistance", Tag::Int(-1)),
        ("SimulationDistance", Tag::Int(0)),
    ]
    .into_iter()
    .collect();
    let data: Compound = [
        ("spawn", Tag::Compound(spawn)),
        ("game_time", Tag::Long(4321)),
        ("game_type", Tag::Int(99)),
        ("initialized", Tag::Byte(1)),
        ("Canvas.Distance", Tag::Compound(distances)),
        ("difficulty_settings", Tag::Compound(difficulty)),
    ]
    .into_iter()
    .collect();
    let root: Compound = [("data", Tag::Compound(data))].into_iter().collect();
    let overrides = LevelOverrides::from_nbt("example:caves/frozen", root.clone()).unwrap();
    assert_eq!(overrides.spawn.dimension, "example:caves/frozen");
    assert_eq!(overrides.spawn.yaw, -180.0);
    assert_eq!(overrides.view_distance, None);
    assert_eq!(overrides.simulation_distance, Some(0));
    assert_eq!(overrides.view_distance_or(17), 17);
    assert_eq!(overrides.simulation_distance_or(8), 8);
    assert_eq!(overrides.game_type, 0);
    assert_eq!(overrides.as_nbt(), &root);
}

#[test]
fn dimension_paths_follow_26_3_namespace_layout_and_reject_escapes() {
    let dir = Fixture::new();
    for id in [
        "minecraft:overworld",
        "minecraft:the_nether",
        "mod:sky/islands",
    ] {
        let path = dimension_path(&dir.0, id).unwrap();
        fs::create_dir_all(path.join("region")).unwrap();
        fs::create_dir_all(path.join("data/minecraft")).unwrap();
    }
    fs::create_dir_all(dir.0.join("DIM-1/region")).unwrap();
    assert_eq!(
        dimension_path(&dir.0, "overworld").unwrap(),
        dir.0.join("dimensions/minecraft/overworld")
    );
    let dimensions = discover_dimensions(&dir.0).unwrap();
    assert_eq!(
        dimensions.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        [
            "minecraft:overworld",
            "minecraft:the_nether",
            "mod:sky/islands"
        ]
    );
    assert!(dimensions.iter().all(|d| d.region_dir().is_dir()));
    for id in [
        "../escape",
        "..:path",
        "example:../../escape",
        "X:test",
        "a:/abs",
        "/",
        "a:b//c",
        "a:b:c",
        "test:windows\\file",
    ] {
        assert!(dimension_path(&dir.0, id).is_err(), "{id}");
    }
}

#[cfg(unix)]
#[test]
fn symlink_metadata_and_dimension_paths_are_refused() {
    use std::os::unix::fs::symlink;
    let dir = Fixture::new();
    current().write_new(dir.0.join("level.dat_old")).unwrap();
    symlink("level.dat_old", dir.0.join("level.dat")).unwrap();
    assert_eq!(
        LevelSave::inspect(&dir.0).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    fs::create_dir_all(dir.0.join("dimensions/test")).unwrap();
    symlink(&dir.0, dir.0.join("dimensions/test/outside")).unwrap();
    assert!(discover_dimensions(&dir.0).is_err());
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn probing_never_drops_an_active_lock_or_rewrites_the_marker() {
    let dir = Fixture::new();
    assert!(!SessionLock::is_locked(&dir.0).unwrap());
    let guard = SessionLock::create_new(&dir.0).unwrap();
    for _ in 0..3 {
        assert!(SessionLock::is_locked(&dir.0).unwrap());
        assert_eq!(
            SessionLock::try_existing(&dir.0).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
    }
    assert_eq!(
        current()
            .write_new(dir.0.join("level.dat"))
            .unwrap_err()
            .kind(),
        ErrorKind::WouldBlock
    );
    drop(guard);
    assert!(!SessionLock::is_locked(&dir.0).unwrap());
    assert_eq!(
        fs::read(dir.0.join("session.lock")).unwrap(),
        "☃".as_bytes()
    );
    let _guard = SessionLock::try_existing(&dir.0).unwrap();
    assert!(SessionLock::is_locked(&dir.0).unwrap());
}

#[cfg(any(target_os = "linux", windows))]
#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn java_and_rust_respect_locks_and_read_each_others_metadata() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let dir = Fixture::new();
    let rust = dir.0.join("rust");
    let java = dir.0.join("java");
    fs::create_dir(&rust).unwrap();
    let guard = SessionLock::create_new(&rust).unwrap();
    let log = dir.0.join("gradle.log");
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
        "parity/level/trace.gradle",
        ":canvas-server:rustoliaLevelTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", dir.0.display()))
    .stdout(Stdio::from(stdout))
    .stderr(Stdio::from(stderr))
    .spawn()
    .expect("start Gradle wrapper");
    let start = Instant::now();
    while !dir.0.join("ready").exists() {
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
        let mut save = LevelSave::inspect(&java).unwrap();
        assert!(save.locked);
        assert_eq!(
            SessionLock::try_existing(&java).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        assert_eq!(save.source, LevelSource::Primary);
        assert_eq!(save.dimensions.len(), 4);
        let world = save.dimensions[0].world_gen_settings().unwrap().unwrap();
        assert_eq!(world.data_version, DATA_VERSION);
        assert_eq!(world.seed, -1234567890123456789);
        assert!(!world.generate_structures && world.bonus_chest);
        assert_eq!(
            world.dimensions,
            [
                "minecraft:overworld",
                "minecraft:the_end",
                "minecraft:the_nether"
            ]
        );
        assert!(save.dimensions[1].world_gen_settings().unwrap().is_none());
        assert!(save.dimensions[0].level_overrides().unwrap().is_none());
        let overrides = save.dimensions[2].level_overrides().unwrap().unwrap();
        assert_eq!(overrides.data_version, DATA_VERSION);
        assert_eq!(overrides.spawn.dimension, "minecraft:the_nether");
        assert_eq!(overrides.spawn.pos, [313, 80, -19]);
        assert_eq!(overrides.spawn.yaw, -40.5);
        assert_eq!(overrides.spawn.pitch, -4.5);
        assert_eq!(overrides.game_time, 7321);
        assert_eq!(overrides.game_type, 2);
        assert_eq!(overrides.difficulty, "easy");
        assert!(overrides.difficulty_locked && overrides.initialized && !overrides.hardcore);
        assert_eq!(overrides.view_distance_or(10), 11);
        assert_eq!(overrides.simulation_distance_or(10), 6);
        assert_eq!(save.metadata.name, "Canvas — 雪");
        assert_eq!(save.metadata.game_time, 9876543210);
        assert_eq!(save.metadata.game_type, 1);
        assert!(!save.metadata.allow_commands);
        assert_eq!(save.metadata.last_played, 1797156000123);
        assert_eq!(save.metadata.difficulty, "hard");
        assert!(save.metadata.hardcore);
        assert_eq!(save.metadata.spawn.dimension, "minecraft:the_nether");
        assert_eq!(save.metadata.spawn.pos, [-513, 67, 31]);
        assert_eq!(save.metadata.spawn.yaw, -130.5);
        assert_eq!(save.metadata.spawn.pitch, 13.25);
        assert_eq!(save.metadata.paper_spawn_dimension, "minecraft:the_end");
        save.metadata.require_current().unwrap();
        save.metadata.set_name("Rust copy");
        save.metadata.set_game_time(12345678901);
        let spawn = Spawn {
            pos: [-17, 70, 10],
            ..save.metadata.spawn.clone()
        };
        save.metadata.set_spawn(spawn).unwrap();
        save.metadata.write_new(dir.0.join("copy.dat")).unwrap();
    });
    drop(guard);
    fs::write(dir.0.join("done"), []).unwrap();
    let status = child.wait().unwrap();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
    let log = fs::read_to_string(log).unwrap();
    assert!(
        status.success() && log.lines().any(|line| line == "TRACE passed"),
        "Java verification failed:\n{log}"
    );
    assert!(!SessionLock::is_locked(&java).unwrap());
}
