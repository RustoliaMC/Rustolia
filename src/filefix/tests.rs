use super::access::{DataFixer, DataType, FileRelation, FileResourceTypes, MissingSeverity};
use super::operations::{FileFixOperations, FileFixUtil, RegexMove};
use super::runner::stage_top_level;
use super::vfs::{CopyOnWriteFileSystem, FileMove, regular};
use super::*;
use crate::chunk::DATA_VERSION;
use crate::nbt::{self, Compound, Tag};
use crate::region::ChunkPos;
use crate::storage::{Compression, RegionChunk, RegionFile, RegionPos, write_new_region};
use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Recorder(RefCell<Vec<(DataType, i32, i32)>>);

impl DataFixer for Recorder {
    fn update(&self, kind: DataType, tag: Tag, from: i32, to: i32) -> io::Result<Tag> {
        if kind == DataType::Chunk {
            let Tag::Compound(chunk) = &tag else {
                panic!("chunk compound")
            };
            let Some(Tag::Compound(context)) = chunk.get("__context") else {
                panic!("chunk fix context")
            };
            assert_eq!(
                context.get("generator"),
                Some(&Tag::String("minecraft:flat".into()))
            );
        }
        self.0.borrow_mut().push((kind, from, to));
        Ok(tag)
    }
}

fn fields(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> Compound {
    entries.into_iter().collect()
}

fn compound(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> Tag {
    Tag::Compound(fields(entries))
}

fn world_with_level(parent: &Path, data: Compound) -> io::Result<PathBuf> {
    let world = parent.join("world");
    fs::create_dir(&world)?;
    fs::write(
        world.join("level.dat"),
        nbt::encode_gzip_save(&fields([("Data", Tag::Compound(data))]))?,
    )?;
    Ok(world)
}

#[test]
fn canvas_ladder_and_cutoffs() {
    let runner = FileFixerUpper::default();
    let versions = |from, to| {
        runner
            .applicable_fixers(from, to)
            .map(FileFix::version)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        versions(4771, DATA_VERSION),
        [1493, 4772, 4772, 4772, 4772, 4772, 4773, 4899]
    );
    assert_eq!(versions(4772, DATA_VERSION), [4773, 4899]);
    assert!(versions(4773, 4898).is_empty());
    assert_eq!(versions(4773, 4899), [4899]);
    assert!(!runner.requires_file_fixing(4899));
    let mut builder = Builder::new(10);
    assert!(builder.add_fixer(FileFix::new(5, Vec::new())).is_err());
    builder.add_schema(5);
    builder.add_schema(7);
    builder.add_schema(11);
    builder.add_fixer(FileFix::new(7, Vec::new())).unwrap();
    assert!(builder.add_fixer(FileFix::new(5, Vec::new())).is_err());
    assert!(builder.add_fixer(FileFix::new(11, Vec::new())).is_err());
}

#[test]
fn cow_file_operations() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let world = dir.path().join("world");
    fs::create_dir_all(world.join("nested"))?;
    fs::create_dir_all(world.join("empty"))?;
    fs::write(world.join("nested/file"), b"old")?;
    fs::write(world.join("empty/.DS_Store"), b"")?;
    fs::write(world.join("map_42.dat"), b"map")?;
    fs::write(world.join("map_-1.dat"), b"leave")?;
    let mut cow = CopyOnWriteFileSystem::create(&world, &dir.path().join("cow"), |_| false)?;
    FileFixUtil::move_file(&mut cow, Path::new("nested"), Path::new("new"))?;
    assert_eq!(cow.read(Path::new("/new/./file"))?, b"old");
    assert_eq!(cow.read(Path::new("/new/../map_42.dat"))?, b"map");
    cow.copy_file(Path::new("/new/file"), Path::new("/new/copy"))?;
    cow.write(Path::new("/new/copy"), b"copy")?;
    cow.write(Path::new("/new/file"), b"modified")?;
    assert_eq!(fs::read(world.join("nested/file"))?, b"old");
    assert_eq!(cow.read(Path::new("new/copy"))?, b"copy");
    assert_eq!(
        cow.rename(Path::new("new/copy"), Path::new("atomic"), false, true)
            .unwrap_err()
            .kind(),
        io::ErrorKind::Unsupported
    );
    let fix = FileFix::new(
        10,
        vec![
            FileFixOperations::delete("new"),
            FileFixOperations::delete("empty"),
            FileFixOperations::move_regex(RegexMove::maps()),
        ],
    );
    fix.run_fix_operations(
        &mut cow,
        &Recorder::default(),
        &mut UpgradeProgress::default(),
    )?;
    assert!(!cow.exists(Path::new("empty")));
    assert!(cow.exists(Path::new("new")));
    assert!(cow.exists(Path::new("map_-1.dat")));
    assert_eq!(cow.read(Path::new("minecraft/maps/42.dat"))?, b"map");
    cow.close()?;
    assert!(!dir.path().join("cow").exists());
    Ok(())
}

#[test]
fn relation_discovery_and_compressed_file_access() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let world = dir.path().join("world");
    fs::create_dir(&world)?;
    let mut cow = CopyOnWriteFileSystem::create(&world, &dir.path().join("cow"), |_| false)?;
    let base = Path::new("/");
    assert_eq!(FileRelation::Dimensions.get_paths(&cow, base).len(), 3);
    cow.create_dir_all(Path::new("dimensions/mod/one/data"))?;
    assert_eq!(
        FileRelation::DimensionsData.get_paths(&cow, base),
        [PathBuf::from("/dimensions/mod/one/data")]
    );

    let fixer = Recorder::default();
    let saved = FileResourceTypes::saved_data("saved_data/game_rules", MissingSeverity::Neutral)
        .create("data/example.dat".into(), 4772);
    assert_eq!(saved.read(&cow, &fixer)?, None);
    let values = compound([("hardcore", Tag::Byte(1))]);
    saved.write(&mut cow, values.clone())?;
    assert_eq!(saved.read(&cow, &fixer)?, Some(values.clone()));
    assert_eq!(
        &cow.read(Path::new("data/example.dat"))?[..2],
        &[0x1f, 0x8b]
    );
    assert_eq!(
        saved.0.read(&cow)?.unwrap().get("DataVersion"),
        Some(&Tag::Int(4772))
    );
    let level = FileResourceTypes::level_dat().create("level.dat".into(), 4773);
    level.write(
        &mut cow,
        fields([("LevelName", Tag::String("example".into()))]),
    )?;
    let level_later = FileResourceTypes::level_dat().create("level.dat".into(), 4899);
    assert_eq!(
        level_later.read(&cow, &fixer)?.unwrap().get("LevelName"),
        Some(&Tag::String("example".into()))
    );
    assert_eq!(fixer.0.into_inner(), [(DataType::Level, 4773, 4899)]);
    let player = FileResourceTypes::player_data().create("players/data/id.dat".into(), 4772);
    player.write(&mut cow, fields([("x", Tag::Int(2))]))?;
    assert_eq!(
        player
            .read(&cow, &Recorder::default())?
            .unwrap()
            .get("DataVersion"),
        Some(&Tag::Int(4772))
    );
    Ok(())
}

