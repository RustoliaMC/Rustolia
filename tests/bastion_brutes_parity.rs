//! Seeded template requests, entity finalization and entity-region round trips.
use rustolia::{
    auxiliary::{Auxiliary, EntityChunk, EntityLimits},
    chunk::DATA_VERSION,
    climate::BiomePreset,
    generation::{Generator, brute},
    level::{ANVIL_VERSION, LevelMetadata, SessionLock, dimension_path},
    nbt::{Compound, Tag, read_file, read_network, write_file},
    queue::Priority,
    random::{RandomSource, XoroshiroRandomSource},
    region::ChunkPos,
    registry::{RegistrySnapshot, VANILLA_SNAPSHOT},
    scheduler::{ChunkTarget, Scheduler},
    storage::{Compression, RegionChunk, RegionFile, RegionPos, write_new_region},
    tick::TickRate,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

#[cfg(any(target_os = "linux", windows))]
#[path = "bastion_brutes_parity/native.rs"]
mod native;

const NETHER: &str = "minecraft:the_nether";
const PENDING: &str = "rustolia:pending_structure_spawns";

fn setup(root: &Path, metadata: &Compound) -> PathBuf {
    let world = root.join("world");
    let dimension = dimension_path(&world, NETHER).unwrap();
    let data = dimension.join("data/paper");
    fs::create_dir_all(&data).unwrap();
    fs::write(
        root.join("rustolia.copy"),
        b"Rustolia disposable world copy v1\n",
    )
    .unwrap();
    let info = Tag::Compound(
        [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            (
                "Version",
                Tag::Compound([("Id", Tag::Int(DATA_VERSION))].into_iter().collect()),
            ),
            ("version", Tag::Int(ANVIL_VERSION)),
        ]
        .into_iter()
        .collect(),
    );
    LevelMetadata::from_nbt([("Data", info)].into_iter().collect())
        .unwrap()
        .write_new(world.join("level.dat"))
        .unwrap();
    drop(SessionLock::create_new(world).unwrap());
    fs::write(
        data.join("metadata.dat"),
        Compression::Gzip
            .encode(&write_file(metadata).unwrap())
            .unwrap(),
    )
    .unwrap();
    dimension
}

fn read(value: &str) -> Compound {
    let (pairs, remaining) = value.as_bytes().as_chunks::<2>();
    assert!(remaining.is_empty());
    let bytes = pairs
        .iter()
        .map(|v| u8::from_str_radix(std::str::from_utf8(v).unwrap(), 16).unwrap())
        .collect::<Vec<_>>();
    let Tag::Compound(data) = read_network(&bytes, Default::default()).unwrap() else {
        panic!()
    };
    data
}
fn uuid(high: u64, low: u64) -> [u8; 16] {
    ((u128::from(high) << 64) | u128::from(low)).to_be_bytes()
}
fn java(verify: Option<&Path>) -> String {
    let mut command = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    });
    command.env_remove("RUSTOLIA_BRUTES_VERIFY");
    if let Some(dir) = verify {
        command.env("RUSTOLIA_BRUTES_VERIFY", dir);
    }
    let result = command
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/terrain/bastion_brutes.gradle",
            ":canvas-server:rustoliaBastionBrutes",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

