use super::*;
use rustolia::{
    auxiliary::{EntityPose, EntityRecord},
    chunk::ChunkData,
    level::Dimension,
    random::RandomState,
};
use std::io::ErrorKind;

const POS: ChunkPos = ChunkPos::new(-2, 3);

fn fields<const N: usize>(pairs: [(&str, Tag); N]) -> Tag {
    Tag::Compound(pairs.into_iter().collect())
}

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let data = fields([("uuid", Tag::IntArray(vec![0, 17, 0, 31]))]);
    let metadata = [("DataVersion", Tag::Int(DATA_VERSION)), ("data", data)]
        .into_iter()
        .collect();
    let path = setup(root.path(), &metadata);
    (root, path)
}

// A pinned template shape, without loading terrain exports or a JVM.
fn request(x: i32) -> Tag {
    let id = Tag::String(brute::ID.into());
    let empty = Tag::Compound(Compound::new());
    let doubles = |xyz: [f64; 3]| Tag::List(xyz.map(|n| Tag::Double(n.to_bits())).into());
    let data = fields([
        ("id", id.clone()),
        ("Pos", doubles([f64::from(x) + 0.25, 58., 48.5])),
        ("Motion", doubles([0., -0.0784000015258789, 0.])),
        ("Rotation", Tag::List(vec![Tag::Float(0); 2])),
        ("Brain", fields([("memories", empty.clone())])),
        ("attributes", Tag::List(vec![])),
        ("PersistenceRequired", Tag::Byte(1)),
        ("CanPickUpLoot", Tag::Byte(1)),
        ("CannotHunt", Tag::Byte(1)),
        ("LeftHanded", Tag::Byte(0)),
        ("Health", Tag::Float(50f32.to_bits())),
        ("OnGround", Tag::Byte(1)),
        ("TimeInOverworld", Tag::Int(0)),
        ("Dimension", Tag::Int(-1)),
        ("HandItems", Tag::List(vec![empty.clone(); 2])),
        ("ArmorItems", Tag::List(vec![empty; 4])),
        ("HurtByTimestamp", Tag::Int(0)),
        ("Air", Tag::Short(300)),
        ("Fire", Tag::Short(-1)),
        ("DeathTime", Tag::Short(0)),
        ("HurtTime", Tag::Short(0)),
        ("FallFlying", Tag::Byte(0)),
        ("Invulnerable", Tag::Byte(0)),
        ("PortalCooldown", Tag::Int(0)),
        ("fall_distance", Tag::Double(0)),
        ("AbsorptionAmount", Tag::Float(0)),
    ]);
    fields([
        ("id", id),
        ("entity", data),
        ("block", Tag::IntArray(vec![x, 58, 48])),
        ("rotation", Tag::String("CLOCKWISE_90".into())),
    ])
}

fn terrain(requests: Vec<Tag>) -> ChunkData {
    terrain_at(POS, requests)
}

fn terrain_at(pos: ChunkPos, requests: Vec<Tag>) -> ChunkData {
    let mut nbt = ChunkData::new_flat(pos, 0, 16, &[], "minecraft:nether_wastes")
        .unwrap()
        .into_nbt();
    nbt.insert("rustolia:terrain", Tag::String("bastions".into()));
    nbt.insert(
        "structures",
        fields([(
            "References",
            fields([(
                "minecraft:bastion_remnant",
                Tag::LongArray(vec![pos.packed()]),
            )]),
        )]),
    );
    nbt.insert(PENDING, Tag::List(requests));
    ChunkData::from_nbt(nbt).unwrap()
}

fn streams() -> brute::ChunkRandom {
    brute::ChunkRandom::new(0, POS)
}

fn states(random: &brute::ChunkRandom) -> [RandomState<[u64; 2]>; 2] {
    [random.level().state(), random.identities().state()]
}

fn fails_unchanged(store: &mut Auxiliary<'_>, mut terrain: ChunkData) -> ErrorKind {
    let mut random = streams();
    let before = (states(&random), terrain.to_nbt());
    let error = brute::promote(store, &mut terrain, &mut random).unwrap_err();
    assert_eq!(before, (states(&random), terrain.into_nbt()));
    error.kind()
}

