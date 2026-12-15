use rustolia::chunk::DATA_VERSION;
use rustolia::nbt::{self, Compound, Tag};
use rustolia::player_data::{PlayerData, PlayerPose, PlayerStore, RespawnExperience, player_path};
use rustolia::protocol::Profile;
use rustolia::storage::Compression;
use std::fs;
use std::io::ErrorKind;
use tempfile::{TempDir, tempdir};

const ID: [u8; 16] = 0xfedcba98_7654_4abc_8def_001122334455_u128.to_be_bytes();
const FLAT: &[u8] = b"Rustolia disposable flat world v1\n";
const COPY: &[u8] = b"Rustolia disposable world copy v1\n";

fn lab() -> (TempDir, PlayerStore) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("rustolia.flat"), FLAT).unwrap();
    let store = PlayerStore::open_disposable(dir.path()).unwrap();
    (dir, store)
}

fn profile() -> PlayerData {
    PlayerData::new_creative(
        "LocalPlayer",
        ID,
        PlayerPose {
            pos: [-513.25, 71.0, 21.0],
            rotation: [120.25, -21.0],
            grounded: true,
        },
    )
    .unwrap()
}

fn bytes(root: &Compound) -> Vec<u8> {
    Compression::Gzip
        .encode(&nbt::write_file(root).unwrap())
        .unwrap()
}

#[test]
fn online_and_offline_uuids_use_separate_26_3_filenames() {
    let (dir, store) = lab();
    let mut data = profile();
    let offline = Profile::offline("LocalPlayer").unwrap();
    assert!(store.load(ID).unwrap().is_none());
    store.save(&data).unwrap();
    let primary = player_path(dir.path(), ID);
    assert_eq!(
        primary,
        dir.path()
            .join("players/data/fedcba98-7654-4abc-8def-001122334455.dat")
    );
    assert!(primary.is_file());
    assert_eq!(
        PlayerData::read(&primary, ID).unwrap().as_nbt(),
        data.as_nbt()
    );
    assert!(store.load(offline.id).unwrap().is_none());
    let offline_data =
        PlayerData::new_creative(&offline.name, offline.id, PlayerPose::default()).unwrap();
    store.save(&offline_data).unwrap();
    data.set_name("NewName").unwrap();
    data.set_selected(7).unwrap();
    data.set_hotbar(7, Some("stone"), 64).unwrap();
    data.set_offhand(Some("minecraft:iron_shovel"), 1).unwrap();
    store.save(&data).unwrap();
    let current = store.load(ID).unwrap().unwrap();
    assert_eq!(current.as_nbt(), data.as_nbt());
    assert_eq!(current.name.as_deref(), Some("NewName"));
    assert_eq!(
        current.hotbar[current.selected].as_ref().unwrap().id,
        "minecraft:stone"
    );
    assert_eq!(current.offhand.as_ref().unwrap().count, 1);
    assert_eq!(
        store.load(offline.id).unwrap().unwrap().as_nbt(),
        offline_data.as_nbt()
    );
    assert_eq!(
        PlayerData::read(primary.with_extension("dat_old"), ID)
            .unwrap()
            .as_nbt(),
        profile().as_nbt()
    );
}

#[test]
fn copy_lab_keeps_profiles_outside_the_copied_world() {
    let dir = tempdir().unwrap();
    let level = dir.path().join("world");
    let source_path = player_path(&level, ID);
    fs::create_dir_all(source_path.parent().unwrap()).unwrap();
    fs::write(&source_path, b"independent copy").unwrap();
    assert!(PlayerStore::open_disposable(dir.path()).is_err());
    assert!(!dir.path().join("players").exists());
    fs::write(dir.path().join("rustolia.copy"), COPY).unwrap();
    let store = PlayerStore::open_disposable(dir.path()).unwrap();
    assert!(store.load(ID).unwrap().is_none());
    store.save(&profile()).unwrap();
    assert!(player_path(dir.path(), ID).exists());
    assert_eq!(fs::read(&source_path).unwrap(), b"independent copy");
    fs::write(dir.path().join("rustolia.copy"), b"invalid").unwrap();
    assert!(store.save(&profile()).is_err());
    assert!(PlayerStore::open_disposable(dir.path()).is_err());
    assert!(
        !player_path(dir.path(), ID)
            .with_extension("dat_old")
            .exists()
    );
}

