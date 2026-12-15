use rustolia::auxiliary::{Auxiliary, EntityPose, EntityRecord, PoiType};
use rustolia::chunk::{BlockState, DATA_VERSION};
use rustolia::level::{ANVIL_VERSION, LevelMetadata, SessionLock};
use rustolia::nbt::Tag;
use rustolia::region::ChunkPos;
use rustolia::storage::{Compression, RegionFile, RegionPos};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const POS: ChunkPos = ChunkPos::new(-33, 65);
const MEETING: [i32; 3] = [-528, -17, 1040];
const HOME: [i32; 3] = [-513, -19, 1055];
const BEEHIVE: [i32; 3] = [-520, -27, 1047];

fn setup(path: &Path) {
    let world = path.join("world");
    fs::create_dir(&world).unwrap();
    fs::write(
        path.join("rustolia.copy"),
        b"Rustolia disposable world copy v1\n",
    )
    .unwrap();
    let version = Tag::Compound([("Id", Tag::Int(DATA_VERSION))].into_iter().collect());
    let data = Tag::Compound(
        [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("Version", version),
            ("version", Tag::Int(ANVIL_VERSION)),
        ]
        .into_iter()
        .collect(),
    );
    LevelMetadata::from_nbt([("Data", data)].into_iter().collect())
        .unwrap()
        .write_new(world.join("level.dat"))
        .unwrap();
    drop(SessionLock::create_new(world).unwrap());
}

fn mappings(root: &Path) {
    let mappings = fs::read_to_string(root.join("mappings")).unwrap();
    let mut seen = HashSet::new();
    for row in mappings.lines() {
        let columns: Vec<_> = row.split_ascii_whitespace().collect();
        let mut state = BlockState::new(columns[0]);
        if columns[1] != "-" {
            state = state.with_property("part", columns[1]);
        }
        let kind = PoiType::for_block(&state);
        if columns[2] == "-" {
            assert!(kind.is_none(), "{row}");
        } else {
            let kind = kind.unwrap_or_else(|| panic!("missing POI {row}"));
            assert_eq!(kind.id, columns[2], "{row}");
            assert_eq!(kind.max_tickets, columns[3].parse::<i32>().unwrap());
            assert_eq!(kind.valid_range, columns[4].parse::<i32>().unwrap());
            seen.insert(kind.id);
        }
    }
    assert_eq!(seen.len(), 21);
}

fn id(n: u8) -> [u8; 16] {
    ((1u128 << 127) | u128::from(n)).to_be_bytes()
}

fn edit(root: &Path) {
    let mut store = Auxiliary::open_disposable(root, "minecraft:overworld").unwrap();
    let mut entities = store.entities(POS).unwrap().unwrap();
    assert_eq!(entities.entity_count(), 3);
    let cart = &entities.entities()[0];
    assert_eq!(cart.id, "minecraft:minecart");
    assert_eq!(cart.passengers[0].id, "minecraft:pig");
    assert_eq!(cart.passengers[0].passengers[0].uuid, id(3));
    assert_eq!(cart.ticks_lived, 300);
    assert_eq!(cart.state.fire_ticks, -20);
    assert_eq!(cart.state.air, Some(299));
    assert_eq!(cart.state.fall_distance, 2.25);
    assert_eq!(cart.state.portal_cooldown, 7);
    assert!(cart.state.no_gravity);
    assert_eq!(cart.spawn_reason.as_deref(), Some("NATURAL"));
    assert_eq!(
        cart.world_uuid,
        Some(((u128::from(u64::MAX) << 64) | 2).to_be_bytes())
    );
    assert_eq!(cart.origin_world, Some(((3u128 << 64) | 4).to_be_bytes()));
    assert_eq!(cart.origin, Some([0., 34.5, 50.]));
    assert!(cart.freeze_locked);
    let pose = EntityPose {
        pos: [-524.75, 74., 1043.5],
        motion: [0.; 3],
        rotation: [88.5, -1.25],
        grounded: false,
    };
    entities.set_pose(id(1), pose).unwrap();
    entities
        .insert(EntityRecord::create("cow", id(4), pose).unwrap())
        .unwrap();
    store.save_entities(&mut entities).unwrap();
    let mut poi = store.poi(POS).unwrap().unwrap();
    assert!(poi.sections()[&-2].valid);
    assert!(!poi.sections()[&0].valid);
    assert_eq!(poi.record(MEETING).unwrap().free_tickets, 29);
    assert_eq!(poi.record(HOME).unwrap().free_tickets, 0);
    assert!(poi.acquire_ticket(MEETING).unwrap());
    assert!(!poi.acquire_ticket(HOME).unwrap());
    assert!(poi.release_ticket(HOME).unwrap());
    assert!(poi.insert(BEEHIVE, "minecraft:beehive").unwrap());
    store.save_poi(&mut poi).unwrap();
    let dimension = root.join("world/dimensions/minecraft/overworld");
    for (folder, compression) in [("entities", Compression::Lz4), ("poi", Compression::Gzip)] {
        let region = RegionFile::open(dimension.join(folder), RegionPos::from(POS)).unwrap();
        assert_eq!(region.entry(POS).unwrap().unwrap().compression, compression);
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_reads_rust_edits_to_entity_and_poi_anvil_records() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    setup(root);
    let log = root.join("gradle.log");
    let stdout = fs::File::create(&log).unwrap();
    let stderr = stdout.try_clone().unwrap();
    let mut child = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/auxiliary/trace.gradle",
        ":canvas-server:rustoliaAuxiliaryTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .stdout(Stdio::from(stdout))
    .stderr(Stdio::from(stderr))
    .spawn()
    .expect("start Gradle");
    let start = Instant::now();
    while !root.join("ready").exists() {
        if child.try_wait().unwrap().is_some() {
            panic!(
                "Canvas fixture failed\n{}",
                fs::read_to_string(&log).unwrap()
            );
        }
        if start.elapsed() > Duration::from_secs(240) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("Canvas fixture did not start");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let result = std::panic::catch_unwind(|| {
        edit(root);
        mappings(root);
    });
    fs::write(root.join("done"), []).unwrap();
    let status = child.wait().unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
    let log = fs::read_to_string(log).unwrap();
    assert!(
        status.success() && log.lines().any(|row| row == "TRACE passed"),
        "Canvas verification failed\n{log}"
    );
}
