#![forbid(unsafe_code)]
#![cfg(all(target_os = "linux", target_env = "gnu"))]

use rustolia::{
    chunk::ChunkData,
    level::{LevelSave, LevelSource, SessionLock, WorldGenSettings, upgrade_world_save},
    nbt::{self, Compound, Limits, Tag},
    region::ChunkPos,
    storage::{Compression, RegionChunk, RegionFile, RegionPos, write_new_region},
};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

const CURRENT: i32 = 5023;
const ZERO: ChunkPos = ChunkPos::new(0, 0);

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let world = temporary.path().join("world");
    fs::create_dir(&world).unwrap();
    (temporary, world)
}

fn snbt(text: &str) -> Compound {
    nbt::snbt::compound(text).unwrap()
}

fn write_tag(path: impl AsRef<Path>, data: &Compound, compression: Compression) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        compression.encode(&nbt::write_file(data).unwrap()).unwrap(),
    )
    .unwrap();
}

fn write_level(world: &Path, version: i32) {
    let mut root = snbt(
        r#"{
            extra:"preserve me",
            Data:{
                version:19133, LevelName:"Legacy point", RandomSeed:123L,
                generatorName:"default", generatorVersion:1, MapFeatures:1b,
                Time:100L, DayTime:184L, Difficulty:3b, DifficultyLocked:1b,
                SpawnX:3, SpawnY:65, SpawnZ:-9, GameRules:{doFireTick:"false"}
            }
        }"#,
    );
    let Some(Tag::Compound(data)) = root.get_mut("Data") else {
        unreachable!();
    };
    data.insert("DataVersion", Tag::Int(version));
    write_tag(world.join("level.dat"), &root, Compression::Gzip);
}

fn write_region(path: &Path, tags: &[(ChunkPos, Compound)]) {
    fs::create_dir_all(path).unwrap();
    let raw: Vec<_> = tags
        .iter()
        .map(|(_, root)| nbt::write_file(root).unwrap())
        .collect();
    write_new_region(
        path,
        ZERO.into(),
        tags.iter()
            .zip(&raw)
            .map(|((chunk, _), bytes)| RegionChunk {
                chunk: *chunk,
                timestamp: 42,
                compression: Compression::Deflate,
                bytes,
            }),
    )
    .unwrap();
}

fn read_tag(path: impl AsRef<Path>) -> Compound {
    let path = path.as_ref();
    let mut bytes = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    if bytes.starts_with(&[0x1f, 0x8b]) {
        bytes = Compression::Gzip.decode(&bytes, 100 * 1024 * 1024).unwrap();
    }
    nbt::read_file(&bytes, Limits::uncompressed()).unwrap()
}

fn read_region(path: impl AsRef<Path>, pos: ChunkPos) -> Compound {
    let mut input = RegionFile::open(path, RegionPos::from(pos)).unwrap();
    nbt::read_file(&input.read(pos).unwrap().unwrap(), Limits::uncompressed()).unwrap()
}

fn compound<'a>(tag: &'a Compound, key: &str) -> &'a Compound {
    match tag.get(key) {
        Some(Tag::Compound(value)) => value,
        value => panic!("expected compound {key}, got {value:?}"),
    }
}

fn first<'a>(tag: &'a Compound, key: &str) -> &'a Compound {
    match tag.get(key) {
        Some(Tag::List(list)) => match &list[0] {
            Tag::Compound(value) => value,
            value => panic!("expected compound list item, got {value:?}"),
        },
        value => panic!("expected list {key}, got {value:?}"),
    }
}

