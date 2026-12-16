use super::FasterRandomSource;
use super::migration::{
    CanvasFileMigration, Migration, MigrationHost, MigrationLogLevel, PearlsMigration,
    WorldMigrationContext,
};
use crate::canvas_runtime::world::{PerWorldDistanceConfig, distance};
use crate::nbt::{self, Compound, Tag};
use crate::paper_server_runtime::{Key, world};
use crate::properties::ServerProperties;
use crate::random::{PositionalRandomFactory, RandomSource};
use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

// Reference vectors use JDK 25.0.1 RandomGeneratorFactory with Xoroshiro128PlusPlus.
#[test]
fn faster_random_seed_reset_and_mixed_jdk_draws() {
    let mut rng = FasterRandomSource::new(0);
    for (seed, words) in [
        (
            0,
            [
                0x2a2c_a488_f66f_517e,
                0xccbc_22d7_2e97_c372,
                0x404e_64b8_26f4_b9f4,
            ],
        ),
        (
            -1,
            [
                0x8796_dbdf_a977_05d3,
                0xf3f2_29bc_77c8_5f24,
                0xa821_5b2e_369f_765a,
            ],
        ),
        (
            i64::MIN,
            [
                0x4d27_2cf8_f66a_ec27,
                0x396b_0437_a7d2_1b35,
                0xca56_5c4a_076b_be8c,
            ],
        ),
        (
            i64::MAX,
            [
                0xc3cc_b59f_6a32_49cd,
                0xab5b_89cd_bc84_9ede,
                0x59b4_f29c_0101_e5f1,
            ],
        ),
    ] {
        rng.set_seed(seed);
        assert_eq!(std::array::from_fn(|_| rng.next_long() as u64), words);
    }

    rng.set_seed(0);
    assert!(!rng.next_boolean());
    assert_eq!(rng.next_long() as u64, 0xccbc_22d7_2e97_c372);
    assert_eq!(rng.next_bounded(8), 0);
    assert_eq!(rng.next_bounded(1_500_000_001), 251_523_796);
    assert_eq!(rng.next_float().to_bits(), 0x3dcc_3608);
    assert_eq!(rng.next_double().to_bits(), 0x3fe8_36b8_6fbf_a5d1);
    assert!(rng.next_boolean());
    assert_eq!(rng.next_int(), -248_906_473);
    assert_eq!(rng.next_long() as u64, 0x7b06_1ce6_a7d9_f7ed);
}

#[test]
fn faster_random_bits_and_consumption_follow_java() {
    let mut rng = FasterRandomSource::new(-1);
    for (bits, expected) in [
        (0, 0xa977_05d3),
        (1, 1),
        (16, 0xa821),
        (32, 0xe34b_3dfa),
        (33, 0x63d8_79b8),
        (63, 0x7547_caf2),
        (64, 0xb8ab_2924),
        (65, 1),
        (-1, 0x277e_46f0),
        (i32::MIN, 0xde9b_904e),
    ] {
        assert_eq!(rng.next(bits) as u32, expected);
    }

    rng.set_seed(-1);
    rng.consume_count(i32::MIN);
    rng.consume_count(0);
    rng.consume_count(2);
    assert_eq!(rng.next_long() as u64, 0xa821_5b2e_369f_765a);
    let mut restored = FasterRandomSource::from_state(rng.state()).unwrap();
    assert_eq!(restored.next_long(), rng.next_long());
    assert!(FasterRandomSource::from_state([0, 0]).is_none());
}

#[test]
fn faster_random_bounds_reject_and_cover_overflowing_ranges() {
    for (origin, bound, value, following) in [
        (-16, 16, 15, 0xf3f2_29bc_77c8_5f24),
        (-7, 13, -4, 0xf3f2_29bc_77c8_5f24),
        (i32::MIN, 0, -2_020_156_449, 0xf3f2_29bc_77c8_5f24),
        (
            -1_500_000_000,
            1_500_000_000,
            -202_233_412,
            0xa821_5b2e_369f_765a,
        ),
        (0, 1_073_741_825, 40_785_815, 0x0014_7439_b8ab_2924),
        (-1_073_741_824, 1, -1_032_956_009, 0x0014_7439_b8ab_2924),
    ] {
        let mut rng = FasterRandomSource::new(-1);
        assert_eq!(rng.next_int_between(origin, bound), value);
        assert_eq!(rng.next_long() as u64, following);
    }
    let mut rng = FasterRandomSource::new(-1);
    assert_eq!(rng.next_bounded(1_073_741_825), 40_785_815);
    assert_eq!(rng.next_long() as u64, 0x0014_7439_b8ab_2924);
    rng.set_seed(-1);
    assert_eq!(rng.next_bounded(1), 0);
    assert_eq!(rng.next_int_inclusive(i32::MAX, i32::MAX), i32::MAX);
    assert_eq!(rng.next_long() as u64, 0xa821_5b2e_369f_765a);
}

