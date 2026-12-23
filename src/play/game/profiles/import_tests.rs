use super::*;
use crate::level::{SessionLock, copy_world};
use crate::nbt::{self, Compound, Tag};
use crate::play::import_player;
use crate::player_data::player_path;
use crate::registry::VANILLA_SNAPSHOT;
use crate::storage::Compression;
use std::fs;
use std::path::PathBuf;

const NAME: &str = "ImportFixture";

fn registry() -> &'static RegistrySnapshot {
    static SNAPSHOT: std::sync::OnceLock<RegistrySnapshot> = std::sync::OnceLock::new();
    SNAPSHOT.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}

fn uuid() -> [u8; 16] {
    crate::protocol::Profile::offline(NAME).unwrap().id
}

fn text(id: [u8; 16]) -> String {
    player_path(".", id)
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}

fn canvas(root: &Path, mode: &str) {
    let result = std::process::Command::new("./gradlew")
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/player_data/import.gradle",
            ":canvas-server:rustoliaImportedPlayer",
        ])
        .arg(format!("-PrustoliaTrace={}", root.display()))
        .arg(format!("-PrustoliaMode={mode}"))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

struct Fixture {
    _temp: tempfile::TempDir,
    original: PathBuf,
    copy: PathBuf,
    donor: PathBuf,
    outer: PathBuf,
}

impl Fixture {
    fn new(id: [u8; 16], setup: impl FnOnce(&Path)) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        crate::play::world::tests::java_world(&source);
        setup(&source);
        let copy = temp.path().join("copy");
        let inner = copy_world(&source, &copy).unwrap();
        let original = player_path(source, id);
        let donor = player_path(inner, id);
        let outer = player_path(&copy, id);
        Self {
            _temp: temp,
            original,
            copy,
            donor,
            outer,
        }
    }

    fn import(&self) -> io::Result<PathBuf> {
        import_player(&self.copy, "offline", &text(uuid()), NAME, registry())
    }
}

#[test]
#[ignore = "requires assembled Canvas and the vanilla registry snapshot"]
fn canvas_player_roundtrip_import_preserves_hidden_ender_rows_and_original_bytes() {
    let f = Fixture::new(uuid(), |root| canvas(root, "seed"));
    let before = fs::read(&f.original).unwrap();
    let store = PlayerStore::open_disposable(&f.copy).unwrap();
    assert!(store.load(uuid()).unwrap().is_none());
    assert_eq!(f.import().unwrap(), f.outer);
    assert!(f.import().is_err());
    let first = fs::read(&f.outer).unwrap();
    let profile = Profile {
        name: NAME.into(),
        id: uuid(),
        properties: vec![],
    };
    let (world, executor) = World::open(&f.copy, TickRate::default()).unwrap();
    let settings = PlaySettings::default();
    let (mut player, mut data) = Player::load(&world, &profile, &settings, registry()).unwrap();
    assert_eq!(player.pose.pos, [-6.75, 64., 8.5]);
    assert_eq!(player.pose.rotation, [-103.5, 15.25]);
    assert!(player.pose.grounded);
    assert_eq!(player.abilities.mode, GameMode::Survival);
    assert_eq!(player.inventory[2].as_ref().unwrap().count, 14);
    assert_eq!(player.inventory[39].as_ref().unwrap().damage(), 19);
    assert_eq!(player.life.state.health, 13.5);
    assert_eq!(player.life.state.food, 17);
    assert_eq!(player.experience.seed, 32);
    let mut ender = player
        .ender
        .open(
            crate::menu::EnderRows {
                visible: 3,
                stored: 3,
            },
            [0; 3],
            registry(),
        )
        .unwrap();
    assert_eq!(ender.slots[4].as_ref().unwrap().count, 16);
    ender.slots[4] = Some(Item::new("emerald", 13).unwrap());
    player.ender.commit(ender.revision, &ender.slots).unwrap();
    player.ender.close();
    player.inventory[2] = Some(Item::new("stone", 11).unwrap());
    player.life.state.health = 14.5;
    player.life.state.food = 15;
    player.confirmed = Some(Pose {
        pos: [-5.5, 65., 7.25],
        rotation: [33.25, 4.5],
        grounded: false,
    });
    player.save(&store, &mut data, registry()).unwrap();
    let (reopened, _) = Player::load(&world, &profile, &settings, registry()).unwrap();
    assert_eq!(reopened.life.state.food, 15);
    let wrong = Profile {
        name: "OtherPlayer".into(),
        id: uuid(),
        properties: vec![],
    };
    assert!(Player::load(&world, &wrong, &settings, registry()).is_err());
    executor.shutdown().unwrap();
    drop(world);
    assert_eq!(fs::read(f.outer.with_extension("dat_old")).unwrap(), first);
    canvas(&f.copy, "verify");
    assert_eq!(fs::read(f.original).unwrap(), before);
    assert_eq!(fs::read(f.donor).unwrap(), before);
}

