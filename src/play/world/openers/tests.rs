use super::*;
use crate::chunk_wire::ChunkIds;
use crate::play::roster::{Pose, Slot};
use crate::registry::VANILLA_SNAPSHOT;
use std::io::Read;

const POS: Pos = [-17, 65, 33];

fn login(world: &World, roster: &Roster, id: u8, pos: [f64; 3]) -> Slot {
    let profile = Profile {
        name: format!("Viewer{id}"),
        id: [id; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(world, &profile).unwrap().unwrap();
    let pose = Pose {
        pos,
        ..Default::default()
    };
    slot.move_to(pose.chunk()).unwrap();
    slot.stage(
        pose,
        Default::default(),
        GameMode::Creative,
        Default::default(),
    );
    let limit = Instant::now() + Duration::from_secs(3);
    while !roster
        .snapshots()
        .iter()
        .any(|p| p.id == slot.id && p.pos == pos)
    {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(1));
    }
    slot
}

fn java(path: &Path) -> Vec<u8> {
    let trace = path.join("openers.bin");
    let result = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        "parity/openers/trace.gradle",
        ":canvas-server:rustoliaOpenersTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .output()
    .unwrap();
    assert!(
        result.status.success()
            && String::from_utf8_lossy(&result.stdout).contains("TRACE opener packets 128"),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    std::fs::read(trace).unwrap()
}

fn compare(input: &mut &[u8], actual: &[Arc<Packet>], what: &str) {
    for packet in actual {
        let mut size = [0; 4];
        input.read_exact(&mut size).unwrap();
        let (expected, rest) = input.split_at(u32::from_be_bytes(size) as usize);
        *input = rest;
        let mut bytes = vec![];
        put_varint(&mut bytes, packet.id as usize);
        bytes.extend(&packet.payload);
        assert_eq!(expected, bytes, "{what}");
    }
    assert_eq!(&input[..4], &[0; 4], "missing packets for {what}");
    *input = &input[4..];
}

#[test]
#[ignore = "requires compiled Canvas and a registry snapshot"]
fn canvas_counters_centers_pitches_and_packets_match_all_storage_directions() {
    let dir = tempfile::tempdir().unwrap();
    let reference = java(dir.path());
    let mut expected = reference.as_slice();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let (mut world, executor) =
        World::open(&dir.path().join("lab"), TickRate::new(100.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    world.effects = Arc::new(Effects::seeded(654, 987));
    world
        .install_ground(
            &dir.path().join("lab"),
            registry.clone(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
    let roster = Roster::start(&world, &PlaySettings::default()).unwrap();
    let center = ChunkPos::new(POS[0] >> 4, POS[2] >> 4);
    let (view, _) = world.watch(center).unwrap();
    let slot = login(&world, &roster, 1, POS.map(f64::from));
    let mut count = 0;
    for facing in ["down", "up", "north", "south", "west", "east"] {
        let state = BlockState::new("minecraft:barrel")
            .with_property("facing", facing)
            .with_property("open", "false");
        assert!(world.set_block(&view, POS, state).unwrap());
        assert_eq!(view.changes().unwrap().count(), 1);
        let change = || {
            let mut packets = slot.effects.drain(false).unwrap();
            let changes = view.changes().unwrap().collect::<Vec<_>>();
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].pos, POS);
            let mut payload = pack_position(POS).to_be_bytes().to_vec();
            put_varint(
                &mut payload,
                registry.block_id(&changes[0].state).unwrap() as usize,
            );
            packets.push(Arc::new(Packet { id: 8, payload }));
            packets
        };
        let a = world.open_barrel(&view, POS).unwrap().unwrap();
        let mut actual = change();
        let b = world.open_barrel(&view, POS).unwrap().unwrap();
        world.release_barrel(&view, a, center).unwrap();
        assert!(slot.effects.drain(false).unwrap().is_empty());
        assert_eq!(view.changes().unwrap().count(), 0);
        world.release_barrel(&view, b, center).unwrap();
        actual.extend(change());
        compare(&mut expected, &actual, facing);
        count += actual.len();
        if matches!(facing, "down" | "up") {
            continue;
        }
        for kind in ["single", "right", "left", "ender"] {
            let mut state = if kind == "ender" {
                BlockState::new("minecraft:ender_chest")
            } else {
                BlockState::new("minecraft:chest").with_property("type", kind)
            };
            state = state
                .with_property("facing", facing)
                .with_property("waterlogged", "false");
            let mut counter = Counter::new(Lid::new(&registry, POS, &state).unwrap());
            let first = counter.enter(&world.effects);
            let second = counter.enter(&world.effects);
            let mut packets = slot.effects.drain(false).unwrap();
            for _ in 0..4 {
                assert!(counter.tick(&world.effects));
            }
            assert!(slot.effects.drain(false).unwrap().is_empty());
            assert!(counter.tick(&world.effects));
            drop(first);
            assert!(counter.tick(&world.effects));
            drop(second);
            assert!(!counter.tick(&world.effects));
            packets.extend(slot.effects.drain(false).unwrap());
            compare(&mut expected, &packets, &format!("{kind} {facing}"));
            count += packets.len();
        }
    }
    assert_eq!(count, 128);
    assert!(expected.is_empty());
    executor.shutdown().unwrap();
}

#[test]
fn broadcasts_use_a_strict_three_dimensional_range_for_each_recipient() {
    let dir = tempfile::tempdir().unwrap();
    let (world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
    let roster = Roster::start(&world, &PlaySettings::default()).unwrap();
    let nearby = login(&world, &roster, 1, [40.5, 80.499, 40.5]);
    let boundary = login(&world, &roster, 2, [40.5, 80.5, 40.5]);
    let distant = login(&world, &roster, 3, [40., 128., 40.]);
    let horizontal = login(&world, &roster, 4, [103.9, 64., 40.]);
    let target = Lid {
        pos: [40, 64, 40],
        block: 1,
        trapped: false,
        cue: Some(Cue {
            origin: [40.5, 64.5, 40.5],
            open: 2,
            close: 3,
        }),
    };
    let mut counter = Counter::new(target);
    let _lease = counter.enter(&world.effects);
    let ids = |slot: &Slot| {
        slot.effects
            .drain(false)
            .unwrap()
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&nearby), [119, 7]);
    assert_eq!(ids(&boundary), [7]);
    assert_eq!(ids(&horizontal), [7]); // outside this lab's two-chunk view
    assert!(ids(&distant).is_empty());
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires a registry snapshot"]
fn reshaping_a_chest_retires_the_old_viewers_and_recenters_the_next_sound() {
    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    world
        .install_ground(dir.path(), registry, Default::default(), Default::default())
        .unwrap();
    let roster = Roster::start(&world, &PlaySettings::default()).unwrap();
    let slot = login(&world, &roster, 1, [0., 64., 41.]);
    let (view, _) = world.watch(ChunkPos::new(-1, 2)).unwrap();
    let left = [-1, 64, 40];
    let right = [0, 64, 40];
    let place = |pos| ChestPair::placement(pos, 0., [0, 1, 0], false, false, |p| view.block(p));
    let check_origin = |x: i32| {
        let packets = slot.effects.drain(false).unwrap();
        let sounds = packets
            .iter()
            .filter(|p| p.id == sound::SOUND)
            .collect::<Vec<_>>();
        assert_eq!(sounds.len(), 1);
        // Three fixed-point coordinates precede volume, pitch and seed.
        let data = &sounds[0].payload;
        assert_eq!(
            i32::from_be_bytes(data[data.len() - 28..data.len() - 24].try_into().unwrap()),
            x
        );
        for pos in if x == 0 {
            vec![left, right]
        } else {
            vec![left]
        } {
            assert!(packets.iter().any(|p| p.id == 7
                && p.payload[..8] == pack_position(pos).to_be_bytes()
                && p.payload[8..10] == [1, 1]));
        }
    };
    assert!(world.set_block(&view, left, place(left)).unwrap());
    let first = world
        .open_lid(&view, OpenLid::Single(left))
        .unwrap()
        .unwrap();
    check_origin(-4);
    let second = place(right);
    let pair = ChestPair::from_half(right, &second).unwrap();
    assert!(world.set_block(&view, right, second).unwrap());
    assert!(first.removed());
    let joined = world
        .open_lid(&view, OpenLid::Double(pair))
        .unwrap()
        .unwrap();
    drop(first);
    check_origin(0);
    assert!(
        world
            .set_block(&view, right, BlockState::new("minecraft:air"))
            .unwrap()
    );
    assert!(joined.removed());
    assert!(
        world
            .open_lid(&view, OpenLid::Double(pair))
            .unwrap()
            .is_none()
    );
    let last = world
        .open_lid(&view, OpenLid::Single(left))
        .unwrap()
        .unwrap();
    drop(joined);
    check_origin(-4);
    assert!(!last.removed());
    drop(last);
    // Check for the last viewer disappearing through the normal owner loop.
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        assert!(Instant::now() < until);
        world.call(view.center, |_| ()).unwrap();
        if slot
            .effects
            .drain(false)
            .unwrap()
            .iter()
            .any(|p| p.id == 7 && p.payload[9] == 0)
        {
            break;
        }
    }
    executor.shutdown().unwrap();
}