#[test]
fn faster_random_argument_errors_leave_state_untouched() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut rng = FasterRandomSource::new(-1);
    let initial = rng.state();
    for bound in [0, -1, i32::MIN] {
        let error = catch_unwind(AssertUnwindSafe(|| rng.next_bounded(bound))).unwrap_err();
        assert_eq!(
            error.downcast_ref::<&str>(),
            Some(&"bound must be positive")
        );
    }
    for (origin, bound) in [(3, 3), (3, -3)] {
        let error =
            catch_unwind(AssertUnwindSafe(|| rng.next_int_between(origin, bound))).unwrap_err();
        assert_eq!(
            error.downcast_ref::<&str>(),
            Some(&"bound must be greater than origin")
        );
    }
    let error = catch_unwind(AssertUnwindSafe(|| rng.next_gaussian_with(1.0, -0.5))).unwrap_err();
    assert_eq!(
        error.downcast_ref::<&str>(),
        Some(&"standard deviation must be non-negative")
    );
    assert_eq!(rng.state(), initial);
}

#[test]
fn faster_random_forks_use_one_parent_word_and_java_positional_hashing() {
    let mut parent = FasterRandomSource::new(-1);
    assert_eq!(parent.fork().next_long() as u64, 0xe836_c601_4ff3_b954);
    let factory = parent.fork_positional();
    assert_eq!(parent.next_long() as u64, 0xa821_5b2e_369f_765a);
    let mut info = String::from("prefix ");
    factory.parity_config_string(&mut info).unwrap();
    assert_eq!(
        info,
        "prefix FasterRandomSourcePositionalRandomFactory{-868585888688873692}"
    );
    assert_eq!(
        factory.at(i32::MIN + 1, -75, i32::MAX).next_long() as u64,
        0xad81_c376_9821_e969
    );
    assert_eq!(
        factory.from_hash_of("").next_long() as u64,
        0xd39f_b9dc_10ab_4c67
    );
    assert_eq!(
        factory.from_hash_of("world🌍/Canvas").next_long() as u64,
        0x4173_dfd0_e493_5093
    );
    assert_eq!(
        factory.from_hash_of_utf16([0xd800]).next_long() as u64,
        0x1aa7_870f_3e64_29ea
    );
    assert_eq!(
        factory.from_seed(534).next_long() as u64,
        0x57e7_88b9_7ecd_552b
    );
    assert_eq!(
        factory.from_hash_of("Aa").state(),
        factory.from_hash_of("BB").state()
    );
    assert_eq!(
        factory.from_seed(-1).state(),
        FasterRandomSource::new(-1).state()
    );
}

#[test]
fn faster_random_gaussian_matches_jdk_ziggurat_stream() {
    let mut rng = FasterRandomSource::new(152);
    // Hash the raw bits to cover infrequent overhang and tail draws too.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for _ in 0..250_000 {
        hash = (hash ^ rng.next_gaussian().to_bits()).wrapping_mul(0x0100_0000_01b3);
    }
    assert_eq!(hash, 0xb4c1_e8a0_a125_32b8);
    assert_eq!(rng.next_long() as u64, 0x8f95_3a75_79af_2f69);

    for (mean, deviation, bits) in [
        (-8.25, 1.75, 0xc01e_5504_9f35_bbcf),
        (3.5, -0.0, 3.5f64.to_bits()),
    ] {
        rng.set_seed(152);
        assert_eq!(rng.next_gaussian_with(mean, deviation).to_bits(), bits);
        assert_eq!(rng.next_long() as u64, 0x1b02_7711_3447_3516);
    }
    rng.set_seed(152);
    assert!(rng.next_gaussian_with(0.0, f64::NAN).is_nan());
    assert_eq!(rng.next_long() as u64, 0x1b02_7711_3447_3516);
}

