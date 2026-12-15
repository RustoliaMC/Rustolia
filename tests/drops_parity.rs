use rustolia::drops::*;
use rustolia::menu::Inventory;
use rustolia::nbt::{self, Limits, Tag};
use rustolia::player_data::Item;
use rustolia::random::LegacyRandomSource;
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

fn frame<'a>(stream: &mut &'a [u8]) -> &'a [u8] {
    let len = u32::from_be_bytes(read(stream)) as usize;
    let (packet, tail) = stream.split_at(len);
    *stream = tail;
    packet
}

fn packet(stream: &mut &[u8], id: u32, body: &[u8]) {
    let packet = frame(stream);
    assert_eq!(u32::from(packet[0]), id);
    assert_eq!(&packet[1..], body, "packet {id}");
}

fn stone(count: u8) -> Item {
    Item::new("stone", count).unwrap()
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_drop_ticks_stacks_storage_and_packets() {
    let registry = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut pick = Item::new("diamond_pickaxe", 1).unwrap();
    pick.set_damage(131).unwrap();
    let mut tool = GroundItem::player_throw(
        ID,
        uuid(-44, 93),
        pick,
        Thrower {
            uuid: uuid(3, 4),
            pos: POS,
            rotation: [-107.125, 36.5],
            eye_height: 1.62,
        },
        &mut LegacyRandomSource::new(777),
        registry,
    )
    .unwrap();
    tool.set_age(167);
    tool.set_target(Some(uuid(1, 2)));
    let mut rust = tool.to_nbt().unwrap();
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
        "parity/drops/trace.gradle",
        ":canvas-server:rustoliaDropsTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .output()
    .expect("start Gradle");
    assert!(
        output.status.success(),
        "Canvas drops trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let moving = fs::read_to_string(root.join("moving.tsv")).unwrap();
    assert_eq!(
        moving.lines().collect::<Vec<_>>(),
        include_str!("../parity/drops/moving.tsv")
            .lines()
            .collect::<Vec<_>>()
    );
    let java =
        nbt::read_file(&fs::read(root.join("java.nbt")).unwrap(), Limits::default()).unwrap();
    for (name, tag) in java.iter() {
        rust.insert(name.clone(), tag.clone());
    }
    let loaded = GroundItem::from_nbt(ID, &rust, registry).unwrap();
    assert_eq!(loaded.item().unwrap().damage(), 134);
    assert_eq!(loaded.age(), -32768);
    assert_eq!(loaded.pickup_delay(), 0);
    assert_eq!(loaded.target(), Some(uuid(1, 2)));
    assert_eq!(loaded.thrower(), Some(uuid(3, 4)));
    assert_eq!(loaded.to_nbt().unwrap(), rust);
    assert_eq!(
        rust.get("Paper.FrictionState"),
        Some(&Tag::String("FALSE".into()))
    );
    let trace = fs::read(root.join("trace")).unwrap();
    let data = &mut trace.as_slice();
    let build = |id: i32, count, motion| {
        GroundItem::new(
            id,
            uuid(-44, i64::from(id - ID) + 93),
            stone(count),
            POS,
            motion,
            registry,
        )
        .unwrap()
    };
    let mut entity = build(ID, 32, VELOCITY);
    packet(data, ADD_ENTITY, &entity.spawn_packet(registry).unwrap());
    for motion in [
        VELOCITY,
        [0.; 3],
        [-9., 4., 7.],
        [1e-8, 3e-5, 0.],
        [-6e15, 77777., 3e-5],
    ] {
        packet(
            data,
            SET_ENTITY_MOTION,
            &build(ID, 32, motion).motion_packet(),
        );
    }
    packet(data, ENTITY_POSITION_SYNC, &entity.position_packet());
    packet(
        data,
        SET_ENTITY_DATA,
        &entity.metadata_packet(registry).unwrap(),
    );
    packet(
        data,
        SET_ENTITY_DATA,
        &tool.metadata_packet(registry).unwrap(),
    );
    lore(data, registry);
    packet(data, TAKE_ITEM_ENTITY, &entity.collect_packet(517, 32));
    packet(data, REMOVE_ENTITIES, &entity.remove_packet());
    let settings = DropSettings::default();
    for a in 1..=64 {
        for b in 1..=64 {
            let mut first = build(ID, a, VELOCITY);
            let mut second = build(ID + 1, b, VELOCITY);
            let merged = first.try_merge(&mut second, &settings, registry).unwrap();
            assert_eq!(read(data), [u8::from(merged)]);
            if merged {
                assert_eq!(
                    read(data),
                    [
                        first.item().map_or(0, |it| it.count),
                        second.item().map_or(0, |it| it.count)
                    ]
                );
            }
        }
    }
    for i in 0..10 {
        let mut inventory: Inventory =
            std::array::from_fn(|index| (index < 36).then(|| Item::new("dirt", 64).unwrap()));
        inventory[3] = Some(stone(64 - i));
        inventory[0] = Some(stone(57));
        inventory[40] = Some(stone(59));
        if i >= 5 {
            inventory[2] = None;
        }
        let mut drop = build(ID, 19 - i, VELOCITY);
        let taken = drop
            .pickup(uuid(1, 2), POS, &mut inventory, 3, registry)
            .unwrap();
        assert_eq!(read(data), [taken, drop.item().map_or(0, |it| it.count)]);
        assert_eq!(
            read(data),
            [0, 2, 3, 40].map(|j| inventory[j].as_ref().map_or(0, |it| it.count))
        );
    }
    let block = registry.default_block_state("minecraft:stone").unwrap();
    entity.set_pickup_delay(10);
    for t in 1..=100 {
        let tick = entity
            .tick(&settings, registry, |x, y, _| {
                (y == 63 || (x == -14 && (64..80).contains(&y))).then_some(block)
            })
            .unwrap();
        for n in entity.pos().into_iter().chain(entity.motion()) {
            assert_eq!(n, f64::from_be_bytes(read(data)), "tick {t}");
        }
        assert_eq!(
            read(data),
            [u8::from(entity.grounded()), u8::from(tick.needs_sync)],
            "tick {t}"
        );
        assert_eq!(i32::from_be_bytes(read(data)), entity.age());
        assert_eq!(
            i32::from_be_bytes(read(data)),
            i32::from(entity.pickup_delay())
        );
    }
    for n in tool.pos().into_iter().chain(tool.motion()) {
        assert!((n - f64::from_be_bytes(read(data))).abs() < 1e-14);
    }
    pickup_bounds(data, registry);
    for i in 0..8 {
        fs::copy(root.join(format!("item{i}.yml")), root.join("spigot.yml")).unwrap();
        let actual = DropSettings::default()
            .for_overworld(root, &root.join("world"), "world")
            .unwrap();
        assert_eq!(
            actual.merge_radius,
            f64::from_be_bytes(read(data)),
            "layer {i}"
        );
        assert_eq!(
            actual.despawn_rate,
            i32::from_be_bytes(read(data)),
            "layer {i}"
        );
    }
    assert!(data.is_empty());
}

fn lore(data: &mut &[u8], registry: &RegistrySnapshot) {
    use rustolia::menu::{self, Click, Menu};
    use rustolia::player_data::PlayerData;

    let mut stack = stone(32);
    assert!(menu::read_patch(frame(data), registry, &mut stack).unwrap());
    let parcel =
        GroundItem::new(ID, uuid(-44, 93), stack.clone(), POS, VELOCITY, registry).unwrap();
    let saved = parcel.to_nbt().unwrap();
    for strip in [false, true, false] {
        packet(
            data,
            SET_ENTITY_DATA,
            &parcel.metadata_packet_filtered(registry, strip).unwrap(),
        );
        assert_eq!(parcel.to_nbt().unwrap(), saved);
    }
    let mut parcel = GroundItem::from_nbt(ID, &saved, registry).unwrap();
    let mut inventory = std::array::from_fn(|_| None);
    let owner = uuid(1, 2);
    assert_eq!(
        parcel
            .pickup(owner, POS, &mut inventory, 0, registry)
            .unwrap(),
        32
    );
    let mut player = PlayerData::new_creative("Courier", owner, Default::default()).unwrap();
    player.set_stack(0, inventory[0].clone()).unwrap();
    let player = PlayerData::from_nbt(player.into_nbt(), owner).unwrap();
    assert_eq!(player.inventory(0).unwrap().as_ref(), Some(&stack));

    let click = Click::decode(frame(data), registry).unwrap();
    let mut menu = Menu::inventory();
    let result = menu.click(&mut inventory, &click, false, registry).unwrap();
    assert!(!result.correct_cursor && result.corrections.is_empty());
    assert_eq!(menu.cursor(), Some(&stack));
}

fn pickup_bounds(data: &mut &[u8], registry: &RegistrySnapshot) {
    use rustolia::experience::{Orb, OrbSettings};
    use rustolia::physics::PickupArea;
    use rustolia::registry::CollisionBox;
    for height in [1.8_f32, 1.5, 0.6] {
        let mut body = CollisionBox::standing(POS);
        body.max[1] = POS[1] + f64::from(height);
        let area = PickupArea::new(body);
        for orb in [false, true] {
            for face in 0..6 {
                let mut hits = 0;
                for _ in 0..3 {
                    let pos = std::array::from_fn(|_| f64::from_be_bytes(read(data)));
                    let [expected] = read(data);
                    let taken = if orb {
                        let mut unit = Orb::new(ID, uuid(1, 2), 1, pos, [0.; 3]).unwrap();
                        unit.pickup_in(area, &mut 0, &OrbSettings::default()) as u8
                    } else {
                        let mut drop =
                            GroundItem::new(ID, uuid(1, 2), stone(1), pos, [0.; 3], registry)
                                .unwrap();
                        let mut inventory = std::array::from_fn(|_| None);
                        drop.pickup_in(uuid(2, 3), area, &mut inventory, 0, registry)
                            .unwrap()
                    };
                    assert_eq!(
                        taken, expected,
                        "height {height}, orb {orb}, face {face}, pos {pos:?}"
                    );
                    hits += taken;
                }
                assert_eq!(hits, 1, "only the overlap should count");
            }
        }
    }
}