#[test]
fn unknown_data_survives_movement_slot_changes_and_count_updates() {
    let mut data = profile();
    data.set_hotbar(1, Some("minecraft:stone"), 3).unwrap();
    data.set_offhand(Some("minecraft:glass"), 1).unwrap();
    let mut root = data.into_nbt();
    let component = Tag::Compound(
        [("minecraft:repair_cost", Tag::Int(12))]
            .into_iter()
            .collect(),
    );
    let Some(Tag::List(items)) = root.get_mut("Inventory") else {
        unreachable!()
    };
    let Tag::Compound(entry) = &mut items[0] else {
        unreachable!()
    };
    entry.insert("components", component.clone());
    entry.insert("plugin:slot", Tag::Long(1));
    let outside = Tag::Compound(
        [
            ("Slot", Tag::Byte(34)),
            ("id", Tag::String("minecraft:stone".into())),
            ("count", Tag::Int(64)),
            ("modded", Tag::ByteArray(vec![0, u8::MAX, 4])),
        ]
        .into_iter()
        .collect(),
    );
    items.push(outside.clone());
    let Some(Tag::Compound(equipment)) = root.get_mut("equipment") else {
        unreachable!()
    };
    let Some(Tag::Compound(offhand)) = equipment.get_mut("offhand") else {
        unreachable!()
    };
    offhand.insert("components", component.clone());
    let helmet = Tag::Compound(
        [("id", Tag::String("minecraft:iron_helmet".into()))]
            .into_iter()
            .collect(),
    );
    equipment.insert("head", helmet.clone());
    root.insert("TpsBar", Tag::Int(999));
    let mut player = PlayerData::from_nbt(root, ID).unwrap();
    assert!(player.hotbar[1].as_ref().unwrap().has_components());
    player.set_hotbar(1, Some("minecraft:stone"), 33).unwrap();
    player.set_hotbar(5, Some("glass"), 9).unwrap();
    player.set_offhand(Some("glass"), 2).unwrap();
    player.set_pose(PlayerPose::default()).unwrap();
    let root = player.as_nbt();
    assert_eq!(root.get("TpsBar"), Some(&Tag::Int(999)));
    let Some(Tag::List(items)) = root.get("Inventory") else {
        unreachable!()
    };
    assert_eq!(items[2], outside);
    let Tag::Compound(edited) = &items[0] else {
        unreachable!()
    };
    assert_eq!(edited.get("plugin:slot"), Some(&Tag::Long(1)));
    assert_eq!(edited.get("components"), Some(&component));
    assert_eq!(edited.get("count"), Some(&Tag::Int(33)));
    let Some(Tag::Compound(equipment)) = root.get("equipment") else {
        unreachable!()
    };
    let Some(Tag::Compound(offhand)) = equipment.get("offhand") else {
        unreachable!()
    };
    assert_eq!(offhand.get("components"), Some(&component));
    assert_eq!(offhand.get("count"), Some(&Tag::Int(2)));
    player.set_offhand(None, 0).unwrap();
    player.set_hotbar(1, None, 0).unwrap();
    let reparsed = PlayerData::from_nbt(player.into_nbt(), ID).unwrap();
    assert!(reparsed.offhand.is_none() && reparsed.hotbar[1].is_none());
    let Some(Tag::Compound(equipment)) = reparsed.as_nbt().get("equipment") else {
        unreachable!()
    };
    assert_eq!(equipment.get("head"), Some(&helmet));
}