#[test]
fn capability_probes_leave_no_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let caps = FileSystemCapabilities::detect(dir.path())?;
    assert!(caps.atomic_move);
    #[cfg(target_os = "linux")]
    assert!(caps.hard_links);
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    assert!(FileSystemCapabilities::detect(&dir.path().join("missing")).is_err());
    Ok(())
}

#[test]
fn cancellation_discards_staged_changes() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let data = fields([("DataVersion", Tag::Int(4000))]);
    let world = world_with_level(dir.path(), data.clone())?;
    fs::write(world.join("resources.zip"), b"pack")?;
    let mut builder = Builder::new(DATA_VERSION);
    builder.add_schema(4772);
    builder.add_fixer(fixes::resource_pack_location())?;
    let mut cancel = FileFix::new(4772, Vec::new());
    cancel.add_content_fix(|_| {
        |_, _, _, progress| {
            progress.cancel();
            Ok(())
        }
    });
    cancel.add_operation(operations::Move::new("resources.zip", "unused"));
    builder.add_fixer(cancel)?;
    let mut progress = UpgradeProgress::default();
    let result = builder
        .build()
        .fix(&world, data, &Recorder::default(), &mut progress);
    assert!(matches!(result, Err(FileFixException::Canceled)));
    assert_eq!(fs::read(world.join("resources.zip"))?, b"pack");
    assert!(!world.join("filefix").exists());
    assert!(!world.join("resourcepacks").exists());
    assert_eq!(progress.finished_operations, 2);
    Ok(())
}

