use rustolia::drops::*;
use rustolia::experience::*;
use rustolia::nbt::{self, Limits, Tag};
use rustolia::player_data::{PlayerData, PlayerPose};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::process::Command;

const ID: i32 = 16397;
const POS: [f64; 3] = [-17.25, 68.25, 8.5];
const VELOCITY: [f64; 3] = [0.32, 0.2, -0.07];

fn uuid(a: i64, b: i64) -> [u8; 16] {
    let mut result = [0; 16];
    result[..8].copy_from_slice(&a.to_be_bytes());
    result[8..].copy_from_slice(&b.to_be_bytes());
    result
}

fn read<const N: usize>(stream: &mut &[u8]) -> [u8; N] {
    let (head, tail) = stream.split_at(N);
    *stream = tail;
    head.try_into().unwrap()
}

fn packet(stream: &mut &[u8], id: u32, body: &[u8]) {
    let len = u32::from_be_bytes(read(stream)) as usize;
    let (packet, tail) = stream.split_at(len);
    *stream = tail;
    assert_eq!(u32::from(packet[0]), id);
    assert_eq!(&packet[1..], body, "packet {id}");
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_awards_player_progress_orbs_pickup_storage_and_packets() {
    let registry = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let build = |id: i32, value: i32| {
        Orb::new(id, uuid(-44, i64::from(id - ID) + 93), value, POS, VELOCITY).unwrap()
    };
    let orb = build(ID, 130001);
    let mut rust = orb.to_nbt().unwrap();
    rust.insert("Count", Tag::Int(7));
    rust.insert("Age", Tag::Short(333));
    let mut player = PlayerData::new_creative("XPtest", [9; 16], PlayerPose::default()).unwrap();
    let mut xp = Experience {
        progress: 0.75,
        level: 15,
        total: 333,
        seed: -444,
        score: 777,
    };
    player.set_experience(xp).unwrap();
    fs::write(
        root.join("player.nbt"),
        nbt::write_file(player.as_nbt()).unwrap(),
    )
    .unwrap();
    fs::write(root.join("rust.nbt"), nbt::write_file(&rust).unwrap()).unwrap();
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/experience/trace.gradle",
        ":canvas-server:rustoliaExperienceTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .output()
    .expect("start Gradle");
    assert!(
        output.status.success(),
        "Canvas experience trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let java =
        nbt::read_file(&fs::read(root.join("java.nbt")).unwrap(), Limits::default()).unwrap();
    for (name, tag) in java.iter() {
        rust.insert(name.clone(), tag.clone());
    }
    let loaded = Orb::from_nbt(ID, &rust).unwrap();
    assert_eq!(
        (loaded.value(), loaded.count(), loaded.age()),
        (160001, 4, 333)
    );
    assert_eq!(loaded.to_nbt().unwrap(), rust);
    let Some(Tag::Compound(paper)) = rust.get("Paper.ExpData") else {
        panic!("missing orb metadata")
    };
    assert_eq!(paper.get("reason"), Some(&Tag::String("FURNACE".into())));
    assert_eq!(paper.get("source"), Some(&Tag::IntArray(vec![0, 1, 0, 2])));
    assert_eq!(paper.get("trigger"), Some(&Tag::IntArray(vec![0, 3, 0, 4])));
    let trace = fs::read(root.join("trace")).unwrap();
    let data = &mut trace.as_slice();
    packet(data, ADD_ENTITY, &orb.spawn_packet(registry).unwrap());
    packet(data, SET_ENTITY_MOTION, &orb.motion_packet());
    packet(data, ENTITY_POSITION_SYNC, &orb.position_packet());
    packet(data, SET_ENTITY_DATA, &orb.metadata_packet());
    packet(data, TAKE_ITEM_ENTITY, &orb.collect_packet(517));
    packet(data, REMOVE_ENTITIES, &orb.remove_packet());
    xp = Experience::default();
    for points in [
        1, 2, 4, 17, 291, 300, 780, 1, 1234, -200, -1341, -33, -20000, 100000, 9, -56789,
    ] {
        xp.give(points);
        assert_eq!(xp.needed(), i32::from_be_bytes(read(data)));
        packet(data, SET_EXPERIENCE, &xp.packet());
    }
    for threshold in [
        1, 3, 7, 17, 37, 73, 149, 307, 617, 1237, 2477, 4957, 9923, 19853, 39709, 79423, 158849,
        317701, 635413, 1270849, 2541701, 5083423, 10166857, 20333759, 40667527, 81335063,
        162670129,
    ] {
        for i in threshold - 1..=threshold + 1 {
            let value = orb_value(i);
            assert_eq!(value, i32::from_be_bytes(read(data)));
            assert_eq!(
                i32::from(build(ID, value).icon()),
                i32::from_be_bytes(read(data))
            );
        }
    }
    for fast_orbs in [false, true] {
        let settings = OrbSettings {
            fast_orbs,
            ..Default::default()
        };
        for delta in -84..=84 {
            for value in [1, 17] {
                let mut original = build(ID, 17);
                let mut next = build(ID + delta, value);
                let can = read::<1>(data) == [1];
                // Java's static matcher compares a group representative,
                // which may have the same id as the orb being tested.
                if delta == 0 {
                    let mut random = rustolia::random::LegacyRandomSource::new(21);
                    let same = Orb::merge_award(
                        std::slice::from_mut(&mut original),
                        POS,
                        value,
                        &OrbSettings {
                            groups_per_area: 1,
                            ..settings
                        },
                        &mut random,
                    );
                    assert_eq!(same, can);
                } else {
                    assert_eq!(next.try_merge(&mut original, &settings), can);
                }
            }
        }
        for amount in [
            -1,
            0,
            1,
            2,
            4,
            8,
            999,
            4957,
            4958,
            100003,
            162670130,
            i32::MAX,
        ] {
            for value in split(amount, &settings).into_iter().chain([0]) {
                assert_eq!(
                    value,
                    i32::from_be_bytes(read(data)),
                    "amount {amount} fast {fast_orbs}"
                );
            }
        }
        let mut nbt = build(ID, 17).to_nbt().unwrap();
        nbt.insert("Count", Tag::Int(4));
        let mut grouped = Orb::from_nbt(ID, &nbt).unwrap();
        let mut delay: i32 = 0;
        let mut score = 0;
        for _ in 0..4 {
            delay = (delay - 1).max(0);
            score += grouped.pickup(POS, &mut delay, &settings);
            assert_eq!(delay, i32::from_be_bytes(read(data)));
            assert_eq!(grouped.count(), i32::from_be_bytes(read(data)));
            assert_eq!(score, i32::from_be_bytes(read(data)));
        }
    }
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let water = registry.default_block_state("minecraft:water").unwrap();
    let settings = OrbSettings::default();
    let target = [Collector {
        id: 5,
        pos: [-19.25, 65., 9.5],
        eye_height: 1.62f32.into(),
    }];
    for scenario in 0..3 {
        let mut entity = orb.clone();
        for tick in 1..=100 {
            let event = entity
                .tick(
                    &settings,
                    registry,
                    if scenario == 1 { &target } else { &[] },
                    |x, y, _| {
                        if y == 63 || (x == -14 && (64..80).contains(&y)) {
                            Some(stone)
                        } else {
                            (scenario == 2).then_some(water)
                        }
                    },
                )
                .unwrap();
            for n in entity.pos().into_iter().chain(entity.motion()) {
                assert_eq!(
                    n,
                    f64::from_be_bytes(read(data)),
                    "scenario {scenario} tick {tick}"
                );
            }
            assert_eq!(
                read(data),
                [u8::from(entity.grounded()), u8::from(event.needs_sync)]
            );
            assert_eq!(entity.age(), tick);
            assert_eq!(event.merge_due, tick % 20 == 1);
        }
    }
    assert!(data.is_empty());
}
