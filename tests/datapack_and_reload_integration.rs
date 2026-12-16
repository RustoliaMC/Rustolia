#![forbid(unsafe_code)]

use flate2::{Compression, Crc, write::DeflateEncoder};
use rustolia::{
    chunk::{BlockState, DATA_VERSION},
    config::{ConfigChange, ConfigReloader},
    datapack::{DataPackOverlay, MAX_ENTRY_BYTES, PackDiagnosticKind},
    nbt::{self, Compound, Limits, Tag},
    paper_config_runtime::configuration::WorldContext,
    play::WorldAccess,
    properties::ServerProperties,
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    storage::{RegionFile, flat_chunk},
};
use serde_json::json;
use std::{
    fs, io,
    io::Write,
    path::Path,
    sync::{Arc, Barrier, mpsc::TrySendError},
    thread,
    time::Duration,
};

fn put(root: &Path, path: &str, contents: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[test]
fn reload_publishes_all_documents_and_derived_settings_in_one_generation() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let context = |key: &str, world: &str| WorldContext {
        key: key.parse().unwrap(),
        directory: root.join(world),
        spigot: Default::default(),
    };
    let live = ConfigReloader::new(
        root,
        [
            context("minecraft:overworld", "world"),
            context("minecraft:the_nether", "nether"),
        ],
        registry,
        ServerProperties::from_bytes(b"").unwrap(),
    )
    .load()
    .unwrap();
    let baseline = live.snapshot();
    assert!(
        baseline.dimensions["minecraft:overworld"]
            .anti_xray
            .is_none()
    );
    let documents = [
        (
            "config/canvas-server.yml",
            "# server settings\r\n_version: 1\r\nlogs: {strip-ansi: true, custom-key: 'keep'}\r\nregion-scheduler: {default-tick-rate: 30.5, overloaded-log-millis: 2000}\r\nautosave: {autosave-frequency: '30s'}\r\n",
        ),
        (
            "config/canvas-worlds.yml",
            "# canvas defaults\nentities: {fast-orbs: true}\nfuture: true\n",
        ),
        (
            "config/paper-global.yml",
            "# global\n_version: 31\nwatchdog: {timeout-seconds: 25}\nfuture-paper: {abc: 'keep'}\n",
        ),
        (
            "config/paper-world-defaults.yml",
            "# paper defaults\n_version: 31\nanticheat: {anti-xray: {enabled: false}}\nunknown-default: yay\n",
        ),
        (
            "world/paper-world.yml",
            "# paper world\n_version: 31\nanticheat: {anti-xray: {enabled: true}}\nunknown-world: 1\n",
        ),
        (
            "world/canvas-patch.yml",
            "# canvas world\n_version: 1\nentities: {fast-orbs: false}\nunknown-patch: [1, 2]\n",
        ),
    ];
    for (path, body) in documents {
        put(root, path, body);
    }
    let report = live.reload().unwrap();
    assert_eq!(
        report.default_tick_rate,
        Some(ConfigChange {
            previous: 20.0,
            current: 30.5
        })
    );
    assert_eq!(report.overloaded_log_millis.unwrap().current, 2000);
    assert_eq!(
        report.autosave_interval.unwrap().current,
        Some(Duration::from_secs(30))
    );
    assert_eq!(
        report.console_strip_ansi,
        Some(ConfigChange {
            previous: false,
            current: true
        })
    );
    assert_eq!(
        report.watchdog_timeout_seconds,
        Some(ConfigChange {
            previous: Some(60.0),
            current: Some(25.0)
        })
    );
    assert_eq!(report.anti_xray_changed, ["minecraft:overworld"]);
    let active = live.snapshot();
    assert!(Arc::ptr_eq(&active, &report.snapshot));
    let dim = &active.dimensions["minecraft:overworld"];
    assert!(dim.anti_xray.is_some());
    assert!(!dim.config.canvas.entities.fast_orbs);
    assert!(
        active.dimensions["minecraft:the_nether"]
            .config
            .canvas
            .entities
            .fast_orbs
    );
    for ((path, expected), actual) in documents.into_iter().zip([
        active.config.server.original_yaml(),
        active.config.worlds.original_yaml(),
        active.config.paper.global.original_yaml(),
        active.config.paper.world_defaults.original_yaml(),
        dim.config.paper.original_yaml(),
        dim.config.canvas.original_yaml(),
    ]) {
        assert_eq!(actual, expected);
        put(root, path, actual);
    }
    let unchanged = live.reload().unwrap();
    assert!(unchanged.default_tick_rate.is_none());
    assert!(unchanged.anti_xray_changed.is_empty());
    let active = unchanged.snapshot;
    for (path, invalid, restore) in [
        ("nether/paper-world.yml", "anticheat: [oops", ""),
        ("config/paper-global.yml", "_version: 99", documents[2].1),
        (
            "config/paper-global.yml",
            "_version: 99\n_version: 31",
            documents[2].1,
        ),
        (
            "config/paper-global.yml",
            "watchdog: {timeout-seconds: -1}",
            documents[2].1,
        ),
        (
            "config/paper-world-defaults.yml",
            "_version: '31'",
            documents[3].1,
        ),
        ("world/canvas-patch.yml", "_version: 99", documents[5].1),
        (
            "world/paper-world.yml",
            "anticheat: {anti-xray: {update-radius: -1}}",
            documents[4].1,
        ),
        (
            "config/canvas-server.yml",
            "region-scheduler: {default-tick-rate: 0}",
            documents[0].1,
        ),
        (
            "config/canvas-worlds.yml",
            "entities: false",
            documents[1].1,
        ),
    ] {
        put(root, path, invalid);
        assert!(live.reload().is_err(), "accepted {path}: {invalid}");
        assert!(Arc::ptr_eq(&live.snapshot(), &active));
        put(root, path, restore);
    }
    assert_eq!(
        baseline.config.server.region_scheduler.default_tick_rate,
        20.0
    );
}