#[test]
fn no_hard_link_swap_reverts_moves_on_failure() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let world = dir.path().join("world");
    let work = world.join("filefix");
    let staged = work.join("new_world");
    fs::create_dir_all(&staged)?;
    fs::write(world.join("first"), b"first")?;
    fs::write(world.join("second"), b"second")?;
    let moves = [
        FileMove {
            from: world.join("first"),
            to: staged.join("first"),
        },
        FileMove {
            from: world.join("second"),
            to: staged.join("missing").join("second"),
        },
    ];
    let caps = FileSystemCapabilities {
        atomic_move: true,
        hard_links: false,
    };
    let error = stage_top_level(
        &world,
        &work,
        &staged,
        &dir.path().join("upgraded"),
        &moves,
        caps,
    )
    .unwrap_err();
    assert!(
        matches!(error, FileFixException::Aborted { not_reverted_moves, .. } if not_reverted_moves.is_empty())
    );
    assert_eq!(fs::read(world.join("first"))?, b"first");
    assert!(!staged.join("first").exists());
    assert!(!work.join("upgrade_in_progress.json").exists());
    Ok(())
}

#[test]
fn swap_resumes_a_partially_applied_move_journal() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let world = dir.path().join("world");
    let work = world.join("filefix");
    let staged = work.join("new_world");
    fs::create_dir_all(&staged)?;
    fs::write(staged.join("first"), b"moved")?;
    fs::write(world.join("second"), b"remaining")?;
    let moves = [
        FileMove {
            from: world.join("first"),
            to: staged.join("first"),
        },
        FileMove {
            from: world.join("second"),
            to: staged.join("second"),
        },
    ];
    let journal = work.join("upgrade_in_progress.json");
    UpgradeInProgress {
        moves: moves.to_vec(),
    }
    .write(&journal, &world, &staged)?;
    assert_eq!(
        UpgradeInProgress::read(&journal, &world, &staged)?.moves,
        moves
    );
    let upgraded = dir.path().join("upgraded");
    let caps = FileSystemCapabilities {
        atomic_move: true,
        hard_links: true,
    };
    stage_top_level(&world, &work, &staged, &upgraded, &moves, caps)?;
    assert_eq!(fs::read(upgraded.join("first"))?, b"moved");
    assert_eq!(fs::read(upgraded.join("second"))?, b"remaining");
    assert!(!journal.exists());
    fs::write(
        &journal,
        br#"{"moves":[{"from":"../escape","to":"first"}]}"#,
    )?;
    assert!(UpgradeInProgress::read(&journal, &world, &staged).is_err());
    Ok(())
}

#[test]
fn full_chain_moves_files_and_extracts_nbt() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let data = fields([
        ("DataVersion", Tag::Int(4771)),
        (
            "difficulty_settings",
            compound([("hardcore", Tag::Byte(1))]),
        ),
        ("Player", compound([("Inventory", Tag::List(Vec::new()))])),
        (
            "game_rules",
            compound([("minecraft:spectators_generate_chunks", Tag::Byte(0))]),
        ),
        (
            "world_border",
            compound([("center_x", Tag::Double(80.0_f64.to_bits()))]),
        ),
        (
            "scheduled_events",
            Tag::List(vec![compound([("Name", Tag::String("test".into()))])]),
        ),
    ]);
    let world = world_with_level(dir.path(), data.clone())?;
    for path in ["data", "stats", "DIM-1/region", "generated/test/structures"] {
        fs::create_dir_all(world.join(path))?;
    }
    for path in [
        "resources.zip",
        "data/map_9.dat",
        "data/command_storage_mod.dat",
        "data/villages.dat",
        "stats/player.json",
        "DIM-1/region/r.0.0.mca",
        "generated/test/structures/example.nbt",
        "level.dat_old",
    ] {
        fs::write(world.join(path), path)?;
    }
    let mut progress = UpgradeProgress::default();
    let result =
        FileFixerUpper::default().fix(&world, data, &Recorder::default(), &mut progress)?;
    assert_eq!(result.get("DataVersion"), Some(&Tag::Int(DATA_VERSION)));
    assert_eq!(
        result.get("singleplayer_uuid"),
        Some(&Tag::IntArray(vec![0; 4]))
    );
    assert!(result.get("world_border").is_none());
    let read = |path: &str| crate::level::read_gzip(&world.join(path));
    assert_eq!(
        read("dimensions/minecraft/the_nether/data/minecraft/world_border.dat")?.get("data"),
        Some(&compound([("center_x", Tag::Double(10.0_f64.to_bits()))]))
    );
    assert_eq!(
        read("data/minecraft/game_rules.dat")?.get("data"),
        Some(&compound([(
            "minecraft:spectators_generate_chunks",
            Tag::Byte(1)
        )]))
    );
    assert!(matches!(
        read("data/minecraft/scheduled_events.dat")?.get("data"),
        Some(Tag::List(_))
    ));
    for path in [
        "resourcepacks/resources.zip",
        "data/minecraft/maps/9.dat",
        "data/mod/command_storage.dat",
        "players/stats/player.json",
        "dimensions/minecraft/the_nether/region/r.0.0.mca",
        "generated/test/structure/example.nbt",
        "players/data/00000000-0000-0000-0000-000000000000.dat",
        "session.lock",
    ] {
        assert!(regular(&world.join(path)), "{path}");
    }
    for path in ["data/villages.dat", "level.dat_old", "filefix", "DIM-1"] {
        assert!(!world.join(path).exists(), "{path}");
    }
    assert!(!dir.path().join("world OUTDATED").exists());
    assert_eq!(
        progress.events,
        [UpgradeEvent::Started, UpgradeEvent::Finished]
    );
    assert_eq!(progress.finished_operations, progress.total_operations);
    Ok(())
}