fn snapshot(path: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(base: &Path, path: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                visit(base, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(base).unwrap().to_owned(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(path, path, &mut files);
    files
}

fn assert_current(tag: &Compound) {
    assert_eq!(tag.get("DataVersion"), Some(&Tag::Int(CURRENT)));
}

#[test]
fn upgrade_world_cli_reports_the_source_and_publishes_the_upgraded_save() {
    let (_parent, world) = fixture();
    write_level(&world, 99);
    fs::rename(world.join("level.dat"), world.join("level.dat_old")).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rustolia"))
        .arg("upgrade-world")
        .arg(&world)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("Upgraded \"Legacy point\" | level.dat_old | data version {CURRENT}\n")
    );
    assert_current(compound(&read_tag(world.join("level.dat")), "Data"));
}

#[test]
fn upgrade_world_cli_rejects_future_metadata_without_publishing() {
    let (parent, world) = fixture();
    write_level(&world, CURRENT + 1);
    let before = snapshot(parent.path());
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rustolia"))
        .arg("upgrade-world")
        .arg(&world)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("Cannot upgrade world"), "{error}");
    assert!(
        error.contains(&format!("DataVersion {} exceeds {CURRENT}", CURRENT + 1)),
        "{error}"
    );
    assert_eq!(snapshot(parent.path()), before);
}

#[test]
fn upgrades_every_save_store_and_reruns_without_changes() {
    let (parent, world) = fixture();
    write_level(&world, 99);
    let mut level = read_tag(world.join("level.dat"));
    let Some(Tag::Compound(data)) = level.get_mut("Data") else {
        unreachable!()
    };
    data.insert("Player", Tag::Compound(snbt(
        r#"{UUIDMost:4294967298L,UUIDLeast:12884901892L,Inventory:[{id:35s,Count:1b,Damage:14s}]}"#,
    )));
    write_tag(world.join("level.dat"), &level, Compression::Gzip);
    let legacy = snapshot(&world);

    let mut terrain = snbt(
        r#"{DataVersion:99,Level:{xPos:0,zPos:0,TerrainPopulated:1b,LightPopulated:1b,TileEntities:[],Entities:[],Sections:[{Y:0b}]}}"#,
    );
    let Some(Tag::Compound(chunk)) = terrain.get_mut("Level") else {
        unreachable!()
    };
    let Some(Tag::List(sections)) = chunk.get_mut("Sections") else {
        unreachable!()
    };
    let Tag::Compound(section) = &mut sections[0] else {
        unreachable!()
    };
    section.insert("Blocks", Tag::ByteArray(vec![1; 4096]));
    section.insert("Data", Tag::ByteArray(vec![0; 2048]));
    write_region(&world.join("region"), &[(ZERO, terrain)]);
    write_region(
        &world.join("entities"),
        &[(
            ZERO,
            snbt(
                r#"{DataVersion:99,Position:[I;0,0],Entities:[{id:"Pig",ActiveEffects:[{Id:1b,Duration:300}]}]}"#,
            ),
        )],
    );
    write_region(
        &world.join("poi"),
        &[(
            ZERO,
            snbt(
                r#"{DataVersion:99,"0":[{type:"minecraft:bee_hive",pos:[I;1,2,3],free_tickets:1},{type:"minecraft:nitwit",pos:[I;4,5,6],free_tickets:1}]}"#,
            ),
        )],
    );
    write_tag(
        world.join("playerdata/player.dat"),
        &snbt("{DataVersion:99,Inventory:[{id:35s,Count:2b,Damage:14s}],Dimension:-1}"),
        Compression::Gzip,
    );
    write_tag(
        world.join("data/idcounts.dat"),
        &snbt("{DataVersion:99,map:17s}"),
        Compression::Gzip,
    );
    write_tag(
        world.join("saved_data/random_sequences.dat"),
        &snbt("{DataVersion:99,data:{custom:[L;15L,37L]}}"),
        Compression::None,
    );
    write_tag(
        world.join("data/scoreboard.dat"),
        &snbt(r#"{DataVersion:99,data:{DisplaySlots:{slot_1:"demo"}}}"#),
        Compression::Gzip,
    );

    let original = snapshot(&world);
    let level = upgrade_world_save(&world).unwrap();
    assert_eq!(level.data_version, CURRENT);
    assert_eq!(level.name, "Legacy point");
    assert_eq!(level.difficulty, "hard");
    assert!(level.difficulty_locked);
    assert_eq!(level.spawn.pos, [3, 65, -9]);
    assert_eq!(
        level.as_nbt().get("extra"),
        Some(&Tag::String("preserve me".into()))
    );

    let generator = WorldGenSettings::from_nbt(read_tag(
        world.join("data/minecraft/world_gen_settings.dat"),
    ))
    .unwrap();
    assert_eq!(generator.data_version, CURRENT);
    assert_eq!(generator.seed, 123);
    let clocks = read_tag(world.join("data/minecraft/world_clocks.dat"));
    assert_current(&clocks);
    assert_eq!(
        compound(compound(&clocks, "data"), "minecraft:overworld").get("total_ticks"),
        Some(&Tag::Long(184))
    );
    let rules = read_tag(world.join("data/minecraft/game_rules.dat"));
    assert_eq!(
        compound(&rules, "data").get("minecraft:fire_spread_radius_around_player"),
        Some(&Tag::Int(0))
    );

    let dimension = world.join("dimensions/minecraft/overworld");
    let terrain = read_region(dimension.join("region"), ZERO);
    assert_current(&terrain);
    let palette = match compound(first(&terrain, "sections"), "block_states").get("palette") {
        Some(Tag::List(entries)) => entries,
        other => panic!("expected block_states.palette list, got {other:?}"),
    };
    assert!(
        palette.iter().any(|entry| matches!(
            entry,
            Tag::Compound(map) if map.get("id") == Some(&Tag::String("minecraft:stone".into()))
        )),
        "expected minecraft:stone in upgraded V5023 palette: {palette:?}"
    );
    ChunkData::from_nbt(terrain).unwrap();

    let entities = read_region(dimension.join("entities"), ZERO);
    assert_current(&entities);
    let pig = first(&entities, "Entities");
    assert_eq!(pig.get("id"), Some(&Tag::String("minecraft:pig".into())));
    assert!(pig.get("ActiveEffects").is_none());
    assert_eq!(
        first(pig, "active_effects").get("id"),
        Some(&Tag::String("minecraft:speed".into()))
    );

    let poi = read_region(dimension.join("poi"), ZERO);
    assert_current(&poi);
    let section = compound(compound(&poi, "Sections"), "0");
    assert_eq!(
        first(section, "Records").get("type"),
        Some(&Tag::String("minecraft:beehive".into()))
    );
    assert!(matches!(section.get("Records"), Some(Tag::List(records)) if records.len() == 1));
    let player = read_tag(world.join("players/data/player.dat"));
    assert_current(&player);
    let stack = first(&player, "Inventory");
    assert_eq!(
        stack.get("id"),
        Some(&Tag::String("minecraft:red_wool".into()))
    );
    assert_eq!(stack.get("count"), Some(&Tag::Int(2)));
    let embedded = read_tag(world.join("players/data/00000001-0000-0002-0000-000300000004.dat"));
    assert_current(&embedded);
    assert_eq!(
        first(&embedded, "Inventory").get("id"),
        Some(&Tag::String("minecraft:red_wool".into()))
    );

    let index = read_tag(world.join("data/minecraft/maps/last_id.dat"));
    assert_current(&index);
    assert_eq!(compound(&index, "data").get("map"), Some(&Tag::Short(17)));
    let random = read_tag(world.join("saved_data/random_sequences.dat"));
    assert_current(&random);
    assert_eq!(
        compound(compound(&random, "data"), "sequences").get("custom"),
        Some(&Tag::LongArray(vec![15, 37]))
    );
    let scoreboard = read_tag(world.join("data/minecraft/scoreboard.dat"));
    assert_current(&scoreboard);
    assert_eq!(
        compound(compound(&scoreboard, "data"), "DisplaySlots").get("sidebar"),
        Some(&Tag::String("demo".into()))
    );

    let backup = parent.path().join("world.upgrade-backup");
    let mut backed_up = snapshot(&backup);
    backed_up.remove(Path::new("session.lock"));
    assert_eq!(backed_up, original);
    assert_eq!(
        fs::read(world.join("level.dat_old")).unwrap(),
        legacy[Path::new("level.dat")]
    );
    let current = snapshot(&world);
    upgrade_world_save(&world).unwrap();
    assert_eq!(snapshot(&world), current);
    assert_eq!(
        snapshot(&backup).get(Path::new("level.dat")),
        original.get(Path::new("level.dat"))
    );
}

#[test]
fn rejects_any_future_version_before_touching_the_save() {
    for file in [
        "level.dat",
        "playerdata/future.dat",
        "data/scoreboard.dat",
        "region",
    ] {
        let (parent, world) = fixture();
        write_level(&world, if file == "level.dat" { 5024 } else { 99 });
        if file == "region" {
            write_region(&world.join(file), &[(ZERO, snbt("{DataVersion:5024}"))]);
        } else if file != "level.dat" {
            write_tag(
                world.join(file),
                &snbt("{DataVersion:5024L}"),
                Compression::Gzip,
            );
        }
        if file == "level.dat" {
            fs::copy(world.join("level.dat"), world.join("level.dat_old")).unwrap();
            write_level(&world, 99);
            fs::rename(world.join("level.dat"), world.join("legacy")).unwrap();
            fs::rename(world.join("level.dat_old"), world.join("level.dat")).unwrap();
            fs::rename(world.join("legacy"), world.join("level.dat_old")).unwrap();
        }
        let before = snapshot(&world);
        let result = upgrade_world_save(&world).unwrap_err();
        assert_eq!(
            result.kind(),
            io::ErrorKind::Unsupported,
            "{file}: {result}"
        );
        assert_eq!(snapshot(&world), before);
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1);
    }
}

#[test]
fn corruption_before_publication_leaves_the_world_untouched() {
    for file in [
        "level.dat",
        "playerdata/player.dat",
        "saved_data/scoreboard.dat",
        "poi/r.0.0.mca",
    ] {
        let (parent, world) = fixture();
        write_level(&world, 99);
        let path = world.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, [0x1f, 0x8b, 8]).unwrap();
        let before = snapshot(&world);
        assert!(upgrade_world_save(&world).is_err(), "{file}");
        assert_eq!(snapshot(&world), before);
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1);
    }
}

