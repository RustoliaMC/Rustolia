use rustolia::auxiliary::{
    Auxiliary, EntityChunk, EntityLimits, EntityPose, EntityRecord, PoiChunk,
};
use rustolia::chunk::DATA_VERSION;
use rustolia::level::{ANVIL_VERSION, Dimension, LevelMetadata, SessionLock, dimension_path};
use rustolia::nbt::{self, Compound, Tag};
use rustolia::region::ChunkPos;
use rustolia::storage::{Compression, RegionChunk, RegionFile, RegionPos, write_new_region};
use std::fs;
use std::io::ErrorKind;

const POS: ChunkPos = ChunkPos::new(-2, 2);
const HOME: [i32; 3] = [-17, -16, 47];
const MEETING: [i32; 3] = [-32, -1, 32];
const ID: &str = "minecraft:overworld";

fn fields<const N: usize>(pairs: [(&str, Tag); N]) -> Tag {
    Tag::Compound(pairs.into_iter().collect())
}

fn pose() -> EntityPose {
    EntityPose {
        pos: [-16.125, 50., 32.],
        motion: [-11., 10., 9.],
        rotation: [91.5, -25.75],
        grounded: true,
    }
}

fn entity(id: &str, n: u8) -> Compound {
    let mut record = EntityRecord::create(id, [n; 16], pose()).unwrap();
    record.insert("plugin:unknown", Tag::LongArray(vec![i64::MIN, i64::MAX]));
    record.insert("Tags", Tag::List(vec![Tag::String("sky".into())]));
    record
}

#[test]
fn preserve_nested_riders_uuid_and_unknown_fields_across_checked_edits() {
    let mut chunk = EntityChunk::new(POS);
    chunk.insert(entity("minecart", 1)).unwrap();
    chunk.insert_passenger([1; 16], entity("pig", 2)).unwrap();
    chunk
        .insert_passenger([2; 16], entity("mod:rider", 255))
        .unwrap();
    assert_eq!(chunk.entity_count(), 3);
    assert_eq!(chunk.entities()[0].id, "minecraft:minecart");
    let nested = chunk.find([255; 16]).unwrap();
    assert_eq!(nested.id, "mod:rider");
    assert_eq!(nested.pose.loaded_motion(), [0., 10., 9.]);
    assert_eq!(nested.state.tags, ["sky"]);
    let before = chunk.as_nbt().clone();
    let mut vehicle = entity("horse", 3);
    vehicle.insert(
        "Passengers",
        Tag::List(vec![Tag::Compound(entity("pig", 2))]),
    );
    assert!(chunk.insert(vehicle).is_err());
    assert!(chunk.insert_passenger([70; 16], entity("pig", 20)).is_err());
    assert!(
        chunk
            .set_pose(
                [1; 16],
                EntityPose {
                    pos: [-16., 51., 32.],
                    ..pose()
                }
            )
            .is_err()
    );
    assert_eq!(chunk.as_nbt(), &before);
    let moved = EntityPose {
        pos: [-25., 55., 44.],
        ..pose()
    };
    chunk.set_pose([1; 16], moved).unwrap();
    assert_eq!(chunk.find([255; 16]).unwrap().pose.pos, [-25., 50., 44.]);
    chunk
        .set_pose(
            [255; 16],
            EntityPose {
                pos: [0., 99., 0.],
                ..pose()
            },
        )
        .unwrap();
    let mut loaded = EntityChunk::from_nbt(POS, chunk.into_nbt()).unwrap();
    assert_eq!(loaded.find([255; 16]).unwrap().pose.pos, [-25., 99., 44.]);
    assert_eq!(
        loaded.record_nbt([255; 16]).unwrap().get("plugin:unknown"),
        entity("pig", 2).get("plugin:unknown")
    );
    let record = loaded.remove([2; 16]).unwrap();
    assert_eq!(loaded.entity_count(), 1);
    assert!(loaded.find([255; 16]).is_none());
    assert!(
        loaded
            .record_nbt([1; 16])
            .unwrap()
            .get("Passengers")
            .is_none()
    );
    loaded.insert(record).unwrap();
    assert_eq!(loaded.entity_count(), 3);
}