#[test]
fn malformed_updates_do_not_change_the_profile() {
    let mut data = profile();
    let original = data.as_nbt().clone();
    assert!(data.set_name("bad/name").is_err());
    assert!(data.set_selected(9).is_err());
    assert!(data.set_hotbar(9, Some("stone"), 1).is_err());
    assert!(data.set_hotbar(0, Some("minecraft:air"), 1).is_err());
    assert!(data.set_hotbar(1, Some("stone"), 100).is_err());
    assert!(data.set_offhand(Some("minecraft:stone"), 0).is_err());
    assert!(data.set_offhand(Some("minecraft:bad name"), 4).is_err());
    assert!(
        data.set_pose(PlayerPose {
            pos: [f64::NAN, 1., 0.],
            ..PlayerPose::default()
        })
        .is_err()
    );
    assert!(
        data.set_pose(PlayerPose {
            rotation: [0., f32::INFINITY],
            ..PlayerPose::default()
        })
        .is_err()
    );
    assert_eq!(data.as_nbt(), &original);
    for (key, tag) in [
        ("SelectedItemSlot", Tag::Int(-1)),
        ("Rotation", Tag::List(vec![])),
        ("Pos", Tag::String("bad".into())),
        ("Inventory", Tag::Int(1)),
        ("equipment", Tag::List(vec![])),
        ("UUID", Tag::IntArray(vec![0; 3])),
    ] {
        let mut bad = original.clone();
        bad.insert(key, tag);
        assert!(PlayerData::from_nbt(bad, ID).is_err(), "{key}");
    }
    assert!(PlayerData::new_creative("Empty", [0; 16], PlayerPose::default()).is_err());
}

#[test]
fn refuse_foreign_identity_or_version_even_if_backup_is_valid() {
    let (dir, store) = lab();
    let path = player_path(dir.path(), ID);
    let backup = path.with_extension("dat_old");
    fs::write(&backup, bytes(profile().as_nbt())).unwrap();
    for (key, tag) in [
        ("UUID", Tag::IntArray(vec![1, 2, 3, 4])),
        ("DataVersion", Tag::Int(DATA_VERSION + 1)),
        ("DataVersion", Tag::Int(DATA_VERSION - 1)),
    ] {
        let mut raw = profile().into_nbt();
        raw.insert(key, tag);
        let foreign = bytes(&raw);
        fs::write(&path, &foreign).unwrap();
        assert!(store.load(ID).is_err());
        assert!(store.save(&profile()).is_err());
        assert_eq!(fs::read(&path).unwrap(), foreign);
        assert_eq!(
            PlayerData::read(&backup, ID).unwrap().as_nbt(),
            profile().as_nbt()
        );
    }
    fs::rename(&path, &backup).unwrap();
    assert!(store.save(&profile()).is_err());
    assert!(!path.exists());
}

#[test]
fn fallback_preserves_backup_and_corrupt_primary_on_later_save() {
    let (dir, store) = lab();
    let path = player_path(dir.path(), ID);
    let backup = path.with_extension("dat_old");
    fs::write(&path, b"corrupt").unwrap();
    assert_eq!(store.load(ID).unwrap_err().kind(), ErrorKind::InvalidData);
    assert!(store.save(&profile()).is_err());
    fs::write(&backup, bytes(profile().as_nbt())).unwrap();
    let mut data = store.load(ID).unwrap().unwrap();
    assert_eq!(data.as_nbt(), profile().as_nbt());
    assert_eq!(fs::read(&path).unwrap(), b"corrupt");
    data.set_selected(4).unwrap();
    store.save(&data).unwrap();
    assert_eq!(PlayerData::read(&path, ID).unwrap().selected, 4);
    assert_eq!(PlayerData::read(&backup, ID).unwrap().selected, 0);
    let files = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|v| v.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 3);
    let damaged = files.iter().find(|p| *p != &path && *p != &backup).unwrap();
    assert_eq!(fs::read(damaged).unwrap(), b"corrupt");
}

#[cfg(unix)]
#[test]
fn profiles_and_parent_directories_cannot_be_symlinks() {
    use std::os::unix::fs::symlink;
    let (dir, store) = lab();
    let path = player_path(dir.path(), ID);
    let outside = tempdir().unwrap();
    let other = outside.path().join("profile.dat");
    fs::write(&other, b"untouched").unwrap();
    symlink(&other, &path).unwrap();
    assert!(store.load(ID).is_err());
    assert!(store.save(&profile()).is_err());
    fs::remove_file(&path).unwrap();
    fs::remove_dir(path.parent().unwrap()).unwrap();
    symlink(outside.path(), path.parent().unwrap()).unwrap();
    assert!(PlayerStore::open_disposable(dir.path()).is_err());
    assert!(store.save(&profile()).is_err());
    assert_eq!(fs::read(&other).unwrap(), b"untouched");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
}