#[test]
fn legacy_structures_update_start_and_neighbor_chunks() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let data = fields([
        ("DataVersion", Tag::Int(1492)),
        ("generatorName", Tag::String("flat".into())),
    ]);
    let world = world_with_level(dir.path(), data.clone())?;
    fs::create_dir(world.join("data"))?;
    fs::create_dir(world.join("region"))?;
    let source = fields([
        ("DataVersion", Tag::Int(1492)),
        (
            "data",
            compound([(
                "Features",
                compound([(
                    "entry",
                    compound([
                        ("ChunkX", Tag::Int(31)),
                        ("ChunkZ", Tag::Int(1)),
                        ("id", Tag::String("Temple".into())),
                        (
                            "Children",
                            Tag::List(vec![compound([("id", Tag::String("TeSH".into()))])]),
                        ),
                    ]),
                )]),
            )]),
        ),
    ]);
    fs::write(
        world.join("data/Temple.dat"),
        nbt::encode_gzip_save(&source)?,
    )?;
    let old = fields([
        ("DataVersion", Tag::Int(1492)),
        ("Level", compound([("Status", Tag::String("full".into()))])),
    ]);
    let bytes = nbt::write_file(&old).map_err(io::Error::other)?;
    for x in [31, 32] {
        let chunk = ChunkPos::new(x, 1);
        let chunks = if x == 32 {
            vec![chunk, ChunkPos::new(50, 3)]
        } else {
            vec![chunk]
        };
        write_new_region(
            world.join("region"),
            chunk.into(),
            chunks.into_iter().map(|chunk| RegionChunk {
                chunk,
                timestamp: 1,
                compression: Compression::Deflate,
                bytes: &bytes,
            }),
        )?;
    }
    let fixer = Recorder::default();
    let mut lock = None;
    let mut progress = UpgradeProgress::default();
    progress.suppress_below_zero_generation = true;
    FileFixerUpper::default().fix_to(&world, data, 1493, &fixer, &mut progress, &mut lock)?;
    assert_eq!(progress.total_operations, 290);
    assert_eq!(progress.finished_operations, 290);
    for x in [31, 32, 50] {
        let pos = ChunkPos::new(x, if x == 50 { 3 } else { 1 });
        let raw = RegionFile::open(world.join("region"), RegionPos::from(pos))?
            .read(pos)?
            .unwrap();
        let nbt = nbt::read_file(&raw, nbt::Limits::default()).map_err(io::Error::other)?;
        if x == 50 {
            assert_eq!(nbt, old);
            continue;
        }
        assert_eq!(nbt.get("DataVersion"), Some(&Tag::Int(1493)));
        assert_eq!(
            nbt.get("Status"),
            Some(&Tag::String("minecraft:spawn".into()))
        );
        assert!(nbt.get("__context").is_none());
        let level = super::access::field(&nbt, "Level");
        let structures = super::access::field(&level, "Structures");
        assert_eq!(
            structures.get("References"),
            Some(&compound([(
                "Swamp_Hut",
                Tag::LongArray(vec![(1_i64 << 32) | 31])
            )]))
        );
        let starts = super::access::field(&structures, "Starts");
        assert_eq!(starts.get("Swamp_Hut").is_some(), x == 31);
    }
    Ok(())
}