#[test]
fn paper_per_type_limits_count_riders_only_on_load_and_skip_discarded_subtrees() {
    let mut chunk = EntityChunk::new(POS);
    chunk.insert(entity("minecart", 1)).unwrap();
    chunk.insert_passenger([1; 16], entity("pig", 2)).unwrap();
    chunk
        .insert_passenger([2; 16], entity("chicken", 3))
        .unwrap();
    chunk.insert(entity("pig", 4)).unwrap();
    let mut skipped = entity("cow", 5);
    skipped.insert("Bukkit.persist", Tag::Byte(0));
    chunk.insert_passenger([1; 16], skipped).unwrap();
    let mut limits = EntityLimits::default();
    limits.set("minecraft:pig", 1).unwrap();
    let order = chunk.load_order(&limits);
    assert_eq!(
        order.iter().map(|r| r.uuid[0]).collect::<Vec<_>>(),
        [1, 2, 3, 5]
    );
    let packed =
        EntityChunk::from_nbt(POS, chunk.packed_for_save(&limits, false).unwrap()).unwrap();
    assert_eq!(packed.entity_count(), 4);
    assert_eq!(packed.entities().len(), 2);
    assert!(packed.find([5; 16]).is_none());
    limits.set("pig", 0).unwrap();
    assert_eq!(chunk.load_order(&limits).len(), 2);
    limits.set("minecart", 0).unwrap();
    assert!(chunk.load_order(&limits).is_empty());
    assert!(chunk.packed_for_save(&limits, false).is_none());
    assert_eq!(
        chunk
            .packed_for_save(&limits, true)
            .unwrap()
            .get("Entities"),
        Some(&Tag::List(vec![]))
    );
    limits.set("pig", -1).unwrap();
    assert_eq!(chunk.load_order(&limits)[0].uuid, [4; 16]);
    assert_eq!(chunk.entity_count(), 5);
}

#[test]
fn malformed_entity_metadata_and_poses_fail_without_partial_insertion() {
    let mut chunk = EntityChunk::new(POS);
    for (key, value) in [
        ("id", Tag::String("Invalid Name".into())),
        ("UUID", Tag::IntArray(vec![1, 2, 3])),
        ("WorldUUIDMost", Tag::Long(8)),
        (
            "Rotation",
            Tag::List(vec![Tag::Float(f32::NAN.to_bits()), Tag::Float(0)]),
        ),
        (
            "Motion",
            Tag::List(vec![Tag::Double(f64::INFINITY.to_bits()); 3]),
        ),
        ("Passengers", Tag::List(vec![Tag::Byte(1)])),
        ("Tags", Tag::List(vec![Tag::String("x".into()); 1025])),
    ] {
        let mut bad = entity("cow", 1);
        bad.insert(key, value);
        assert!(chunk.insert(bad).is_err(), "{key}");
    }
    assert_eq!(chunk.entity_count(), 0);
    let mut root = chunk.into_nbt();
    assert!(EntityChunk::from_nbt(ChunkPos::new(1, 1), root.clone()).is_err());
    root.insert("DataVersion", Tag::Int(DATA_VERSION - 1));
    assert!(EntityChunk::from_nbt(POS, root).is_err());
}

#[test]
fn deep_passenger_trees_respect_the_file_depth_limit() {
    let mut rider = entity("pig", 255);
    for n in (1..255).rev() {
        let mut parent = entity("pig", n);
        parent.insert("Passengers", Tag::List(vec![Tag::Compound(rider)]));
        rider = parent;
    }
    let mut chunk = EntityChunk::new(POS);
    chunk.insert(rider).unwrap();
    assert_eq!(chunk.entity_count(), 255);
    assert!(chunk.find([255; 16]).is_some());
    assert!(chunk.insert_passenger([255; 16], entity("pig", 0)).is_err());
    assert_eq!(chunk.load_order(&EntityLimits::default()).len(), 255);
    let moved = EntityPose {
        pos: [-26., 57., 41.],
        ..pose()
    };
    chunk.set_pose([1; 16], moved).unwrap();
    assert_eq!(chunk.find([255; 16]).unwrap().pose.pos, [-26., 50., 41.]);
    let packed = chunk
        .packed_for_save(&EntityLimits::default(), false)
        .unwrap();
    let bytes = nbt::write_file(&packed).unwrap();
    let copy = nbt::read_file(&bytes, nbt::Limits::uncompressed()).unwrap();
    assert_eq!(
        EntityChunk::from_nbt(POS, copy).unwrap().entity_count(),
        255
    );
}

