//! The CLI is exercised offline and only with generated fixtures.
#![cfg(target_os = "linux")]

use rustolia::auxiliary::Auxiliary;
use rustolia::chunk::DATA_VERSION;
use rustolia::experience::Orb;
use rustolia::level::{self, ANVIL_VERSION, LevelMetadata, Spawn};
use rustolia::nbt::{self, Compound, Tag};
use rustolia::region::ChunkPos;
use rustolia::storage::{self, Compression};
use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn migrate_ground_cli_changes_only_the_stopped_copy_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("source");
    let target = dir.path().join("copy");
    let region = level::dimension_path(&original, "minecraft:overworld")
        .unwrap()
        .join("region");
    fs::create_dir_all(&region).unwrap();
    let version: Compound = [
        ("Id", Tag::Int(DATA_VERSION)),
        ("Series", Tag::String("main".into())),
    ]
    .into_iter()
    .collect();
    let data: Compound = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("version", Tag::Int(ANVIL_VERSION)),
        ("Version", Tag::Compound(version)),
    ]
    .into_iter()
    .collect();
    let mut metadata =
        LevelMetadata::from_nbt([("Data", Tag::Compound(data))].into_iter().collect()).unwrap();
    metadata
        .set_spawn(Spawn {
            pos: [-7, 64, 8],
            ..Default::default()
        })
        .unwrap();
    metadata.write_new(original.join("level.dat")).unwrap();
    let pos = ChunkPos::new(-1, 0);
    storage::write_new_chunks(
        &region,
        pos.into(),
        &[storage::flat_chunk(pos)],
        Compression::Deflate,
        1,
    )
    .unwrap();
    let terrain = fs::read(region.join("r.-1.0.mca")).unwrap();
    let orb = Orb::new(1, [42; 16], 307, [-6.5, 64., 8.5], [0.; 3])
        .unwrap()
        .to_nbt()
        .unwrap();
    let data: Compound = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("Format", Tag::String("Rustolia ground items v1".into())),
        ("Entities", Tag::List(vec![Tag::Compound(orb.clone())])),
    ]
    .into_iter()
    .collect();
    let legacy = Compression::Gzip
        .encode(&nbt::write_file(&data).unwrap())
        .unwrap();
    let cli = |path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_rustolia"))
            .arg("migrate-ground")
            .arg(path)
            .output()
            .unwrap()
    };
    assert!(!cli(&original).status.success());
    level::copy_world(&original, &target).unwrap();
    fs::write(target.join("rustolia.items.dat"), &legacy).unwrap();
    for line in ["Migrated 1 ground", "No legacy ground"] {
        let result = cli(&target);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains(line));
    }
    assert!(!target.join("rustolia.items.dat").exists());
    assert_eq!(
        fs::read(target.join("rustolia.items.dat.migrated")).unwrap(),
        legacy
    );
    let edit = Auxiliary::open_disposable(&target, "minecraft:overworld").unwrap();
    let entities = edit.entities(pos).unwrap().unwrap();
    assert_eq!(entities.entity_count(), 1);
    assert_eq!(entities.record_nbt([42; 16]), Some(&orb));
    assert!(!region.with_file_name("entities").exists());
    assert_eq!(fs::read(region.join("r.-1.0.mca")).unwrap(), terrain);
}