fn existing(id: [u8; 16]) -> Compound {
    let pose = EntityPose {
        pos: [-29., 60., 50.],
        ..Default::default()
    };
    let mut data = EntityRecord::create("pig", id, pose).unwrap();
    data.insert("test:untouched", Tag::Long(9));
    data
}

#[test]
fn invalid_batch_or_destination_never_drains_requests_or_random_streams() {
    let (root, path) = fixture();
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let mut bad = request(-30);
    let Tag::Compound(entry) = &mut bad else {
        unreachable!()
    };
    let Some(Tag::Compound(entity)) = entry.get_mut("entity") else {
        unreachable!()
    };
    entity.insert("DeathTime", Tag::String("bad".into()));
    for invalid in [bad, request(-32), request(-16), Tag::Short(1)] {
        let input = terrain(vec![request(-32), invalid]);
        assert_eq!(fails_unchanged(&mut store, input), ErrorKind::InvalidData);
    }
    let input = terrain(vec![request(-32)]);
    for (key, value) in [
        ("rustolia:terrain", Tag::String("fortresses".into())),
        ("DataVersion", Tag::Int(DATA_VERSION - 1)),
        ("structures", Tag::Compound(Compound::new())),
        ("sections", Tag::List(vec![])),
    ] {
        let mut data = input.to_nbt();
        data.insert(key, value);
        let bad = ChunkData::from_nbt(data).unwrap();
        assert_eq!(fails_unchanged(&mut store, bad), ErrorKind::InvalidData);
    }
    let mut inspect = Auxiliary::inspect(&Dimension {
        id: NETHER.into(),
        path: path.clone(),
    })
    .unwrap();
    assert_eq!(
        fails_unchanged(&mut inspect, input.clone()),
        ErrorKind::PermissionDenied
    );
    drop(store);
    fs::create_dir(path.with_file_name("overworld")).unwrap();
    let mut wrong = Auxiliary::open_disposable(root.path(), "minecraft:overworld").unwrap();
    assert_eq!(
        fails_unchanged(&mut wrong, input.clone()),
        ErrorKind::InvalidData
    );
    drop(wrong);
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    fs::write(path.join("data/paper/metadata.dat"), b"broken").unwrap();
    assert_eq!(fails_unchanged(&mut store, input), ErrorKind::InvalidData);
    assert!(!path.join("entities").exists());
}

#[test]
fn rejected_external_save_preserves_the_old_slot_queue_and_draws() {
    let (root, path) = fixture();
    let dir = path.join("entities");
    fs::create_dir(&dir).unwrap();
    let region = RegionPos::from(POS);
    let mut old = EntityChunk::new(POS).into_nbt();
    old.insert("test:large", Tag::ByteArray(vec![7; 1_100_000]));
    let bytes = write_file(&old).unwrap();
    write_new_region(
        &dir,
        region,
        [RegionChunk {
            chunk: POS,
            timestamp: 21,
            compression: Compression::None,
            bytes: &bytes,
        }],
    )
    .unwrap();
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let input = terrain(vec![request(-32), request(-28)]);
    assert_eq!(fails_unchanged(&mut store, input), ErrorKind::InvalidData);
    let mut file = RegionFile::open(dir, region).unwrap();
    let entry = file.entry(POS).unwrap().unwrap();
    assert!(entry.external);
    assert_eq!(entry.timestamp, 21);
    assert_eq!(file.read(POS).unwrap().unwrap(), bytes);
}