fn data(id: [u8; 16]) -> Compound {
    let mut p = PlayerData::new_creative(
        NAME,
        id,
        PlayerPose {
            pos: [-1.5, 64., 8.5],
            rotation: [35., 0.],
            grounded: true,
        },
    )
    .unwrap();
    p.set_hotbar(1, Some("stone"), 20).unwrap();
    p.into_nbt()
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

fn seed(id: [u8; 16]) -> Fixture {
    Fixture::new(id, |source| write(&player_path(source, id), &data(id)))
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn import_requires_exact_identity_and_never_selects_a_different_profile_or_backup() {
    let f = seed(uuid());
    let before = fs::read(&f.donor).unwrap();
    for (mode, id, name) in [
        ("offline", text(uuid()), "importFixture"),
        ("offline", text(uuid()), "Wrong"),
        ("online", text(uuid()), NAME),
        ("auto", text(uuid()), NAME),
        ("offline", text(uuid()).replace('-', ""), NAME),
        ("offline", "../test".to_owned(), NAME),
        ("offline", text([0; 16]), NAME),
    ] {
        assert!(import_player(&f.copy, mode, &id, name, registry()).is_err());
    }
    assert!(
        import_player(
            f.copy.join("world"),
            "offline",
            &text(uuid()),
            NAME,
            registry()
        )
        .is_err()
    );
    assert!(!f.outer.exists());
    let backup = f.donor.with_extension("dat_old");
    fs::rename(&f.donor, &backup).unwrap();
    assert!(f.import().is_err());
    fs::write(&f.donor, b"corrupt").unwrap();
    assert!(f.import().is_err());
    write(&f.donor, &data([1; 16]));
    assert!(f.import().is_err());
    assert!(!f.outer.exists());
    assert_eq!(fs::read(&backup).unwrap(), before);
    fs::rename(backup, &f.donor).unwrap();
    let outer_backup = f.outer.with_extension("dat_old");
    fs::create_dir_all(outer_backup.parent().unwrap()).unwrap();
    fs::write(&outer_backup, b"local backup").unwrap();
    assert_eq!(f.import().unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(outer_backup).unwrap(), b"local backup");
    assert!(!f.outer.exists());
    assert_eq!(fs::read(&f.original).unwrap(), before);
    assert_eq!(fs::read(&f.donor).unwrap(), before);
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn online_import_needs_an_exact_bound_identity_without_any_network_call() {
    let id = 0x12345678_90ab_4cde_8012_34567890abcd_u128.to_be_bytes();
    let f = seed(id);
    assert!(import_player(&f.copy, "offline", &text(id), NAME, registry()).is_err());
    assert!(import_player(&f.copy, "online", &text(id), "ChangedName", registry()).is_err());
    assert!(f.import().is_err()); // no fallback to the identically named online player
    assert!(!f.outer.exists());
    import_player(&f.copy, "online", &text(id), NAME, registry()).unwrap();
    let data = PlayerData::read(&f.outer, id).unwrap();
    assert!(
        data.check_import_login(true, false, NAME, registry())
            .is_err()
    );
    assert!(
        data.check_import_login(false, true, NAME, registry())
            .is_err()
    );
    assert!(
        data.check_import_login(true, true, "ChangedName", registry())
            .is_err()
    );
    data.check_import_login(true, true, NAME, registry())
        .unwrap();
    assert!(!player_path(&f.copy, uuid()).exists());
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn copied_profile_rejects_unsupported_live_fields_before_publishing_anything() {
    let f = seed(uuid());
    let before = fs::read(&f.original).unwrap();
    for case in 0..20 {
        let mut fields = data(uuid());
        let mut stack = Item::new("stone", 2).unwrap().compound(Some(1));
        let Tag::Compound(entry) = &mut stack else {
            panic!()
        };
        match case {
            0 => {
                fields.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION - 1));
            }
            1 => {
                fields.insert("Dimension", Tag::String("minecraft:the_nether".into()));
            }
            2 => {
                fields.insert("RootVehicle", Tag::Compound(Compound::new()));
            }
            3 => {
                fields.insert("Health", Tag::Float(f32::NAN.to_bits()));
            }
            4 => {
                fields.insert("Health", Tag::Float(0));
            }
            5 => {
                fields.insert("foodSaturationLevel", Tag::Float(f32::NAN.to_bits()));
            }
            6 => {
                fields.insert("XpLevel", Tag::Int(-5));
            }
            7 => {
                fields.insert("playerGameType", Tag::Int(9));
            }
            8 => {
                fields.insert("SelectedItemSlot", Tag::Int(9));
            }
            9 => {
                fields.insert(
                    "Pos",
                    Tag::List([900f64, 64., 8.].map(|v| Tag::Double(v.to_bits())).into()),
                );
            }
            10 => {
                fields.insert(
                    "active_effects",
                    Tag::List(vec![Tag::Compound(Compound::new())]),
                );
            }
            11 => {
                entry.insert("fixture:unknown", Tag::Int(1));
                fields.insert("Inventory", Tag::List(vec![stack]));
            }
            12 => {
                entry.insert("count", Tag::Int(65));
                fields.insert("Inventory", Tag::List(vec![stack]));
            }
            13 => {
                entry.insert("Slot", Tag::Byte(36));
                fields.insert("Inventory", Tag::List(vec![stack]));
            }
            14 => {
                entry.insert("Slot", Tag::Byte(54));
                fields.insert("EnderItems", Tag::List(vec![stack]));
            }
            15 => {
                entry.insert(
                    "components",
                    Tag::Compound(
                        [("minecraft:custom_data", Tag::Int(9))]
                            .into_iter()
                            .collect(),
                    ),
                );
                fields.insert("EnderItems", Tag::List(vec![stack]));
            }
            16 => {
                fields.insert("EnderItems", Tag::List(vec![stack.clone(), stack]));
            }
            17 => {
                fields.insert(
                    "equipment",
                    Tag::Compound([("unknown", stack)].into_iter().collect()),
                );
            }
            18 => {
                fields.insert("rustolia:copied_player", Tag::Byte(1));
            }
            _ => {
                fields.insert(
                    "abilities",
                    Tag::Compound([("mayfly", Tag::Byte(0))].into_iter().collect()),
                );
            }
        }
        write(&f.donor, &fields);
        let donor = fs::read(&f.donor).unwrap();
        assert!(f.import().is_err(), "case {case}");
        assert!(!f.outer.exists());
        assert_eq!(fs::read(&f.donor).unwrap(), donor);
    }
    assert_eq!(fs::read(&f.original).unwrap(), before);
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn player_import_honors_copy_and_session_locks_and_refuses_aliased_paths() {
    let f = seed(uuid());
    let before = fs::read(&f.original).unwrap();
    let lock = fs::File::open(f.copy.join("rustolia.copy")).unwrap();
    lock.try_lock().unwrap();
    assert!(f.import().is_err());
    drop(lock);
    let session = SessionLock::try_existing(f.copy.join("world")).unwrap();
    assert!(f.import().is_err());
    drop(session);
    fs::remove_file(&f.donor).unwrap();
    std::os::unix::fs::symlink(&f.original, &f.donor).unwrap();
    assert!(f.import().is_err());
    assert!(!f.outer.exists());
    fs::remove_file(&f.donor).unwrap();
    let mut vanilla = data(uuid());
    vanilla.remove("bukkit"); // Java vanilla saves do not require a last known name.
    write(&f.donor, &vanilla);
    let inner = f.copy.join("world/players");
    let outer = f.copy.join("players");
    std::os::unix::fs::symlink(&inner, &outer).unwrap();
    assert!(f.import().is_err());
    fs::remove_file(outer).unwrap();
    let output = f.import().unwrap();
    assert_eq!(
        PlayerData::read(output, uuid()).unwrap().name.as_deref(),
        Some(NAME)
    );
    assert_eq!(fs::read(f.original).unwrap(), before);
    assert_eq!(
        PlayerData::read(f.donor, uuid()).unwrap().as_nbt(),
        &vanilla
    );
}