fn dispatch(store: &Auxiliary<'_>, batches: Vec<brute::Promotion>) {
    let two = NonZeroUsize::new(2).unwrap();
    let executor = Scheduler::new(4, TickRate::new(1000.).unwrap())
        .start(two, two, |_, _, _| {}, |_, _| {})
        .unwrap();
    let live = executor.handle();
    let active = Arc::new(Mutex::new(brute::ActiveBrutes::new(&live, store).unwrap()));
    let (send, events) = mpsc::channel();
    let mut unique = BTreeSet::new();
    for batch in batches {
        let pos = batch.chunk().pos();
        let count = batch.spawned();
        let (active, send, owner) = (active.clone(), send.clone(), live.clone());
        live.schedule_chunk(
            pos,
            ChunkTarget::EntityTicking,
            true,
            Priority::Normal,
            move |state| {
                state.unwrap();
                let mut active = active.lock().unwrap();
                assert_eq!(active.activate(&batch, two).unwrap(), count);
                for record in batch.chunk().entities() {
                    let mob = active.get(record.uuid).unwrap();
                    assert_eq!(&mob.record, record);
                    assert_eq!(Some(&mob.saved), batch.chunk().record_nbt(record.uuid));
                    let (send, owner, uuid) = (send.clone(), owner.clone(), record.uuid);
                    assert!(mob.execute(
                        1,
                        move |tick| {
                            assert_eq!(tick.chunk, pos);
                            assert!(owner.owns(pos));
                            send.send(uuid).unwrap();
                        },
                        None
                    ));
                }
            },
        )
        .unwrap();
        for _ in 0..count {
            assert!(unique.insert(events.recv_timeout(Duration::from_secs(10)).unwrap()));
        }
    }
    assert_eq!(unique.len(), 38);
    drop(active);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires assembled Canvas, JDK 25 and all Nether terrain exports"]
fn bastion_brute_finalization_matches_canvas() {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let generator = Generator::load(registry, BiomePreset::Nether, 0)
        .unwrap()
        .with_bastions()
        .unwrap();
    let trace = java(None);
    let files = tempfile::tempdir().unwrap();
    let dir = files.path();
    let metadata = read(
        trace
            .lines()
            .find_map(|s| s.strip_prefix("METADATA "))
            .unwrap(),
    );
    let dimension = setup(dir, &metadata);
    let mut store = Auxiliary::open_disposable(dir, NETHER).unwrap();
    let mut batches = BTreeMap::new();
    for row in trace.lines().filter(|s| s.starts_with("BATCH ")) {
        let f = row.split_whitespace().collect::<Vec<_>>();
        let dest = ChunkPos::new(f[1].parse().unwrap(), f[2].parse().unwrap());
        let expected = read(f[3]);
        let next = (f[4].parse::<i64>().unwrap(), f[5].parse::<i64>().unwrap());
        assert!(batches.insert(dest, (expected, next)).is_none());
    }
    assert_eq!(batches.len(), 23);
    let mut cases = BTreeMap::new();
    let mut styles = BTreeSet::new();
    let mut rotations = BTreeSet::new();
    let mut left = 0;
    for row in trace.lines().filter(|s| s.starts_with("BRUTE ")) {
        let f = row.split_whitespace().collect::<Vec<_>>();
        let source = ChunkPos::new(f[1].parse().unwrap(), f[2].parse().unwrap());
        styles.insert(source);
        let index = f[3].parse::<u64>().unwrap();
        let req = read(f[4]);
        let Some(Tag::IntArray(block)) = req.get("block") else {
            panic!()
        };
        let dest = ChunkPos::new(block[0] >> 4, block[2] >> 4);
        let expected = read(f[5]);
        cases.entry(dest).or_insert_with(Vec::new).push((
            index,
            req,
            expected,
            f[6].parse::<i64>().unwrap(),
        ));
    }
    assert_eq!(cases.len(), 23);
    let mut regions = BTreeMap::new();
    let mut promoted = Vec::new();
    let mut count = 0;
    for (&dest, rows) in &cases {
        let mut terrain = generator.generate(dest).unwrap();
        let mut expected_terrain = terrain.to_nbt();
        let Some(Tag::List(records)) = expected_terrain.get_mut(PENDING) else {
            panic!("missing {dest:?}")
        };
        let mut entities = EntityChunk::new(dest);
        let mut found = BTreeSet::new();
        for request in records.iter() {
            let Tag::Compound(request) = request else {
                panic!()
            };
            if request.get("id") != Some(&Tag::String(brute::ID.into())) {
                continue;
            }
            let (index, _, expected, next) = rows
                .iter()
                .find(|(_, r, _, _)| r == request)
                .expect("unexpected Rust brute");
            assert!(found.insert(*index));
            let uid = uuid(123, 456 + index);
            let world = uuid(17, 31);
            let mut rng = XoroshiroRandomSource::new(123 + *index as i64);
            let mut bad = request.clone();
            bad.insert("rotation", Tag::String("INVALID".into()));
            let before = rng.state();
            assert!(brute::finalize(&bad, dest, uid, world, &mut rng).is_err());
            assert!(
                brute::finalize(
                    request,
                    ChunkPos::new(dest.x + 1, dest.z),
                    uid,
                    world,
                    &mut rng
                )
                .is_err()
            );
            assert_eq!(before, rng.state());
            let entity = brute::finalize(request, dest, uid, world, &mut rng).unwrap();
            assert_eq!(rng.next_long(), *next);
            assert_eq!(&entity, expected, "{dest:?} brute {index}");
            entities.insert(entity.clone()).unwrap();
            assert!(entities.insert(entity).is_err());
            let record = entities.find(uid).unwrap();
            assert_eq!(record.world_uuid, Some(world));
            rotations.insert(record.pose.rotation[0] as i32);
            if expected.get("LeftHanded") == Some(&Tag::Byte(1)) {
                left += 1;
            }
            count += 1;
        }
        assert_eq!(found.len(), rows.len());
        records.retain(|r| !matches!(r, Tag::Compound(entry) if entry.get("id") == Some(&Tag::String(brute::ID.into()))));
        if records.is_empty() {
            expected_terrain.remove(PENDING);
        }
        let mut random = brute::ChunkRandom::new(generator.seed(), dest);
        let batch = brute::promote(&mut store, &mut terrain, &mut random).unwrap();
        assert_eq!(batch.spawned(), rows.len());
        assert_eq!(terrain.into_nbt(), expected_terrain);
        let (expected, next) = &batches[&dest];
        assert_eq!(
            (
                random.level().clone().next_long(),
                random.identities().clone().next_long()
            ),
            *next
        );
        let mut saved = batch.chunk().as_nbt().clone();
        assert!(saved.remove("rustolia:bastion_brutes").is_some());
        assert_eq!(&saved, expected, "batch at {dest:?}");
        promoted.push(batch);
        let packed = entities
            .packed_for_save(&EntityLimits::default(), false)
            .unwrap();
        let region = RegionPos::from(dest);
        regions
            .entry((region.x, region.z))
            .or_insert_with(Vec::new)
            .push((dest, write_file(&packed).unwrap()));
    }
    for (&(x, z), entries) in &regions {
        let region = RegionPos { x, z };
        write_new_region(
            dir,
            region,
            entries.iter().map(|(chunk, bytes)| RegionChunk {
                chunk: *chunk,
                timestamp: 1,
                compression: Compression::Deflate,
                bytes,
            }),
        )
        .unwrap();
        let mut file = RegionFile::open(dir, region).unwrap();
        for (dest, raw) in entries {
            let bytes = file.read(*dest).unwrap().unwrap();
            assert_eq!(&bytes, raw);
            let chunk =
                EntityChunk::from_nbt(*dest, read_file(&bytes, Default::default()).unwrap())
                    .unwrap();
            assert_eq!(chunk.entity_count(), cases[dest].len());
            for (index, _, expected, _) in &cases[dest] {
                assert_eq!(chunk.record_nbt(uuid(123, 456 + index)), Some(expected));
            }
        }
    }
    assert_eq!((styles.len(), rotations.len(), count, left), (4, 4, 38, 2));
    assert_eq!((cases.len(), regions.len()), (23, 4));
    dispatch(&store, promoted);
    drop(store);
    let verify = java(Some(&dimension.join("entities")));
    assert_eq!(
        verify
            .lines()
            .filter(|s| s.starts_with("RELOADED "))
            .count(),
        23
    );
}