const META: &str =
    r#"{"pack":{"description":"Test pack","min_format":[121,0],"max_format":[121,1]}}"#;

#[test]
fn directory_and_zip_packs_overlay_resources_and_merge_tags() {
    let world = tempfile::tempdir().unwrap();
    let world = world.path();
    let packs = world.join("datapacks");
    let base = packs.join("base");
    put(&base, "pack.mcmeta", META);
    put(
        &base,
        "data/custom/recipe/result.json",
        r#"{"type":"minecraft:crafting_shapeless","result":{"id":"minecraft:stone"}}"#,
    );
    put(
        &base,
        "data/custom/tags/item/merged.json",
        r#"{"values":["minecraft:stone"]}"#,
    );
    put(
        &base,
        "data/custom/tags/item/nested/ref.json",
        r##"{"values":["#custom:merged","minecraft:gravel",{"id":"#custom:absent","required":false}]}"##,
    );
    put(
        &base,
        "data/custom/tags/item/replaced.json",
        r#"{"values":["minecraft:coal"]}"#,
    );
    put(
        &base,
        "data/custom/tags/item/cycle.json",
        r##"{"values":["#custom:cycle"]}"##,
    );
    let zip = [
        ("pack.mcmeta", META),
        (
            "data/custom/recipe/result.json",
            r#"{"type":"minecraft:stonecutting","result":{"id":"minecraft:diamond"}}"#,
        ),
        (
            "data/custom/tags/item/merged.json",
            r#"{"replace":false,"values":["minecraft:sand","minecraft:stone"]}"#,
        ),
        (
            "data/custom/tags/item/replaced.json",
            r#"{"replace":true,"values":["minecraft:gold_ingot"]}"#,
        ),
        (
            "data/custom/loot_table/nested/chest.json",
            r#"{"pools":[]}"#,
        ),
        (
            "data/custom/predicate/always.json",
            r#"{"condition":"minecraft:random_chance","chance":1}"#,
        ),
        (
            "data/custom/function/nested/run.mcfunction",
            "# comment\r\n\r\nsay hello \\\r\n   world\r\n$say $(name)\r",
        ),
    ];
    write_zip(
        &packs.join("high.zip"),
        zip.into_iter()
            .map(|(name, value)| (name, value.as_bytes())),
    );
    put(&packs.join("disabled"), "pack.mcmeta", META);
    put(
        &packs.join("disabled"),
        "data/custom/recipe/result.json",
        "{}",
    );

    let enabled = [
        "file/base".into(),
        "file/high.zip".into(),
        "file/disabled".into(),
    ];
    let disabled = ["file/disabled".into()];
    let loaded = DataPackOverlay::discover(world, &enabled, &disabled).unwrap();
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    assert_eq!(loaded.enabled, ["vanilla", "file/base", "file/high.zip"]);
    let overlay = loaded.overlay;
    assert_eq!(
        overlay.recipe_json("custom:result").unwrap()["result"]["id"],
        "minecraft:diamond"
    );
    assert!(overlay.recipe_json("minecraft:crafting_table").is_some());
    assert_eq!(
        overlay.loot_table_json("custom:nested/chest"),
        Some(&json!({"pools": []}))
    );
    assert_eq!(
        overlay.predicate_json("custom:always").unwrap()["chance"],
        1
    );
    assert_eq!(
        overlay.function_lines("custom:nested/run").unwrap(),
        ["say hello world", "$say $(name)"]
    );
    let resolve = |id| {
        overlay
            .resolve_tag("item", id)
            .unwrap()
            .unwrap()
            .into_iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        resolve("custom:nested/ref"),
        ["minecraft:stone", "minecraft:sand", "minecraft:gravel"]
    );
    assert_eq!(resolve("custom:replaced"), ["minecraft:gold_ingot"]);
    assert!(!resolve("minecraft:logs").is_empty());
    assert!(overlay.resolve_tag("item", "custom:cycle").is_err());

    let reverse =
        DataPackOverlay::discover(world, &[enabled[1].clone(), enabled[0].clone()], &disabled)
            .unwrap();
    assert_eq!(
        reverse.overlay.recipe_json("custom:result").unwrap()["result"]["id"],
        "minecraft:stone"
    );
}