#[test]
fn external_chunk_rewrite_preserves_unrelated_streams() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let world = dir.path().join("world");
    let region_dir = world.join("region");
    fs::create_dir_all(&region_dir)?;
    let mut state = 0x7070_7301_u32;
    let entropy = (0..1_100_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    let original = fields([
        ("DataVersion", Tag::Int(1493)),
        ("payload", Tag::ByteArray(entropy)),
    ]);
    let bytes = nbt::write_file(&original).map_err(io::Error::other)?;
    let center = ChunkPos::new(0, 0);
    let neighbor = ChunkPos::new(1, 0);
    let pos = RegionPos::from(center);
    write_new_region(
        &region_dir,
        pos,
        [center, neighbor].map(|chunk| RegionChunk {
            chunk,
            timestamp: 42,
            compression: Compression::Deflate,
            bytes: &bytes,
        }),
    )?;
    let untouched_sidecar = fs::read(region_dir.join("c.1.0.mcc"))?;
    let mut cow = CopyOnWriteFileSystem::create(&world, &dir.path().join("cow"), |_| false)?;
    let resource = FileResourceTypes::chunk(DataType::Chunk).create("region".into(), 1493);
    resource.update_chunk(
        &mut cow,
        &Recorder::default(),
        center,
        &Compound::new(),
        true,
        |mut tag| {
            tag.remove("payload");
            tag.insert("updated", Tag::Byte(1));
            tag
        },
    )?;
    assert!(!cow.exists(Path::new("region/c.0.0.mcc")));
    assert!(region_dir.join("c.0.0.mcc").exists());
    assert_eq!(cow.read(Path::new("region/c.1.0.mcc"))?, untouched_sidecar);

    let output = dir.path().join("rebuilt");
    fs::create_dir(&output)?;
    fs::write(
        output.join(pos.name()),
        cow.read(&Path::new("region").join(pos.name()))?,
    )?;
    fs::write(output.join("c.1.0.mcc"), untouched_sidecar)?;
    let mut updated = RegionFile::open(output, pos)?;
    assert!(!updated.entry(center)?.unwrap().external);
    assert_eq!(updated.entry(neighbor)?.unwrap().timestamp, 42);
    assert_eq!(updated.read(neighbor)?.unwrap(), bytes);
    let got = nbt::read_file(&updated.read(center)?.unwrap(), nbt::Limits::default())
        .map_err(io::Error::other)?;
    assert_eq!(got.get("updated"), Some(&Tag::Byte(1)));
    Ok(())
}

#[test]
fn failed_revert_keeps_the_journal_and_reports_the_lost_move() -> Result<(), FileFixException> {
    let dir = tempfile::tempdir()?;
    let world = dir.path().join("world");
    let work = world.join("filefix");
    let staged = work.join("new_world");
    fs::create_dir_all(&staged)?;
    fs::write(staged.join("good"), b"preserved")?;
    let failed = FileMove {
        from: world.join("lost"),
        to: staged.join("lost"),
    };
    let moves = [
        FileMove {
            from: world.join("good"),
            to: staged.join("good"),
        },
        failed.clone(),
    ];
    let journal = work.join("upgrade_in_progress.json");
    UpgradeInProgress {
        moves: moves.to_vec(),
    }
    .write(&journal, &world, &staged)?;
    let caps = FileSystemCapabilities {
        atomic_move: true,
        hard_links: false,
    };
    let error = stage_top_level(
        &world,
        &work,
        &staged,
        &dir.path().join("upgraded"),
        &moves,
        caps,
    )
    .unwrap_err();
    assert!(
        matches!(error, FileFixException::Aborted { not_reverted_moves, .. } if not_reverted_moves == [failed])
    );
    assert_eq!(fs::read(world.join("good"))?, b"preserved");
    assert!(regular(&journal));
    Ok(())
}