#[test]
fn all_player_slots_round_trip_and_equipment_uses_named_entries() {
    let (dir, store) = lab();
    let mut data = profile();
    for slot in 0..=40 {
        data.set_inventory(slot, Some("glass"), (slot + 1) as u8)
            .unwrap();
    }
    assert!(data.set_inventory(41, None, 0).is_err());
    assert!(data.inventory(41).is_none());
    store.save(&data).unwrap();
    let mut current = store.load(ID).unwrap().unwrap();
    let Some(Tag::Compound(gear)) = current.as_nbt().get("equipment") else {
        panic!("missing equipment")
    };
    for (index, key) in ["feet", "legs", "chest", "head", "offhand"]
        .iter()
        .enumerate()
    {
        let Some(Tag::Compound(stack)) = gear.get(key) else {
            panic!("missing {key}")
        };
        assert_eq!(stack.get("count"), Some(&Tag::Int(37 + index as i32)));
    }
    let Some(Tag::List(stacks)) = current.as_nbt().get("Inventory") else {
        panic!("missing storage")
    };
    assert_eq!(stacks.len(), 36);
    for slot in 0..=40 {
        let item = current.inventory(slot).unwrap().as_ref().unwrap();
        assert_eq!(item.id, "minecraft:glass");
        assert_eq!(item.count, slot as u8 + 1);
        current.set_inventory(slot, None, 0).unwrap();
    }
    store.save(&current).unwrap();
    let empty = store.load(ID).unwrap().unwrap();
    assert!((0..=40).all(|slot| empty.inventory(slot) == Some(&None)));
    assert!(empty.as_nbt().get("equipment").is_none());
    assert!(player_path(dir.path(), ID).exists());
}

#[test]
fn death_time_survives_dead_saves_and_resets_on_respawn() {
    let (_dir, store) = lab();
    let mut root = profile().into_nbt();
    root.insert("Health", Tag::Float(0.0_f32.to_bits()));
    root.insert("DeathTime", Tag::Short(17));
    root.insert("HurtTime", Tag::Short(4));
    let mut data = PlayerData::from_nbt(root, ID).unwrap();
    let dead = data.vitals().unwrap();
    data.set_vitals(dead).unwrap();
    store.save(&data).unwrap();
    let mut rejoined = store.load(ID).unwrap().unwrap();
    assert_eq!(rejoined.as_nbt().get("DeathTime"), Some(&Tag::Short(17)));
    let mut alive = dead;
    alive.health = 20.;
    alive.food = -1;
    assert!(rejoined.set_vitals(alive).is_err());
    assert_eq!(rejoined.as_nbt(), data.as_nbt());
    rejoined.set_vitals(Default::default()).unwrap();
    store.save(&rejoined).unwrap();
    let saved = store.load(ID).unwrap().unwrap();
    assert_eq!(saved.as_nbt().get("DeathTime"), Some(&Tag::Short(0)));
    assert_eq!(saved.as_nbt().get("HurtTime"), Some(&Tag::Short(4)));
}

#[test]
fn death_time_is_neither_created_nor_reset_on_ordinary_updates() {
    let mut data = profile();
    let mut state = data.vitals().unwrap();
    state.health = 0.;
    data.set_vitals(state).unwrap();
    data.set_vitals(Default::default()).unwrap();
    assert_eq!(data.as_nbt().get("DeathTime"), None);
    let mut root = data.into_nbt();
    root.insert("DeathTime", Tag::Short(7));
    let mut data = PlayerData::from_nbt(root, ID).unwrap();
    for health in [8., 19., 0., 0.] {
        state.health = health;
        data.set_vitals(state).unwrap();
        assert_eq!(data.as_nbt().get("DeathTime"), Some(&Tag::Short(7)));
    }
}