#[test]
fn rejected_packs_leave_no_partial_resources() {
    let world = tempfile::tempdir().unwrap();
    let packs = world.path().join("datapacks");
    fs::create_dir(&packs).unwrap();
    for (file, path) in [
        ("traversal.zip", "../evil.json"),
        ("absolute.zip", "/evil.json"),
    ] {
        write_zip(
            &packs.join(file),
            [("pack.mcmeta", META.as_bytes()), (path, b"{}")],
        );
    }
    let bomb = vec![b' '; MAX_ENTRY_BYTES as usize + 1];
    write_zip(
        &packs.join("oversize.zip"),
        [
            ("pack.mcmeta", META.as_bytes()),
            ("data/custom/recipe/bomb.json", bomb.as_slice()),
        ],
    );
    put(
        &packs.join("old"),
        "pack.mcmeta",
        r#"{"pack":{"description":"Old","pack_format":18,"supported_formats":[17,18]}}"#,
    );
    put(
        &packs.join("broken"),
        "pack.mcmeta",
        r#"{"pack":{"description":"Broken","min_format":121}}"#,
    );
    let partial = packs.join("partial");
    put(&partial, "pack.mcmeta", META);
    put(&partial, "data/custom/recipe/healthy.json", "{}");
    put(&partial, "data/custom/loot_table/broken.json", "{");
    let result = DataPackOverlay::discover(world.path(), &[], &[]).unwrap();
    assert_eq!(result.enabled, ["vanilla"]);
    let diagnostics = result
        .diagnostics
        .into_iter()
        .map(|error| (error.pack_id, error.kind))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(diagnostics.len(), 6);
    assert_eq!(
        diagnostics["file/old"],
        PackDiagnosticKind::IncompatibleFormat
    );
    assert_eq!(
        diagnostics["file/broken"],
        PackDiagnosticKind::InvalidMetadata
    );
    assert_eq!(
        diagnostics["file/partial"],
        PackDiagnosticKind::InvalidResource
    );
    for file in [
        "file/traversal.zip",
        "file/absolute.zip",
        "file/oversize.zip",
    ] {
        assert_eq!(diagnostics[file], PackDiagnosticKind::InvalidArchive);
    }
    assert!(result.overlay.recipe_json("custom:healthy").is_none());
}

// A minimal deflated ZIP with separate local and central headers.
fn write_zip<'a>(path: &Path, entries: impl IntoIterator<Item = (&'a str, &'a [u8])>) {
    fn words(buffer: &mut Vec<u8>, words: &[u16]) {
        for word in words {
            buffer.extend(word.to_le_bytes());
        }
    }
    fn dwords(buffer: &mut Vec<u8>, words: &[u32]) {
        for word in words {
            buffer.extend(word.to_le_bytes());
        }
    }
    let mut file = Vec::new();
    let mut central = Vec::new();
    let mut count = 0;
    for (name, bytes) in entries {
        count += 1;
        let offset = file.len() as u32;
        let mut crc = Crc::new();
        crc.update(bytes);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(bytes).unwrap();
        let compressed = encoder.finish().unwrap();
        let sizes = [crc.sum(), compressed.len() as u32, bytes.len() as u32];
        let name_length = name.len() as u16;
        dwords(&mut file, &[0x0403_4b50]);
        words(&mut file, &[20, 0, 8, 0, 0]);
        dwords(&mut file, &sizes);
        words(&mut file, &[name_length, 0]);
        file.extend(name.as_bytes());
        file.extend(compressed);
        dwords(&mut central, &[0x0201_4b50]);
        words(&mut central, &[20, 20, 0, 8, 0, 0]);
        dwords(&mut central, &sizes);
        words(&mut central, &[name_length, 0, 0, 0, 0]);
        dwords(&mut central, &[0, offset]);
        central.extend(name.as_bytes());
    }
    let directory = [central.len() as u32, file.len() as u32];
    file.extend(central);
    dwords(&mut file, &[0x0605_4b50]);
    words(&mut file, &[0, 0, count, count]);
    dwords(&mut file, &directory);
    words(&mut file, &[0]);
    fs::write(path, file).unwrap();
}