#[test]
fn concurrent_workers_commit_one_batch_and_only_advance_the_winning_streams() {
    let (root, _) = fixture();
    let lock = SessionLock::try_existing(root.path().join("world")).unwrap();
    let barrier = std::sync::Barrier::new(2);
    let barrier = &barrier;
    let store = || Auxiliary::with_lock(root.path(), NETHER, &lock).unwrap();
    let committed = std::thread::scope(|scope| {
        let workers = [1, 2].map(|seed| {
            let mut disk = store();
            scope.spawn(move || {
                let mut nbt = terrain(vec![request(-32), request(-28)]).into_nbt();
                nbt.insert("rustolia:terrain", Tag::String("monster_rooms".into()));
                let mut input = ChunkData::from_nbt(nbt.clone()).unwrap();
                let mut random = brute::ChunkRandom::new(seed, POS);
                let before = states(&random);
                barrier.wait();
                let result = brute::promote(&mut disk, &mut input, &mut random);
                let count = match result {
                    Ok(batch) => {
                        assert!(input.to_nbt().get(PENDING).is_none());
                        batch.spawned()
                    }
                    Err(error) => {
                        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
                        assert_eq!(input.into_nbt(), nbt);
                        0
                    }
                };
                assert_eq!(count != 0, random.level().state() != before[0]);
                assert_eq!(count != 0, random.identities().state() != before[1]);
                count
            })
        });
        workers.map(|worker| worker.join().unwrap())
    });
    assert!(matches!(committed, [0, 2] | [2, 0]));
    assert_eq!(store().entities(POS).unwrap().unwrap().entity_count(), 2);
}

#[test]
fn second_uuid_colliding_with_a_passenger_aborts_the_entire_replacement() {
    let (root, path) = fixture();
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let mut ids = streams().identities().clone();
    ids.next_long();
    ids.next_long();
    let conflict = uuid(
        (ids.next_long() as u64 & !0xf000) | 0x4000,
        (ids.next_long() as u64 & 0x3fff_ffff_ffff_ffff) | (1 << 63),
    );
    let mut old = EntityChunk::new(POS);
    old.insert(existing([3; 16])).unwrap();
    old.insert_passenger([3; 16], existing(conflict)).unwrap();
    store.save_entities(&mut old).unwrap();
    let file = path.join("entities").join(RegionPos::from(POS).name());
    let before = fs::read(&file).unwrap();
    let input = terrain(vec![request(-32), request(-28)]);
    assert_eq!(fails_unchanged(&mut store, input), ErrorKind::InvalidData);
    assert_eq!(fs::read(file).unwrap(), before);
    assert_eq!(store.entities(POS).unwrap().unwrap().as_nbt(), old.as_nbt());
}