#[test]
fn poi_occupancy_has_zero_single_and_shared_ticket_limits() {
    let mut chunk = PoiChunk::new(POS);
    assert!(chunk.is_empty());
    chunk.set_valid(0, false).unwrap();
    assert!(!chunk.is_empty());
    chunk.set_valid(0, true).unwrap();
    assert!(chunk.is_empty());
    assert!(chunk.insert(HOME, "home").unwrap());
    assert!(!chunk.insert(HOME, "minecraft:home").unwrap());
    assert!(chunk.insert(HOME, "meeting").is_err());
    assert!(chunk.record(HOME).unwrap().has_space());
    assert_eq!(chunk.record(HOME).unwrap().is_occupied(), Some(false));
    assert!(chunk.acquire_ticket(HOME).unwrap());
    assert!(!chunk.acquire_ticket(HOME).unwrap());
    assert_eq!(chunk.record(HOME).unwrap().is_occupied(), Some(true));
    chunk.insert(MEETING, "meeting").unwrap();
    for _ in 0..32 {
        assert!(chunk.acquire_ticket(MEETING).unwrap());
    }
    assert!(!chunk.acquire_ticket(MEETING).unwrap());
    let rod = [-31, 8, 35];
    chunk.insert(rod, "lightning_rod").unwrap();
    assert!(!chunk.acquire_ticket(rod).unwrap());
    assert!(!chunk.release_ticket(rod).unwrap());
    let mut loaded = PoiChunk::from_nbt(POS, chunk.into_nbt()).unwrap();
    assert_eq!(loaded.sections()[&-1].records.len(), 2);
    assert_eq!(loaded.record(MEETING).unwrap().free_tickets, 0);
    for _ in 0..32 {
        assert!(loaded.release_ticket(MEETING).unwrap());
    }
    assert!(!loaded.release_ticket(MEETING).unwrap());
    assert!(loaded.remove(HOME).unwrap().get("free_tickets").is_none());
    assert!(loaded.remove(HOME).is_none());
    assert!(loaded.acquire_ticket(HOME).is_err());
    assert!(loaded.insert([0; 3], "home").is_err());
}

fn poi_root(y: &str, records: Vec<Tag>) -> Compound {
    [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        (
            "Sections",
            fields([(y, fields([("Records", Tag::List(records))]))]),
        ),
    ]
    .into_iter()
    .collect()
}

#[test]
fn poi_validation_checks_positions_duplicates_and_capacity_and_preserves_unknown_types() {
    let make = |position: [i32; 3], id: &str, n| {
        fields([
            ("pos", Tag::IntArray(position.into())),
            ("type", Tag::String(id.into())),
            ("free_tickets", Tag::Int(n)),
        ])
    };
    let record = make(HOME, "home", 1);
    for invalid in [
        poi_root("-1", vec![make([0; 3], "home", 0)]),
        poi_root("-1", vec![make(HOME, "home", 2)]),
        poi_root("-1", vec![make(HOME, "meeting", -1)]),
        poi_root("-1", vec![record.clone(), record.clone()]),
        poi_root("0", vec![record.clone()]),
        poi_root("-01", vec![record]),
    ] {
        assert!(PoiChunk::from_nbt(POS, invalid).is_err());
    }
    let root = poi_root("-1", vec![make(HOME, "mod:desk", 99)]);
    let mut chunk = PoiChunk::from_nbt(POS, root.clone()).unwrap();
    assert!(!chunk.sections()[&-1].valid);
    assert_eq!(chunk.record(HOME).unwrap().is_occupied(), None);
    assert!(chunk.acquire_ticket(HOME).is_err());
    assert_eq!(chunk.as_nbt(), &root);
}

#[cfg(any(target_os = "linux", windows))]
fn lab() -> (tempfile::TempDir, Dimension) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let world = root.join("world");
    let path = dimension_path(&world, ID).unwrap();
    fs::create_dir_all(&path).unwrap();
    let level = fields([
        ("version", Tag::Int(ANVIL_VERSION)),
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("Version", fields([("Id", Tag::Int(DATA_VERSION))])),
    ]);
    LevelMetadata::from_nbt([("Data", level)].into_iter().collect())
        .unwrap()
        .write_new(world.join("level.dat"))
        .unwrap();
    drop(SessionLock::create_new(&world).unwrap());
    fs::write(
        root.join("rustolia.copy"),
        b"Rustolia disposable world copy v1\n",
    )
    .unwrap();
    (
        dir,
        Dimension {
            id: ID.to_owned(),
            path,
        },
    )
}