#[derive(Default)]
struct Host {
    entries: Vec<(MigrationLogLevel, String)>,
    waits: Vec<Duration>,
    skip_delay: bool,
    interrupted: bool,
}

impl MigrationHost for Host {
    fn log(&mut self, level: MigrationLogLevel, message: &str) {
        self.entries.push((level, message.to_owned()));
    }

    fn migration_delay_disabled(&self) -> bool {
        self.skip_delay
    }

    fn wait_for_migration(&mut self, duration: Duration) -> io::Result<()> {
        self.waits.push(duration);
        if self.interrupted {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }
}

fn put_pearls(path: &Path, tag: &Compound) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, nbt::encode_gzip_save(tag).unwrap()).unwrap();
}

fn legacy_tag(owner: &str) -> Compound {
    [
        (
            "Data",
            Tag::Compound([(owner, Tag::List(Vec::new()))].into_iter().collect()),
        ),
        ("DataVersion", Tag::Int(4500)),
        ("unknown", Tag::Long(34)),
    ]
    .into_iter()
    .collect()
}

#[test]
fn pearl_wrapping_preserves_a_modern_root_and_moves_every_legacy_field() {
    let mut tag = legacy_tag("owner");
    let quirky_key = nbt::NbtString::from_utf16(&[0xd800]);
    tag.insert(quirky_key.clone(), Tag::IntArray(vec![1, 2]));
    tag.insert("data", Tag::String("legacy collision".into()));
    let mut expected_data = tag.clone();
    let version = expected_data.remove("DataVersion").unwrap();
    let expected: Compound = [
        ("DataVersion", version),
        ("data", Tag::Compound(expected_data)),
    ]
    .into_iter()
    .collect();
    assert!(!PearlsMigration::is_modern_pearls_tag(&tag));
    assert_eq!(PearlsMigration::migrate_pearls_tag(&mut tag), &expected);
    assert!(PearlsMigration::is_modern_pearls_tag(&tag));
    tag.insert("root_extra", Tag::Byte(3));
    let preserved = tag.clone();
    assert_eq!(PearlsMigration::migrate_pearls_tag(&mut tag), &preserved);

    let mut empty = Compound::new();
    PearlsMigration::migrate_pearls_tag(&mut empty);
    assert_eq!(empty.get("data"), Some(&Tag::Compound(Compound::new())));
    assert_eq!(empty.get("DataVersion"), None);
}

#[test]
fn pearl_migration_uses_the_working_file_and_level_root_even_for_other_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    let working = dir.path().join("server");
    let base = dir.path().join("level");
    let paper = world::WorldMigrationContext {
        base_root: base.join("missing/.."),
        target_dimension: base.join("dimensions/minecraft/the_end"),
        world_name: "the_end".to_owned(),
        stem: Key::parse("minecraft:the_end").unwrap(),
        dimension: Key::parse("minecraft:the_end").unwrap(),
    };
    let context = WorldMigrationContext::from_paper(&paper, &working.join("./missing/..")).unwrap();
    assert_eq!(context.old_pearls_path(), working.join("pearls.dat"));
    assert_eq!(
        context.new_pearls_path(),
        base.join("data/canvas/pearls.dat")
    );
    assert!(!PearlsMigration.has_old_data(&context).unwrap());
    assert!(!PearlsMigration.has_new_data(&context).unwrap());

    let old = legacy_tag("legacy owner");
    put_pearls(context.old_pearls_path(), &old);
    assert!(PearlsMigration.has_old_data(&context).unwrap());
    assert!(!PearlsMigration.has_new_data(&context).unwrap());
    PearlsMigration.conduct(&context).unwrap();
    assert!(!context.old_pearls_path().exists());
    assert!(!paper.target_data_root().exists());
    assert!(!PearlsMigration.has_old_data(&context).unwrap());
    assert!(PearlsMigration.has_new_data(&context).unwrap());

    let mut data = old;
    let version = data.remove("DataVersion").unwrap();
    let migrated = crate::level::read_gzip(context.new_pearls_path()).unwrap();
    assert_eq!(migrated.get("DataVersion"), Some(&version));
    assert_eq!(migrated.get("data"), Some(&Tag::Compound(data)));
}