#[test]
fn pending_respawn_xp_round_trips_signed_fields_independently_of_active_xp() {
    let (_dir, store) = lab();
    let mut root = profile().into_nbt();
    let Some(Tag::Compound(fields)) = root.get_mut("bukkit") else {
        unreachable!()
    };
    fields.insert("expToDrop", Tag::Int(-189));
    fields.insert("plugin:raw", Tag::ByteArray(vec![0, 42, 255]));
    let mut data = PlayerData::from_nbt(root, ID).unwrap();
    let active = rustolia::experience::Experience {
        level: 23,
        total: 521,
        progress: 0.79,
        score: 193,
        seed: -23,
    };
    data.set_experience(active).unwrap();
    let pending = RespawnExperience {
        keep_level: true,
        new_level: -119,
        new_total_exp: i32::MIN,
        new_exp: i32::MAX,
    };
    for value in [pending, RespawnExperience::default()] {
        data.set_respawn_experience(value).unwrap();
        store.save(&data).unwrap();
        data = store.load(ID).unwrap().unwrap();
        assert_eq!(data.experience().unwrap(), active);
        assert_eq!(data.respawn_experience().unwrap(), value);
        let Some(Tag::Compound(fields)) = data.as_nbt().get("bukkit") else {
            unreachable!()
        };
        for (key, expected) in [
            ("newExp", Tag::Int(value.new_exp)),
            ("newLevel", Tag::Int(value.new_level)),
            ("newTotalExp", Tag::Int(value.new_total_exp)),
            ("keepLevel", Tag::Byte(value.keep_level.into())),
            ("expToDrop", Tag::Int(-189)),
            ("plugin:raw", Tag::ByteArray(vec![0, 42, 255])),
            ("lastKnownName", Tag::String("LocalPlayer".into())),
        ] {
            assert_eq!(fields.get(key), Some(&expected), "{key}");
        }
    }
}

#[test]
fn default_respawn_xp_leaves_absent_and_partial_bukkit_fields_untouched() {
    let mut root = profile().into_nbt();
    for fields in [
        None,
        Some(Compound::new()),
        Some([("newLevel", Tag::Int(0))].into_iter().collect()),
    ] {
        root.remove("bukkit");
        if let Some(fields) = fields {
            root.insert("bukkit", Tag::Compound(fields));
        }
        let original = nbt::write_file(&root).unwrap();
        let mut data = PlayerData::from_nbt(root.clone(), ID).unwrap();
        assert_eq!(
            data.respawn_experience().unwrap(),
            RespawnExperience::default()
        );
        data.set_respawn_experience(RespawnExperience::default())
            .unwrap();
        assert_eq!(nbt::write_file(data.as_nbt()).unwrap(), original);
    }
}

#[test]
fn respawn_xp_accepts_numeric_tags_but_refuses_to_overwrite_invalid_fields() {
    let mut root = profile().into_nbt();
    let Some(Tag::Compound(fields)) = root.get_mut("bukkit") else {
        unreachable!()
    };
    fields.insert("keepLevel", Tag::Int(256));
    fields.insert("newLevel", Tag::Long((1_i64 << 33) + 16));
    fields.insert("newExp", Tag::Double((-4.5f64).to_bits()));
    fields.insert("newTotalExp", Tag::Float(42.75f32.to_bits()));
    let mut data = PlayerData::from_nbt(root.clone(), ID).unwrap();
    let expected = RespawnExperience {
        keep_level: false,
        new_level: 16,
        new_exp: -5,
        new_total_exp: 42,
    };
    assert_eq!(data.respawn_experience().unwrap(), expected);
    data.set_respawn_experience(expected).unwrap();
    assert_eq!(data.as_nbt(), &root);
    for key in ["newExp", "newTotalExp", "newLevel", "keepLevel"] {
        let mut malformed = root.clone();
        let Some(Tag::Compound(fields)) = malformed.get_mut("bukkit") else {
            unreachable!()
        };
        fields.insert(key, Tag::String("bad".into()));
        let mut data = PlayerData::from_nbt(malformed.clone(), ID).unwrap();
        assert!(data.respawn_experience().is_err());
        assert!(
            data.set_respawn_experience(RespawnExperience::default())
                .is_err()
        );
        assert_eq!(data.as_nbt(), &malformed);
    }
}