#[test]
#[cfg(any(target_os = "linux", windows))]
fn edits_require_a_locked_copy_and_reject_unallocated_or_stale_revisions() {
    let (dir, dimension) = lab();
    let root = dir.path();
    let mut inspect = Auxiliary::inspect(&dimension).unwrap();
    assert!(inspect.poi(POS).unwrap().is_none());
    let mut chunk = PoiChunk::new(POS);
    assert_eq!(
        inspect.save_poi(&mut chunk).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert!(!dimension.poi_dir().exists());
    let mut store = Auxiliary::open_disposable(root, ID).unwrap();
    assert!(Auxiliary::open_disposable(root, ID).is_err());
    chunk.insert(HOME, "home").unwrap();
    store.save_poi(&mut chunk).unwrap();
    let mut stale = store.poi(POS).unwrap().unwrap();
    chunk.acquire_ticket(HOME).unwrap();
    store.save_poi(&mut chunk).unwrap();
    assert_eq!(
        store.save_poi(&mut stale).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert!(store.save_poi(&mut PoiChunk::new(POS)).is_err());
    assert_eq!(
        inspect
            .poi(POS)
            .unwrap()
            .unwrap()
            .record(HOME)
            .unwrap()
            .free_tickets,
        0
    );
    fs::remove_file(root.join("rustolia.copy")).unwrap();
    assert!(store.save_poi(&mut chunk).is_err());
    drop(store);
    assert!(!SessionLock::is_locked(root.join("world")).unwrap());
    assert!(Auxiliary::open_disposable(root, ID).is_err());
}

#[test]
#[cfg(any(target_os = "linux", windows))]
fn borrowed_locks_are_checked_against_the_copied_world() {
    let (a, _) = lab();
    let (b, _) = lab();
    let world = a.path().join("world");
    let lock = SessionLock::try_existing(&world).unwrap();
    assert!(lock.guards(&world).unwrap());
    assert!(!lock.guards(b.path().join("world")).unwrap());
    assert!(Auxiliary::with_lock(b.path(), ID, &lock).is_err());
    assert!(Auxiliary::with_lock(a.path(), "test:../../outside", &lock).is_err());
    let mut store = Auxiliary::with_lock(a.path(), ID, &lock).unwrap();
    let mut entities = EntityChunk::new(POS);
    entities.insert(entity("pig", 1)).unwrap();
    store.save_entities(&mut entities).unwrap();
    #[cfg(unix)]
    {
        fs::rename(world.join("session.lock"), world.join("old.lock")).unwrap();
        drop(SessionLock::create_new(&world).unwrap());
        assert!(!lock.guards(&world).unwrap());
        assert!(store.save_entities(&mut entities).is_err());
    }
}

#[test]
#[cfg(target_os = "linux")]
fn symlinked_region_paths_and_intermediate_directories_are_rejected() {
    use std::os::unix::fs::symlink;
    let (a, dimension) = lab();
    let (b, other) = lab();
    let mut store = Auxiliary::open_disposable(a.path(), ID).unwrap();
    let mut poi = PoiChunk::new(POS);
    symlink(&other.path, dimension.poi_dir()).unwrap();
    assert!(store.save_poi(&mut poi).is_err());
    assert!(store.poi(POS).is_err());
    assert!(!other.path.join(RegionPos::from(POS).name()).exists());
    fs::remove_file(dimension.poi_dir()).unwrap();
    let namespace = b.path().join("world/dimensions/minecraft");
    fs::rename(&namespace, b.path().join("old")).unwrap();
    symlink(a.path().join("world/dimensions/minecraft"), namespace).unwrap();
    assert!(Auxiliary::open_disposable(b.path(), ID).is_err());
}

#[test]
#[cfg(any(target_os = "linux", windows))]
fn external_records_are_inspectable_and_survive_a_neighboring_inline_save() {
    let (dir, dimension) = lab();
    let folder = dimension.entities_dir();
    fs::create_dir(&folder).unwrap();
    let mut root = EntityChunk::new(POS).into_nbt();
    root.insert("plugin:large", Tag::ByteArray(vec![3; 1_100_000]));
    let bytes = nbt::write_file(&root).unwrap();
    let region = RegionPos::from(POS);
    write_new_region(
        &folder,
        region,
        [RegionChunk {
            chunk: POS,
            timestamp: 42,
            compression: Compression::None,
            bytes: &bytes,
        }],
    )
    .unwrap();
    let mut store = Auxiliary::open_disposable(dir.path(), ID).unwrap();
    let mut large = store.entities(POS).unwrap().unwrap();
    assert_eq!(large.as_nbt(), &root);
    assert!(store.save_entities(&mut large).is_err());
    let mut neighbor = EntityChunk::new(ChunkPos::new(-1, 2));
    store.save_entities(&mut neighbor).unwrap();
    let mut file = RegionFile::open(&folder, region).unwrap();
    let saved = file.entry(POS).unwrap().unwrap();
    assert!(saved.external);
    assert_eq!(saved.timestamp, 42);
    assert_eq!(file.read(POS).unwrap().unwrap(), bytes);
}