#[test]
fn pearl_migration_prefers_existing_destination_and_retains_legacy_file() {
    let dir = tempfile::tempdir().unwrap();
    let context = WorldMigrationContext::new(&dir.path().join("level"), dir.path()).unwrap();
    let old = legacy_tag("working file");
    let mut saved = legacy_tag("level file");
    put_pearls(context.old_pearls_path(), &old);
    put_pearls(context.new_pearls_path(), &saved);
    assert!(PearlsMigration::needs_migration(context.new_pearls_path()).unwrap());
    assert!(!PearlsMigration.has_new_data(&context).unwrap());

    PearlsMigration.conduct(&context).unwrap();
    PearlsMigration::migrate_pearls_tag(&mut saved);
    assert_eq!(
        crate::level::read_gzip(context.new_pearls_path()).unwrap(),
        saved
    );
    assert_eq!(
        crate::level::read_gzip(context.old_pearls_path()).unwrap(),
        old
    );

    // With both old and modern data, the coordinator skips the migration.
    let mut host = Host::default();
    let before = fs::read(context.new_pearls_path()).unwrap();
    CanvasFileMigration::default()
        .init_migration(&context, &mut host)
        .unwrap();
    assert!(host.entries.is_empty());
    assert!(host.waits.is_empty());
    assert_eq!(fs::read(context.new_pearls_path()).unwrap(), before);
    assert!(context.old_pearls_path().exists());
}

#[test]
fn pearl_migration_reports_read_and_write_failures_without_removing_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let context = WorldMigrationContext::new(&dir.path().join("level"), dir.path()).unwrap();
    assert!(!PearlsMigration::needs_migration(context.new_pearls_path()).unwrap());
    fs::create_dir_all(context.new_pearls_path().parent().unwrap()).unwrap();
    fs::write(context.new_pearls_path(), b"bad gzip").unwrap();
    let error = PearlsMigration.has_old_data(&context).unwrap_err();
    assert_eq!(error.to_string(), "Couldn't read pearl data for migration");
    assert!(error.source().is_some());

    put_pearls(context.old_pearls_path(), &legacy_tag("owner"));
    assert!(PearlsMigration.has_old_data(&context).unwrap());
    assert_eq!(
        PearlsMigration
            .has_new_data(&context)
            .unwrap_err()
            .to_string(),
        "Couldn't read pearl data for migration"
    );
    assert!(PearlsMigration::migrate_pearls_file(context.new_pearls_path()).is_err());
    let error = PearlsMigration.conduct(&context).unwrap_err();
    assert_eq!(error.to_string(), "Couldn't conduct pearl migration");
    assert!(error.source().is_some());
    assert!(context.old_pearls_path().exists());

    // A nondirectory component prevents creating the target's directories.
    let blocked = dir.path().join("blocked");
    fs::write(&blocked, b"obstacle").unwrap();
    let context = WorldMigrationContext::new(&blocked, dir.path()).unwrap();
    let error = PearlsMigration.conduct(&context).unwrap_err();
    assert_eq!(error.to_string(), "Couldn't conduct pearl migration");
    assert!(context.old_pearls_path().exists());
}

#[test]
fn pearl_file_accepts_a_named_root_and_trailing_uncompressed_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pearls.dat");
    let mut tag = legacy_tag("owner");
    let bytes = nbt::write_named(&"named root".into(), &Tag::Compound(tag.clone())).unwrap();
    let mut gzip = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::default(),
    );
    gzip.write_all(&bytes).unwrap();
    gzip.write_all(b"more data").unwrap();
    gzip.finish().unwrap();

    assert!(PearlsMigration::needs_migration(&path).unwrap());
    PearlsMigration::migrate_pearls_file(&path).unwrap();
    PearlsMigration::migrate_pearls_tag(&mut tag);
    assert_eq!(crate::level::read_gzip(&path).unwrap(), tag);
}

