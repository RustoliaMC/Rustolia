use super::*;

const FILE: &str = "rustolia.items.dat";
const PENDING: &str = "rustolia.items.dat.migrating";
const ARCHIVE: &str = "rustolia.items.dat.migrated";

fn legacy(roots: &[Compound]) -> Vec<u8> {
    let fields: Compound = [
        ("Format", Tag::String(FORMAT.into())),
        ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
        (
            "Entities",
            Tag::List(roots.iter().cloned().map(Tag::Compound).collect()),
        ),
    ]
    .into_iter()
    .collect();
    Compression::Gzip
        .encode(&nbt::write_file(&fields).unwrap())
        .unwrap()
}

fn inputs() -> [Compound; 2] {
    let mut stack = item(11, -4., 0.);
    stack.set_age(400);
    stack.set_target(Some([99; 16]));
    stack.set_pickup_delay(80);
    let orb = Orb::new(12, [12; 16], 130001, [2.5, 65., 8.5], [0.; 3])
        .unwrap()
        .with_origin(crate::experience::OrbOrigin::Grindstone([99; 16]));
    [stack.to_nbt().unwrap(), orb.to_nbt().unwrap()]
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn migration_retries_before_and_after_publication_preserving_the_original_gzip() {
    let [drop, orb] = inputs();
    let bytes = legacy(&[drop.clone(), orb.clone()]);
    for phase in 0..5 {
        let fixture = Fixture::new(seed);
        let prior = fixture.read(WEST);
        let path = fixture.root.join(FILE);
        let pending = fixture.root.join(PENDING);
        let archive = fixture.root.join(ARCHIVE);
        fs::write(&path, &bytes).unwrap();
        if (1..=3).contains(&phase) {
            fs::write(&pending, &bytes).unwrap();
        }
        if phase >= 2 {
            // Grouped checkpoint committed. The wrapper file still blocks
            // play until a retry verifies both complete records.
            let mut west = fixture.read(WEST);
            west.insert(drop.clone()).unwrap();
            write(&fixture.directory, WEST, west.as_nbt());
            write(&fixture.directory, EAST, &chunk(EAST, [orb.clone()]));
        }
        if phase >= 3 {
            fs::write(&archive, &bytes).unwrap();
        }
        assert!(fixture.try_open().is_err());
        assert_eq!(migrate_ground(&fixture.root, registry()).unwrap(), 2);
        assert_eq!(fs::read(&archive).unwrap(), bytes);
        assert!(!pending.exists() && !path.exists());
        assert_eq!(
            fixture.read(WEST).record_nbt([1; 16]),
            prior.record_nbt([1; 16])
        );
        assert_eq!(fixture.read(WEST).record_nbt([11; 16]), Some(&drop));
        assert_eq!(fixture.read(EAST).record_nbt([12; 16]), Some(&orb));
        assert_eq!(migrate_ground(&fixture.root, registry()).unwrap(), 0);
        let (world, executor) = fixture.try_open().unwrap();
        let live = world.drops(WEST, 0);
        assert_eq!((live.items.len(), live.orbs.len()), (2, 1));
        {
            let mut state = world.ground.get().unwrap().state.lock().unwrap();
            let orbs = state.orbs.remove(&EAST).unwrap();
            assert_eq!(orbs.len(), 1);
            state.slices.remove(orbs[0].id());
        }
        world.save_ground().unwrap();
        executor.shutdown().unwrap();
        std::mem::drop(world);
        // Never import from an old backup, even if an old wrapper file
        // reappears after play has consumed a migrated root.
        assert_eq!(migrate_ground(&fixture.root, registry()).unwrap(), 0);
        fs::write(&path, &bytes).unwrap();
        assert!(migrate_ground(&fixture.root, registry()).is_err());
        assert!(fixture.read(EAST).entities().is_empty());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn migration_rejects_unsupported_partial_and_conflicting_data_before_consuming_anything() {
    for case in 0..10 {
        let fixture = Fixture::new(seed);
        let [drop, mut orb] = inputs();
        let pending = fixture.root.join(PENDING);
        let archive = fixture.root.join(ARCHIVE);
        let path = fixture.root.join(FILE);
        let mut records = vec![drop.clone()];
        match case {
            0 => {
                orb.insert("BukkitValues", Tag::Compound(Compound::new()));
            }
            1 => records.push(drop.clone()),
            2 => records.push(item(2, 60., 0.).to_nbt().unwrap()),
            3 => records.push(item(1, -0.25, 0.5).to_nbt().unwrap()),
            4 => fs::write(&archive, b"other archive").unwrap(),
            5 => fs::write(&pending, b"unrelated snapshot").unwrap(),
            6 => std::os::unix::fs::symlink(&path, &archive).unwrap(),
            7 => {
                orb.remove("Count");
            }
            8 | 9 => {
                let mut west = fixture.read(WEST);
                west.insert(drop.clone()).unwrap();
                write(&fixture.directory, WEST, west.as_nbt());
                if case == 9 {
                    let mut replaced = orb.clone();
                    replaced.insert("Count", Tag::Int(99));
                    write(&fixture.directory, EAST, &chunk(EAST, [replaced]));
                }
            }
            _ => unreachable!(),
        }
        records.push(orb);
        let bytes = legacy(&records);
        fs::write(&path, &bytes).unwrap();
        if case >= 8 {
            fs::write(&pending, &bytes).unwrap()
        }
        let before = [WEST, EAST].map(|p| fs::read(fixture.path(p)).ok());
        assert!(
            migrate_ground(&fixture.root, registry()).is_err(),
            "case {case}"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!([WEST, EAST].map(|p| fs::read(fixture.path(p)).ok()), before);
        if case == 4 {
            assert_eq!(fs::read(&archive).unwrap(), b"other archive")
        }
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn migration_requires_stopped_copy_with_both_locks_and_current_metadata() {
    let fixture = Fixture::new(seed);
    let original = fs::read(fixture.path(WEST)).unwrap();
    let bytes = legacy(&inputs());
    let path = fixture.root.join(FILE);
    fs::write(&path, &bytes).unwrap();
    let marker = fs::File::open(fixture.root.join("rustolia.copy")).unwrap();
    marker.try_lock().unwrap();
    assert!(migrate_ground(&fixture.root, registry()).is_err());
    drop(marker);
    let java = level::SessionLock::try_existing(fixture.root.join("world")).unwrap();
    assert!(migrate_ground(&fixture.root, registry()).is_err());
    drop(java);
    for marker in ["rustolia.flat", "rustolia.terrain"] {
        let marker = fixture.root.join(marker);
        fs::write(&marker, b"conflict").unwrap();
        assert!(migrate_ground(&fixture.root, registry()).is_err());
        fs::remove_file(marker).unwrap();
    }
    assert!(migrate_ground(fixture.root.join("world"), registry()).is_err());
    assert!(migrate_ground(fixture._src.path(), registry()).is_err());
    let empty = tempfile::tempdir().unwrap();
    assert!(migrate_ground(empty.path(), registry()).is_err());
    assert!(fs::read_dir(empty.path()).unwrap().next().is_none());
    fs::write(fixture.root.join("world/level.dat"), b"truncated").unwrap();
    assert!(migrate_ground(&fixture.root, registry()).is_err());
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read(fixture.path(WEST)).unwrap(), original);
    assert!(!fixture.root.join(PENDING).exists());
}