#[test]
fn recovers_from_old_metadata_and_an_interrupted_publication() {
    let (parent, world) = fixture();
    write_level(&world, 99);
    let old = fs::read(world.join("level.dat")).unwrap();
    fs::rename(world.join("level.dat"), world.join("level.dat_old")).unwrap();
    fs::write(world.join("level.dat"), [0x1f, 0x8b, 8]).unwrap();
    let pending = parent.path().join("world.upgrade-backup");
    fs::create_dir(&pending).unwrap();
    fs::write(pending.join(".upgrade-ready"), b"Rustolia world upgrade\n").unwrap();

    upgrade_world_save(&world).unwrap();
    let inspected = LevelSave::inspect(&world).unwrap();
    assert_eq!(inspected.source, LevelSource::Primary);
    assert_eq!(inspected.metadata.data_version, CURRENT);
    assert_eq!(fs::read(world.join("level.dat_old")).unwrap(), old);
    assert_eq!(
        fs::read(pending.join("level.dat")).unwrap(),
        [0x1f, 0x8b, 8]
    );
    fs::write(world.join(".upgrade-ready"), b"Rustolia world upgrade\n").unwrap();
    upgrade_world_save(&world).unwrap();
    assert!(!world.join(".upgrade-ready").exists());
}

#[test]
fn refuses_to_upgrade_a_save_with_an_active_session() {
    let (parent, world) = fixture();
    write_level(&world, 99);
    let _lock = SessionLock::create_new(&world).unwrap();
    let before = snapshot(&world);
    assert_eq!(
        upgrade_world_save(&world).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(snapshot(&world), before);
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1);
}
