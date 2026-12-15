use rustolia::chunk::DATA_VERSION;
use rustolia::gamerules::{GameRules, Rule, SavedRules, Value};
use rustolia::level::{ANVIL_VERSION, LevelMetadata, dimension_path};
use rustolia::nbt::{self, Compound, Tag};
use rustolia::storage::Compression;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

const FILE: &str = "data/minecraft/game_rules.dat";
const LAB: &[u8] = b"Rustolia disposable flat world v1\n";

fn root(entries: &[(&str, Tag)]) -> Compound {
    let fields = entries.iter().cloned().collect();
    [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect()
}

fn write(path: &Path, fields: &Compound) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        Compression::Gzip
            .encode(&nbt::write_file(fields).unwrap())
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn default_feature_rules_validate_types_limits_and_identifiers() {
    let mut rules = GameRules::default();
    assert_eq!(Rule::ALL.len(), 58);
    assert!(rules.advance_time && rules.block_drops && rules.entity_drops);
    assert!(!rules.keep_inventory && !rules.immediate_respawn);
    assert!(rules.mob_griefing && rules.natural_health_regeneration);
    assert_eq!(rules.random_tick_speed, 3);
    for &rule in Rule::ALL {
        assert_eq!(Rule::by_id(rule.id()), Some(rule));
        assert_eq!(Rule::by_id(rule.identifier()), Some(rule));
        let default = rules.get(rule);
        assert_eq!(rule.parse(&default.to_string()).unwrap(), default);
        if let Some((min, max)) = rule.bounds() {
            for value in [min, max] {
                rules.set(rule, Value::Int(value)).unwrap();
            }
            let before = rules;
            assert!(rules.set(rule, Value::Bool(true)).is_err());
            assert!(rules.set(rule, Value::Int(min - 1)).is_err());
            if max < i32::MAX {
                assert!(rules.set(rule, Value::Int(max + 1)).is_err());
            }
            assert_eq!(rules, before);
        } else {
            assert!(rules.set(rule, Value::Int(0)).is_err());
            rules.set(rule, Value::Bool(false)).unwrap();
            assert_eq!(rules.get(rule).command_result(), 0);
            rules.set(rule, Value::Bool(true)).unwrap();
            assert_eq!(rules.get(rule).command_result(), 1);
        }
    }
    for id in [
        "keepInventory",
        "canvas:random_tick_speed",
        "max_minecart_speed",
    ] {
        assert!(Rule::by_id(id).is_none());
    }
}

#[test]
fn saved_rules_fill_missing_defaults_and_preserve_unrecognized_fields() {
    let mut source = root(&[
        ("keep_inventory", Tag::Byte(1)),
        ("minecraft:random_tick_speed", Tag::Int(100)),
        ("custom:test", Tag::Long(-42)),
    ]);
    source.insert("Other", Tag::Byte(2));
    let mut saved = SavedRules::from_nbt(source).unwrap();
    assert_eq!(
        saved.save().unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert!(saved.values.keep_inventory);
    assert_eq!(saved.values.random_tick_speed, 100);
    assert!(saved.values.fall_damage && saved.values.fire_damage && saved.values.drowning_damage);
    saved.values.fall_damage = false;
    let written = saved.to_nbt().unwrap();
    assert_eq!(written.get("Other"), Some(&Tag::Byte(2)));
    let Some(Tag::Compound(data)) = written.get("data") else {
        panic!()
    };
    assert_eq!(data.len(), Rule::ALL.len() + 1);
    assert_eq!(data.get("custom:test"), Some(&Tag::Long(-42)));
    assert!(data.get("keep_inventory").is_none());
    assert_eq!(data.get("minecraft:keep_inventory"), Some(&Tag::Byte(1)));
    assert_eq!(data.get("minecraft:fall_damage"), Some(&Tag::Byte(0)));
    assert_eq!(SavedRules::from_nbt(written).unwrap().values, saved.values);
    for malformed in [
        root(&[("minecraft:pvp", Tag::String("true".into()))]),
        root(&[("minecraft:random_tick_speed", Tag::Byte(1))]),
        root(&[("minecraft:max_snow_accumulation_height", Tag::Int(9))]),
        root(&[("minecraft:pvp", Tag::Byte(0)), ("pvp", Tag::Byte(1))]),
        Compound::new(),
    ] {
        assert!(SavedRules::from_nbt(malformed).is_err());
    }
}

#[test]
fn disposable_store_refuses_damaged_or_unmarked_data() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    assert!(SavedRules::open_disposable(dir).is_err());
    fs::write(dir.join("rustolia.flat"), LAB).unwrap();
    let mut store = SavedRules::open_disposable(dir).unwrap();
    store.values.keep_inventory = true;
    store.save().unwrap();
    let before = fs::read(dir.join(FILE)).unwrap();
    store.values.random_tick_speed = -5;
    assert!(store.save().is_err());
    assert_eq!(fs::read(dir.join(FILE)).unwrap(), before);
    store.values.random_tick_speed = 3;
    fs::write(dir.join(FILE), b"damaged").unwrap();
    assert!(SavedRules::open_disposable(dir).is_err());
    assert!(store.save().is_err());
    assert_eq!(fs::read(dir.join(FILE)).unwrap(), b"damaged");
}

#[test]
fn copied_overworld_overrides_root_and_only_outer_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path();
    fs::write(
        lab.join("rustolia.copy"),
        b"Rustolia disposable world copy v1\n",
    )
    .unwrap();
    let world = lab.join("world");
    fs::create_dir(&world).unwrap();
    let mut level = Compound::new();
    level.insert("version", Tag::Int(ANVIL_VERSION));
    level.insert("DataVersion", Tag::Int(DATA_VERSION));
    level.insert(
        "Version",
        Tag::Compound([("Id", Tag::Int(DATA_VERSION))].into_iter().collect()),
    );
    LevelMetadata::from_nbt([("Data", Tag::Compound(level))].into_iter().collect())
        .unwrap()
        .write_new(world.join("level.dat"))
        .unwrap();
    write(
        &world.join(FILE),
        &root(&[("minecraft:fire_damage", Tag::Byte(0))]),
    );
    assert!(!SavedRules::open_disposable(lab).unwrap().values.fire_damage);
    let dimension = dimension_path(&world, "minecraft:overworld").unwrap();
    write(
        &dimension.join(FILE),
        &root(&[("minecraft:advance_time", Tag::Byte(0))]),
    );
    let original = fs::read(dimension.join(FILE)).unwrap();
    let mut local = SavedRules::open_disposable(lab).unwrap();
    assert!(local.values.fire_damage && !local.values.advance_time);
    local.values.keep_inventory = true;
    local.save().unwrap();
    assert_eq!(fs::read(dimension.join(FILE)).unwrap(), original);
    assert_eq!(
        SavedRules::open_disposable(lab).unwrap().values,
        local.values
    );
}

#[test]
fn global_owner_is_scoped_to_the_selected_world_and_worker() {
    use rustolia::scheduler::Scheduler;
    use rustolia::tick::TickRate;
    use std::num::NonZeroUsize;
    use std::sync::mpsc;
    use std::time::Duration;

    let start = || {
        Scheduler::new(4, TickRate::new(100.).unwrap())
            .start(
                NonZeroUsize::new(1).unwrap(),
                NonZeroUsize::new(4).unwrap(),
                |_, _, _| unreachable!(),
                |_, world| assert!(world.owns_global()),
            )
            .unwrap()
    };
    let a = start();
    let b = start();
    assert!(!a.handle().owns_global() && !b.handle().owns_global());
    let one = a.handle();
    let two = b.handle();
    let (notify, received) = mpsc::channel();
    a.handle()
        .schedule_global(1, None, move |_, _| {
            notify.send((one.owns_global(), two.owns_global())).unwrap();
        })
        .unwrap();
    assert_eq!(
        received.recv_timeout(Duration::from_secs(5)).unwrap(),
        (true, false)
    );
    a.shutdown().unwrap();
    b.shutdown().unwrap();
}