#[test]
fn canvas_file_migration_logs_in_order_and_pauses_once_across_contexts() {
    use MigrationLogLevel::{Info, Warn};

    let dir = tempfile::tempdir().unwrap();
    let coordinator = CanvasFileMigration::default();
    let mut host = Host::default();
    let first = WorldMigrationContext::new(&dir.path().join("first"), dir.path()).unwrap();
    coordinator.init_migration(&first, &mut host).unwrap();
    assert!(host.entries.is_empty());

    put_pearls(first.old_pearls_path(), &legacy_tag("first"));
    coordinator.init_migration(&first, &mut host).unwrap();
    assert!(PearlsMigration.has_new_data(&first).unwrap());
    assert_eq!(host.waits, [Duration::from_secs(8)]);
    let log = host
        .entries
        .iter()
        .map(|(level, text)| (*level, text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        log,
        [
            (Info, "Beginning migration of Canvas filesave features"),
            (Info, "1 migration types awaiting conduction: [PEARLS]"),
            (
                Warn,
                "If you do not have a backup of these files, interrupt the server now."
            ),
            (
                Warn,
                "Use Ctrl+C, your panel kill function, etc. Pausing for 8 seconds to wait"
            ),
            (Info, "Continuing with Canvas file migration, please wait"),
            (Info, "Conducting PEARLS migration"),
            (
                Info,
                "All Canvas features migrated successfully, continuing with startup"
            ),
        ]
    );
    let second = WorldMigrationContext::new(&dir.path().join("second"), dir.path()).unwrap();
    put_pearls(second.new_pearls_path(), &legacy_tag("second"));
    host.entries.clear();
    coordinator.init_migration(&second, &mut host).unwrap();
    assert!(PearlsMigration.has_new_data(&second).unwrap());
    assert_eq!(host.waits, [Duration::from_secs(8)]);
    assert_eq!(host.entries.len(), 4);
    assert!(host.entries.iter().all(|(level, _)| *level == Info));
}

#[test]
fn canvas_file_migration_handles_disabled_and_interrupted_delays() {
    let dir = tempfile::tempdir().unwrap();
    let context = WorldMigrationContext::new(&dir.path().join("level"), dir.path()).unwrap();
    let coordinator = CanvasFileMigration::default();
    let mut host = Host {
        interrupted: true,
        ..Host::default()
    };
    put_pearls(context.old_pearls_path(), &legacy_tag("owner"));
    let error = coordinator.init_migration(&context, &mut host).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Interrupted while waiting before startup Canvas file migration"
    );
    assert_eq!(
        error
            .source()
            .unwrap()
            .downcast_ref::<io::Error>()
            .unwrap()
            .kind(),
        io::ErrorKind::Interrupted
    );
    assert_eq!(host.waits, [Duration::from_secs(8)]);
    assert_eq!(host.entries.len(), 4);
    assert!(context.old_pearls_path().exists());
    assert!(!context.new_pearls_path().exists());

    coordinator.init_migration(&context, &mut host).unwrap();
    assert_eq!(host.waits, [Duration::from_secs(8)]);
    assert!(context.new_pearls_path().exists());

    let mut host = Host {
        skip_delay: true,
        ..Host::default()
    };
    put_pearls(context.new_pearls_path(), &legacy_tag("owner"));
    CanvasFileMigration::default()
        .init_migration(&context, &mut host)
        .unwrap();
    assert!(host.waits.is_empty());
    assert_eq!(host.entries.len(), 7);
}

#[test]
fn canvas_file_migration_stops_logging_when_conduct_fails() {
    let dir = tempfile::tempdir().unwrap();
    let context = WorldMigrationContext::new(&dir.path().join("level"), dir.path()).unwrap();
    fs::write(context.old_pearls_path(), b"corrupt source").unwrap();
    let mut host = Host {
        skip_delay: true,
        ..Host::default()
    };
    let error = CanvasFileMigration::default()
        .init_migration(&context, &mut host)
        .unwrap_err();
    assert_eq!(error.to_string(), "Couldn't conduct pearl migration");
    assert_eq!(
        host.entries.last().unwrap().1,
        "Conducting PEARLS migration"
    );
    assert!(context.old_pearls_path().exists());
    assert!(!context.new_pearls_path().exists());
}