#[test]
fn async_region_checkpoint_drains_concurrent_submissions_and_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let floor = if cfg!(target_os = "linux") {
        u64::MAX
    } else {
        0
    };
    let mut saver = WorldAccess::async_region_saver(dir.path(), 2, floor).unwrap();
    let queue = saver.queue();
    let barrier = Barrier::new(4);
    thread::scope(|scope| {
        for owner in 0..4 {
            let queue = &queue;
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                for x in owner * 32..owner * 32 + 3 {
                    let mut chunk = flat_chunk(ChunkPos::new(x, 0));
                    chunk
                        .set_block(x * 16, 64, 0, BlockState::new("minecraft:gold_block"))
                        .unwrap();
                    let mut result = queue.try_enqueue(chunk);
                    while let Err(TrySendError::Full(snapshot)) = result {
                        thread::yield_now();
                        result = queue.try_enqueue(snapshot);
                    }
                    result.unwrap();
                }
            });
        }
    });
    saver.flush().unwrap();
    let progress = saver.progress();
    assert_eq!(
        (
            progress.queued,
            progress.in_flight,
            progress.completed,
            progress.failed
        ),
        (0, 0, 12, 0)
    );
    assert!(progress.bytes_written > 0);
    if cfg!(target_os = "linux") {
        let warning = queue.take_low_disk_space_warning().unwrap();
        assert_eq!(warning.minimum_mib, floor);
        assert!(warning.available_bytes / (1024 * 1024) < floor);
    }

    let pos = ChunkPos::new(0, 0);
    let mut updated = flat_chunk(pos);
    updated
        .set_block(0, 64, 0, BlockState::new("minecraft:diamond_block"))
        .unwrap();
    let block_entity = Tag::Compound(
        [
            ("id", Tag::String("minecraft:chest".into())),
            ("x", Tag::Int(1)),
            ("y", Tag::Int(64)),
            ("z", Tag::Int(0)),
        ]
        .into_iter()
        .collect(),
    );
    updated
        .set_block(1, 64, 0, BlockState::new("minecraft:chest"))
        .unwrap();
    let mut fields = updated.to_nbt();
    fields.insert("block_entities", Tag::List(vec![block_entity.clone()]));
    let updated = rustolia::chunk::ChunkData::from_nbt(fields).unwrap();
    let entities: Compound = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("Position", Tag::IntArray(vec![0, 0])),
        ("Entities", Tag::List(Vec::new())),
    ]
    .into_iter()
    .collect();
    queue
        .try_enqueue_with_entities(Arc::new(updated), Arc::new(entities.clone()))
        .unwrap();
    saver.shutdown().unwrap();
    assert_eq!(queue.progress().completed, 13);
    assert!(matches!(
        queue.try_enqueue(flat_chunk(pos)),
        Err(TrySendError::Disconnected(_))
    ));

    for owner in 0..4 {
        let mut file = RegionFile::open(
            dir.path().join("region"),
            ChunkPos::new(owner * 32, 0).into(),
        )
        .unwrap();
        assert_eq!(file.entries().count(), 3);
        for x in owner * 32..owner * 32 + 3 {
            let actual = file.read_chunk(ChunkPos::new(x, 0)).unwrap().unwrap();
            let expected = if x == 0 {
                "minecraft:diamond_block"
            } else {
                "minecraft:gold_block"
            };
            assert_eq!(
                actual.block(x * 16, 64, 0).unwrap(),
                &BlockState::new(expected)
            );
            if x == 0 {
                assert_eq!(
                    actual.block_entities().unwrap(),
                    std::slice::from_ref(&block_entity)
                );
            }
        }
    }
    let mut entity_file = RegionFile::open(dir.path().join("entities"), pos.into()).unwrap();
    let bytes = entity_file.read(pos).unwrap().unwrap();
    assert_eq!(
        nbt::read_file(&bytes, Limits::uncompressed()).unwrap(),
        entities
    );
}

#[test]
fn async_barriers_return_the_first_error_after_draining_later_jobs() {
    let directory = tempfile::tempdir().unwrap();
    let mut saver = WorldAccess::async_region_saver(directory.path(), 4, 0).unwrap();
    let queue = saver.queue();
    let bad = ChunkPos::new(0, 0);
    let good = ChunkPos::new(32, 0);
    fs::create_dir(directory.path().join("region/r.0.0.mca")).unwrap();
    queue.try_enqueue(flat_chunk(bad)).unwrap();
    queue.try_enqueue(flat_chunk(good)).unwrap();
    let error = saver.flush().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(queue.progress().failed, 1);
    assert_eq!(queue.progress().completed, 1);
    assert_eq!(saver.shutdown().unwrap_err().to_string(), error.to_string());
    assert!(RegionFile::open(directory.path().join("region"), good.into()).is_ok());
}
