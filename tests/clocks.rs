use rustolia::chunk::DATA_VERSION;
use rustolia::clocks::{ClockState, OVERWORLD, THE_END, TimeMarker, WorldClocks};
use rustolia::commands::TimeQuery;
use rustolia::level::{ANVIL_VERSION, LevelMetadata, dimension_path};
use rustolia::nbt::{self, Compound, Tag};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::Compression;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::OnceLock;

const FLAT: &[u8] = b"Rustolia disposable flat world v1\n";
const FILE: &str = "data/minecraft/world_clocks.dat";

fn registry() -> &'static RegistrySnapshot {
    static VANILLA: OnceLock<RegistrySnapshot> = OnceLock::new();
    VANILLA.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}

fn fields<const N: usize>(pairs: [(&str, Tag); N]) -> Tag {
    Tag::Compound(pairs.into_iter().collect())
}

fn root(data: Tag) -> Compound {
    [("DataVersion", Tag::Int(DATA_VERSION)), ("data", data)]
        .into_iter()
        .collect()
}

fn write(path: &Path, root: &Compound) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes = Compression::Gzip
        .encode(&nbt::write_file(root).unwrap())
        .unwrap();
    fs::write(path, bytes).unwrap();
}

#[test]
fn fractional_steps_pause_and_signed_wrap() {
    let mut state = ClockState {
        total_ticks: i64::MAX,
        partial_tick: 0.25,
        rate: 0.5,
        paused: false,
    };
    state.tick();
    assert_eq!(state.total_ticks, i64::MAX);
    assert_eq!(state.partial_tick, 0.75);
    state.paused = true;
    let paused = state;
    state.tick();
    assert_eq!(state, paused);
    assert_eq!(state.network_rate(true), 0.);
    state.paused = false;
    state.tick();
    assert_eq!(state.total_ticks, i64::MIN);
    assert_eq!(state.partial_tick, 0.25);
    assert_eq!(state.network_rate(true), 0.5);
    assert_eq!(state.network_rate(false), 0.);
}