#[test]
fn distance_snapshots_and_defaults_distinguish_missing_and_nonpositive_overrides() {
    let props =
        ServerProperties::from_bytes(b"view-distance=18\nsimulation-distance=7\nlevel-seed=0\n")
            .unwrap();
    let config = PerWorldDistanceConfig::default();
    assert_eq!(distance::DEFAULT.snapshot_view_distance(), -1);
    assert_eq!(distance::DEFAULT.snapshot_simulation_distance(), -1);
    assert_eq!(config.view_distance_as_optional(), None);
    assert_eq!(config.simulation_distance_as_optional(), None);
    assert_eq!(config.view_distance_or_default(&props), 18);
    assert_eq!(config.simulation_distance_or_default(&props), 7);
    assert!(!config.is_view_distance_overridden());
    assert!(!config.is_simulation_distance_overridden());

    config.set_view_distance(0);
    config.set_simulation_distance(i32::MIN);
    assert!(config.is_view_distance_overridden());
    assert!(config.is_simulation_distance_overridden());
    assert_eq!(config.snapshot_view_distance(), 0);
    assert_eq!(config.snapshot_simulation_distance(), i32::MIN);
    assert_eq!(config.view_distance_or_default(&props), 18);
    assert_eq!(config.simulation_distance_or_default(&props), 7);

    config.set_view_distance(i32::MAX);
    config.set_simulation_distance(1);
    assert_eq!(config.view_distance_or_default(&props), i32::MAX);
    assert_eq!(config.simulation_distance_or_default(&props), 1);
    config.set_view_distance(-1);
    config.set_simulation_distance(-1);
    assert!(!config.view_distance().is_set());
    assert!(!config.simulation_distance().is_set());
}

#[test]
fn distance_constructor_reuses_references_except_the_legacy_sentinel() {
    let view = Arc::new(super::LockedReference::new(Some(Arc::new(-1))));
    let simulation = Arc::new(super::LockedReference::new(Some(Arc::new(9))));
    let config = PerWorldDistanceConfig::from_references(view.clone(), simulation.clone());
    assert!(!std::ptr::eq(config.view_distance(), view.as_ref()));
    assert!(std::ptr::eq(
        config.simulation_distance(),
        simulation.as_ref()
    ));
    assert_eq!(view.get_value().as_deref(), Some(&-1));
    assert_eq!(config.view_distance_as_optional(), None);
    simulation.swap_value(Some(Arc::new(16)));
    assert_eq!(config.snapshot_simulation_distance(), 16);
    config.set_simulation_distance(-1);
    assert!(!simulation.is_set());
}

#[test]
fn distance_codec_round_trips_optional_fields_and_java_numeric_conversions() {
    let codec = PerWorldDistanceConfig::CODEC;
    for (view, simulation) in [
        (None, None),
        (Some(-1), Some(-1)),
        (Some(17), None),
        (None, Some(21)),
        (Some(i32::MAX), Some(-8)),
    ] {
        let config = PerWorldDistanceConfig::new(view, simulation);
        let wire = (codec.encode)(&config);
        let raw = nbt::write_file(&wire).unwrap();
        let decoded = (codec.decode)(nbt::read_file(&raw, nbt::Limits::default()).unwrap());
        assert_eq!(
            decoded.view_distance_as_optional(),
            view.filter(|&n| n != -1)
        );
        assert_eq!(
            decoded.simulation_distance_as_optional(),
            simulation.filter(|&n| n != -1)
        );
        assert_eq!((codec.encode)(&decoded), wire);
        assert_eq!(
            wire.len(),
            usize::from(decoded.is_view_distance_overridden())
                + usize::from(decoded.is_simulation_distance_overridden())
        );
    }

    for (input, expected) in [
        (Tag::Int(-1), None),
        (Tag::Byte(7), Some(7)),
        (Tag::Short(-2), Some(-2)),
        (Tag::Long(0x1_0000_0003), Some(3)),
        (Tag::Float((-1.8_f32).to_bits()), None),
        (Tag::Double(9.75f64.to_bits()), Some(9)),
        (Tag::Double(f64::NAN.to_bits()), Some(0)),
        (Tag::Double(f64::INFINITY.to_bits()), Some(i32::MAX)),
        (Tag::String("10".into()), None),
        (Tag::Compound(Compound::new()), None),
    ] {
        let decoded = (codec.decode)(
            [
                ("ViewDistance", input),
                ("SimulationDistance", Tag::Int(11)),
                ("LoadDistance", Tag::Int(12)),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(decoded.view_distance_as_optional(), expected);
        assert_eq!(decoded.simulation_distance_as_optional(), Some(11));
        let wire = (codec.encode)(&decoded);
        assert_eq!(wire.get("ViewDistance"), expected.map(Tag::Int).as_ref());
        assert_eq!(wire.get("SimulationDistance"), Some(&Tag::Int(11)));
        assert_eq!(wire.get("LoadDistance"), None);
    }

    let legacy = (codec.decode)(
        [("SimulationDistance", Tag::Short(-1))]
            .into_iter()
            .collect(),
    );
    assert!((codec.encode)(&legacy).is_empty());
}