#[test]
fn stale_terrain_replay_after_restart_preserves_other_requests_and_removed_brutes() {
    let (root, path) = fixture();
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let mut old = EntityChunk::new(POS);
    old.insert(existing([3; 16])).unwrap();
    store.save_entities(&mut old).unwrap();
    let other = fields([("id", Tag::String("minecraft:hoglin".into()))]);
    let mut input = terrain(vec![request(-32), other.clone(), request(-28)]);
    let mut stale = input.clone();
    let mut random = streams();
    let batch = brute::promote(&mut store, &mut input, &mut random).unwrap();
    assert_eq!(batch.spawned(), 2);
    assert_eq!(input.to_nbt().get(PENDING), Some(&Tag::List(vec![other])));
    let entities = batch.chunk().entities();
    assert_eq!(entities.len(), 3);
    assert_eq!(batch.chunk().record_nbt([3; 16]), Some(&existing([3; 16])));
    let (removed, remaining) = (entities[1].uuid, entities[2].uuid);
    assert_ne!(removed, remaining);
    assert_eq!(entities[2].world_uuid, Some(uuid(17, 31)));
    assert_eq!(removed[6] >> 4, 4);
    assert_eq!(removed[8] >> 6, 2);
    let mut chunk = store.entities(POS).unwrap().unwrap();
    chunk.remove(removed).unwrap();
    store.save_entities(&mut chunk).unwrap();
    drop(store);
    let file = path.join("entities").join(RegionPos::from(POS).name());
    let before = fs::read(&file).unwrap();
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let mut random = streams();
    let state = states(&random);
    let expected = input.to_nbt();
    for queue in [&mut stale, &mut input] {
        let replay = brute::promote(&mut store, queue, &mut random).unwrap();
        assert_eq!(replay.spawned(), 0);
        assert_eq!(replay.chunk().as_nbt(), chunk.as_nbt());
        assert!(replay.chunk().find(remaining).is_some());
        assert!(replay.chunk().find(removed).is_none());
        assert_eq!(queue.to_nbt(), expected);
        assert_eq!(states(&random), state);
    }
    assert_eq!(
        fails_unchanged(&mut store, terrain(vec![request(-32)])),
        ErrorKind::InvalidData
    );
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn restarting_at_a_region_boundary_never_reuses_the_replayed_chunks_streams() {
    let (root, _) = fixture();
    let west = ChunkPos::new(-1, POS.z);
    let east = ChunkPos::new(0, POS.z);
    assert_ne!(RegionPos::from(west), RegionPos::from(east));
    let seed = -9001;
    let mut a = terrain_at(west, vec![request(-1)]);
    let mut stale = a.clone();
    let mut b = terrain_at(east, vec![request(0)]);
    let first = {
        let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
        let mut random = brute::ChunkRandom::new(seed, west);
        let batch = brute::promote(&mut store, &mut a, &mut random).unwrap();
        batch.chunk().entities()[0].uuid
    };

    // Restart with a stale terrain queue and the original pre-spawn seed.
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let mut west_random = brute::ChunkRandom::new(seed, west);
    let before = states(&west_random);
    let replay = brute::promote(&mut store, &mut stale, &mut west_random).unwrap();
    assert_eq!(replay.spawned(), 0);
    assert_eq!(replay.chunk().entities()[0].uuid, first);
    assert_eq!(states(&west_random), before);
    let untouched = b.to_nbt();
    assert_eq!(
        brute::promote(&mut store, &mut b, &mut west_random)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(states(&west_random), before);
    assert_eq!(b.to_nbt(), untouched);
    assert!(store.entities(east).unwrap().is_none());
    let mut east_random = brute::ChunkRandom::new(seed, east);
    assert_ne!(states(&east_random)[0], before[0]);
    assert_ne!(states(&east_random)[1], before[1]);
    let batch = brute::promote(&mut store, &mut b, &mut east_random).unwrap();
    let second = batch.chunk().entities()[0].uuid;
    assert_ne!(first, second);
    drop(store);
    let reopened = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    for (pos, expected) in [(west, first), (east, second)] {
        let chunk = reopened.entities(pos).unwrap().unwrap();
        assert_eq!(chunk.entity_count(), 1);
        assert_eq!(chunk.entities()[0].uuid, expected);
    }
}

#[test]
fn malformed_receipt_cannot_activate_a_saved_root_with_an_already_drained_queue() {
    let (source, _) = fixture();
    let mut store = Auxiliary::open_disposable(source.path(), NETHER).unwrap();
    let mut input = terrain(vec![request(-32)]);
    let mut random = streams();
    let batch = brute::promote(&mut store, &mut input, &mut random).unwrap();
    assert!(input.to_nbt().get(PENDING).is_none());
    let mut fields = batch.chunk().as_nbt().clone();
    let Some(Tag::Compound(receipt)) = fields.get_mut("rustolia:bastion_brutes") else {
        panic!("missing receipt")
    };
    let Some(Tag::List(requests)) = receipt.get_mut("Requests") else {
        panic!("missing requests")
    };
    let Tag::Compound(first) = &mut requests[0] else {
        panic!("missing signature")
    };
    first.insert("Yaw", Tag::Float(45f32.to_bits()));
    let (target, _) = fixture();
    let mut corrupt = Auxiliary::open_disposable(target.path(), NETHER).unwrap();
    let mut entity = EntityChunk::from_nbt(POS, fields).unwrap();
    corrupt.save_entities(&mut entity).unwrap();
    assert_eq!(fails_unchanged(&mut corrupt, input), ErrorKind::InvalidData);
    assert_eq!(
        corrupt.entities(POS).unwrap().unwrap().as_nbt(),
        entity.as_nbt()
    );
}

#[test]
fn restarted_brutes_attach_once_on_the_entity_ticking_owner_and_retire_on_unload() {
    let (root, _) = fixture();
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let mut unrelated = EntityChunk::new(POS);
    unrelated.insert(existing([3; 16])).unwrap();
    store.save_entities(&mut unrelated).unwrap();
    let mut input = terrain(vec![request(-32), request(-28)]);
    let mut random = streams();
    brute::promote(&mut store, &mut input, &mut random).unwrap();
    assert!(input.to_nbt().get(PENDING).is_none());
    drop(store);
    let mut store = Auxiliary::open_disposable(root.path(), NETHER).unwrap();
    let batch = Arc::new(brute::promote(&mut store, &mut input, &mut random).unwrap());
    assert_eq!(batch.spawned(), 0);
    let ids = batch
        .chunk()
        .entities()
        .iter()
        .filter(|r| r.id == brute::ID)
        .map(|r| r.uuid)
        .collect::<Vec<_>>();
    let two = NonZeroUsize::new(2).unwrap();
    let wait = Duration::from_secs(10);
    let executor = Scheduler::new(4, TickRate::new(1000.).unwrap())
        .start(two, two, |_, _, _| {}, |_, _| {})
        .unwrap();
    let live = executor.handle();
    let active = Arc::new(Mutex::new(brute::ActiveBrutes::new(&live, &store).unwrap()));
    assert_eq!(
        active
            .lock()
            .unwrap()
            .activate(&batch, two)
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    let (send, recv) = mpsc::channel();
    for (target, expected) in [
        (ChunkTarget::BlockTicking, Some(ErrorKind::WouldBlock)),
        (ChunkTarget::EntityTicking, None),
    ] {
        let (active, batch, send) = (active.clone(), batch.clone(), send.clone());
        live.schedule_chunk(POS, target, true, Priority::Normal, move |state| {
            state.unwrap();
            let mut active = active.lock().unwrap();
            let result = active.activate(&batch, two);
            if let Some(kind) = expected {
                assert_eq!(result.unwrap_err().kind(), kind);
            } else {
                assert_eq!(result.unwrap(), 2);
                assert!(active.get([3; 16]).is_none());
                assert_eq!(
                    active.activate(&batch, two).unwrap_err().kind(),
                    ErrorKind::AlreadyExists
                );
            }
            send.send(()).unwrap();
        })
        .unwrap();
        recv.recv_timeout(wait).unwrap();
    }
    let (tick, events) = mpsc::channel();
    let (retire, retired) = mpsc::channel();
    for &id in &ids {
        let locked = active.lock().unwrap();
        let member = locked.get(id).unwrap();
        assert_eq!(member.record.uuid, id);
        assert_eq!(batch.chunk().record_nbt(id), Some(&member.saved));
        let (owner, tick) = (live.clone(), tick.clone());
        assert!(member.execute(
            1,
            move |e| {
                assert_eq!(e.chunk, POS);
                assert!(owner.owns(e.chunk));
                tick.send(e.id).unwrap();
            },
            None
        ));
        let retire = retire.clone();
        assert!(member.execute(
            i64::MAX / 2,
            |_| panic!("unloaded mob callback ran"),
            Some(Box::new(move || retire.send(id).unwrap())),
        ));
    }
    let received = [
        events.recv_timeout(wait).unwrap(),
        events.recv_timeout(wait).unwrap(),
    ];
    assert_ne!(received[0], received[1]);
    live.schedule(POS, 1, None, move |_, _| {
        active.lock().unwrap().unload(POS).unwrap();
        send.send(()).unwrap();
    })
    .unwrap();
    recv.recv_timeout(wait).unwrap();
    let retired = [
        retired.recv_timeout(wait).unwrap(),
        retired.recv_timeout(wait).unwrap(),
    ];
    assert!(ids.iter().all(|id| retired.contains(id)));
    executor.shutdown().unwrap();
    let saved = store.entities(POS).unwrap().unwrap();
    assert_eq!(saved.entity_count(), 3);
    assert_eq!(saved.record_nbt([3; 16]), Some(&existing([3; 16])));
}