#[test]
fn one_shot_and_periodic_markers_have_distinct_move_and_count_rules() {
    let one = TimeMarker {
        ticks: 5,
        period_ticks: None,
        show_in_commands: false,
    };
    assert_eq!(one.repetition_count(4), 0);
    assert_eq!(one.repetition_count(5), 1);
    assert_eq!(one.repetition_count(25), 1);
    assert_eq!(one.next_time(25), 5);
    let repeating = TimeMarker {
        period_ticks: Some(10),
        ..one
    };
    assert!(repeating.occurs_at(15));
    assert_eq!(repeating.repetition_count(24), 2);
    assert_eq!(repeating.repetition_count(25), 3);
    assert_eq!(repeating.next_time(25), 35);
    assert_eq!(repeating.next_time(-2), 5);
    assert_eq!(repeating.repetition_count(-12), -1);
    assert_eq!(repeating.next_time(i64::MAX), i64::MIN + 7);
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn game_time_clock_timeline_and_command_moves_are_distinct() {
    let mut clocks = WorldClocks::from_registry(registry()).unwrap();
    assert_eq!(
        clocks.save().unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    let names: Vec<_> = clocks.command_markers(OVERWORLD).unwrap().collect();
    assert_eq!(
        names,
        [
            "minecraft:day",
            "minecraft:midnight",
            "minecraft:night",
            "minecraft:noon"
        ]
    );
    assert_eq!(clocks.command_markers(THE_END).unwrap().count(), 0);
    assert!(clocks.resolve_timer_move(THE_END, "day").is_err());
    assert!(clocks.state("missing").is_err());
    assert!(clocks.timeline("missing").is_err());
    for rate in [0., -0.5, 0.000001, 1001., f32::NAN, f32::INFINITY] {
        assert!(clocks.set_rate(OVERWORLD, rate).is_err());
    }
    assert!(clocks.set_time(-1).is_err());
    clocks.set_time(1000).unwrap();
    clocks.set_rate(OVERWORLD, 0.25).unwrap();
    clocks.tick();
    assert!(clocks.set_time(1000).is_err());
    assert!(!clocks.move_to_marker(OVERWORLD, "day").unwrap());
    assert_eq!(clocks.state(OVERWORLD).unwrap().partial_tick, 0.25);
    clocks.set_time_marker("day").unwrap();
    assert_eq!(clocks.query(TimeQuery::Time), 25_000);
    assert_eq!(clocks.query(TimeQuery::Day), 1_000);
    assert_eq!(clocks.query(TimeQuery::DayRepetition), 1);
    assert_eq!(clocks.state(OVERWORLD).unwrap().partial_tick, 0.);
    assert!(clocks.move_to_marker(OVERWORLD, "noon").unwrap());
    clocks.tick();
    clocks.add_ticks(OVERWORLD, -40_000).unwrap();
    let state = clocks.state("overworld").unwrap();
    assert_eq!(state.total_ticks, 0);
    assert_eq!(state.partial_tick, 0.25);
    clocks.set_advance_time(false);
    clocks.tick();
    assert_eq!(clocks.state(OVERWORLD).unwrap(), state);
    assert_eq!(clocks.state("the_end").unwrap().total_ticks, 2);
    assert_eq!(clocks.query(TimeQuery::GameTime), 3);
    clocks.set_total_ticks(OVERWORLD, i64::MAX).unwrap();
    clocks.add_ticks(OVERWORLD, 1).unwrap();
    assert_eq!(clocks.query(TimeQuery::Time), 0);
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn player_offset_only_modifies_default_clock_and_fixed_time_stops_its_rate() {
    let mut clocks = WorldClocks::from_registry(registry()).unwrap();
    clocks.set_total_ticks(OVERWORLD, 55000).unwrap();
    clocks.set_rate(OVERWORLD, 0.25).unwrap();
    clocks.tick();
    let base = clocks.full_sync();
    let relative = clocks.full_sync_for(OVERWORLD, 3000, true).unwrap();
    let fixed = clocks.full_sync_for(OVERWORLD, 3000, false).unwrap();
    assert_eq!(clocks.full_sync(), base);
    let mut reference = WorldClocks::from_registry(registry()).unwrap();
    reference.set_rate(OVERWORLD, 0.25).unwrap();
    reference.set_total_ticks(OVERWORLD, 58000).unwrap();
    reference.tick();
    assert_eq!(relative, reference.full_sync());
    reference.add_ticks(OVERWORLD, -7_000).unwrap();
    reference.set_paused(OVERWORLD, true).unwrap();
    assert_eq!(fixed, reference.full_sync());
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn preserve_unknown_clocks_and_state_fields_and_reject_malformed_saved_data() {
    let mut source = root(fields([
        (
            OVERWORLD,
            fields([
                ("total_ticks", Tag::Long(9)),
                ("paused", Tag::Byte(1)),
                ("custom:extra", Tag::Double(0x7ff0_0000_1234_0000)),
            ]),
        ),
        ("custom:clock", fields([("value", Tag::Int(42))])),
    ]));
    source.insert("custom:root", Tag::String("unchanged".into()));
    let mut clocks = WorldClocks::from_nbt(registry(), source.clone()).unwrap();
    assert_eq!(clocks.state(THE_END).unwrap(), ClockState::default());
    clocks.set_paused(OVERWORLD, false).unwrap();
    clocks.tick();
    let result = clocks.to_nbt();
    assert_eq!(result.get("custom:root"), source.get("custom:root"));
    let Some(Tag::Compound(saved)) = result.get("data") else {
        panic!()
    };
    assert_eq!(
        saved.get("custom:clock"),
        Some(&fields([("value", Tag::Int(42))]))
    );
    assert_eq!(
        saved.get(OVERWORLD),
        Some(&fields([
            ("total_ticks", Tag::Long(10)),
            ("custom:extra", Tag::Double(0x7ff0_0000_1234_0000))
        ]))
    );
    assert_eq!(
        saved.get(THE_END),
        Some(&fields([("total_ticks", Tag::Long(1))]))
    );
    source.insert("DataVersion", Tag::Int(DATA_VERSION + 1));
    assert!(WorldClocks::from_nbt(registry(), source).is_err());
    for bad in [
        fields([]),
        Tag::Long(0),
        fields([("total_ticks", Tag::Int(1))]),
        fields([("total_ticks", Tag::Long(0)), ("paused", Tag::Int(1))]),
        fields([("total_ticks", Tag::Long(0)), ("rate", Tag::Float(0))]),
        fields([
            ("total_ticks", Tag::Long(0)),
            ("partial_tick", Tag::Float(f32::NAN.to_bits())),
        ]),
    ] {
        assert!(WorldClocks::from_nbt(registry(), root(fields([(OVERWORLD, bad)]))).is_err());
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn disposable_marker_and_files_are_revalidated_before_atomic_publication() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path();
    let marker = lab.join("rustolia.flat");
    let file = lab.join(FILE);
    assert_eq!(
        WorldClocks::open_disposable(lab, registry())
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    fs::write(&marker, FLAT).unwrap();
    let mut clocks = WorldClocks::open_disposable(lab, registry()).unwrap();
    assert!(!lab.join("data").exists());
    clocks.set_rate(OVERWORLD, 0.125).unwrap();
    clocks.tick();
    clocks.set_paused(THE_END, true).unwrap();
    clocks.save().unwrap();
    clocks.set_advance_time(false);
    clocks.tick();
    clocks.save().unwrap();
    let saved = WorldClocks::open_disposable(lab, registry()).unwrap();
    assert_eq!(saved.to_nbt(), clocks.to_nbt());
    let original = fs::read(&file).unwrap();
    fs::write(&marker, b"invalid").unwrap();
    clocks.set_time(20_000).unwrap();
    assert!(clocks.save().is_err());
    assert_eq!(fs::read(&file).unwrap(), original);
    fs::write(&marker, FLAT).unwrap();
    fs::write(&file, b"invalid").unwrap();
    assert!(clocks.save().is_err());
    assert!(WorldClocks::open_disposable(lab, registry()).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"invalid");
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        fs::rename(lab.join("data"), lab.join("other")).unwrap();
        symlink(lab.join("other"), lab.join("data")).unwrap();
        assert!(clocks.save().is_err());
        assert_eq!(fs::read(&file).unwrap(), b"invalid");
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn copied_world_prefers_overworld_then_global_metadata_and_only_writes_to_lab() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path();
    let world = lab.join("world");
    fs::create_dir(&world).unwrap();
    fs::write(
        lab.join("rustolia.copy"),
        b"Rustolia disposable world copy v1\n",
    )
    .unwrap();
    let level = fields([
        ("version", Tag::Int(ANVIL_VERSION)),
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("Version", fields([("Id", Tag::Int(DATA_VERSION))])),
        ("Time", Tag::Long(45)),
    ]);
    LevelMetadata::from_nbt([("Data", level)].into_iter().collect())
        .unwrap()
        .write_new(world.join("level.dat"))
        .unwrap();
    let make = |ticks| {
        root(fields([(
            OVERWORLD,
            fields([("total_ticks", Tag::Long(ticks))]),
        )]))
    };
    write(&world.join(FILE), &make(77));
    let global = WorldClocks::open_disposable(lab, registry()).unwrap();
    assert_eq!(global.game_time(), 45);
    assert_eq!(global.state(OVERWORLD).unwrap().total_ticks, 77);
    assert!(global.advance_time());
    let dimension = dimension_path(&world, OVERWORLD).unwrap();
    write(&dimension.join(FILE), &make(123));
    write(
        &dimension.join("data/minecraft/game_rules.dat"),
        &root(fields([("minecraft:advance_time", Tag::Byte(0))])),
    );
    let spawn = fields([
        ("pos", Tag::IntArray(vec![0; 3])),
        ("yaw", Tag::Float(0)),
        ("pitch", Tag::Float(0)),
    ]);
    let difficulty = fields([
        ("difficulty", Tag::String("normal".into())),
        ("hardcore", Tag::Byte(0)),
        ("locked", Tag::Byte(0)),
    ]);
    write(
        &dimension.join("data/paper/level_overrides.dat"),
        &root(fields([
            ("game_time", Tag::Long(200)),
            ("game_type", Tag::Int(1)),
            ("initialized", Tag::Byte(1)),
            ("spawn", spawn),
            ("difficulty_settings", difficulty),
        ])),
    );
    let before = [world.join(FILE), dimension.join(FILE)].map(|f| fs::read(f).unwrap());
    let mut local = WorldClocks::open_disposable(lab, registry()).unwrap();
    assert!(!local.advance_time());
    local.tick();
    assert_eq!(local.game_time(), 201);
    assert_eq!(local.state(OVERWORLD).unwrap().total_ticks, 123);
    local.set_time(6000).unwrap();
    local.save().unwrap();
    assert_eq!(
        WorldClocks::open_disposable(lab, registry())
            .unwrap()
            .to_nbt(),
        local.to_nbt()
    );
    assert_eq!(
        [world.join(FILE), dimension.join(FILE)].map(|f| fs::read(f).unwrap()),
        before
    );
}
