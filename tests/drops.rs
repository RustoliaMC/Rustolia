use rustolia::drops::{DropSettings, GroundItem, Thrower};
use rustolia::menu::Inventory;
use rustolia::nbt::Tag;
use rustolia::player_data::Item;
use rustolia::random::LegacyRandomSource;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::sync::OnceLock;

fn registry() -> &'static RegistrySnapshot {
    static DATA: OnceLock<RegistrySnapshot> = OnceLock::new();
    DATA.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}
fn stone(count: u8) -> Item {
    Item::new("stone", count).unwrap()
}
fn ground(id: u8, count: u8, pos: [f64; 3], motion: [f64; 3]) -> GroundItem {
    GroundItem::new(
        i32::from(id),
        [id; 16],
        stone(count),
        pos,
        motion,
        registry(),
    )
    .unwrap()
}
fn state(name: &str) -> u32 {
    registry()
        .default_block_state(&format!("minecraft:{name}"))
        .unwrap()
}
const POS: [f64; 3] = [-0.5, 64., -16.5];
const STILL: [f64; 3] = [0.; 3];

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn throws_and_block_break_delay_bounds_and_signed_chunk_crossings() {
    let mut random = LegacyRandomSource::new(42);
    let player = Thrower {
        uuid: [42; 16],
        pos: POS,
        rotation: [-90., 0.],
        eye_height: 1.62,
    };
    let mut thrown =
        GroundItem::player_throw(1, [1; 16], stone(1), player, &mut random, registry()).unwrap();
    assert_eq!(thrown.chunk(), ChunkPos::new(-1, -2));
    assert_eq!(thrown.pickup_delay(), 40);
    assert_eq!(thrown.thrower(), Some(player.uuid));
    assert_eq!(thrown.target(), None);
    assert!(thrown.motion()[0] > 0.28);
    assert_eq!(
        thrown.bounds().min,
        [-0.625, 64. + 1.62 - f64::from(0.3f32), -16.625]
    );
    for _ in 0..2 {
        thrown
            .tick(&DropSettings::default(), registry(), |_, _, _| None)
            .unwrap();
    }
    assert_eq!(thrown.chunk(), ChunkPos::new(0, -2));
    assert_eq!(thrown.pickup_delay(), 38);
    for _ in 0..256 {
        let item =
            GroundItem::block_break(9, [7; 16], stone(1), [-1, 64, -17], &mut random, registry())
                .unwrap();
        let [x, y, z] = item.pos();
        assert!(
            (-0.75..-0.25).contains(&x)
                && (64.125..64.625).contains(&y)
                && (-16.75..-16.25).contains(&z)
        );
        assert_eq!(item.motion()[1], 0.2);
        assert!(item.motion()[0].abs() <= 0.1 && item.motion()[2].abs() <= 0.1);
        assert_eq!(item.pickup_delay(), 10);
        assert_eq!(item.thrower(), None);
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn merge_requires_overlap_equal_owners_and_compatible_whole_stacks() {
    let mut a = ground(1, 32, POS, STILL);
    let mut b = ground(2, 32, POS, STILL);
    let defaults = DropSettings::default();
    a.set_target(Some([9; 16]));
    a.set_age(30);
    a.set_pickup_delay(19);
    b.set_age(90);
    b.set_pickup_delay(2);
    assert!(!a.try_merge(&mut b, &defaults, registry()).unwrap());
    b.set_target(a.target());
    assert!(a.try_merge(&mut b, &defaults, registry()).unwrap());
    assert!(a.is_removed());
    assert_eq!(b.age(), 30);
    assert_eq!(b.pickup_delay(), 19);
    assert_eq!(b.item(), Some(&stone(64)));
    assert!(!a.try_merge(&mut b, &defaults, registry()).unwrap());
    assert!(a.to_nbt().is_err() && a.spawn_packet(registry()).is_err());
    let mut c = ground(3, 17, POS, STILL);
    let mut d = ground(4, 47, [-0.5, 64.5, -16.5], STILL);
    let mut wide = DropSettings {
        merge_radius: 1.5,
        only_merge_horizontally: true,
        ..defaults
    };
    assert!(!c.try_merge(&mut d, &defaults, registry()).unwrap());
    assert!(!c.try_merge(&mut d, &wide, registry()).unwrap());
    wide.only_merge_horizontally = false;
    c.set_pickup_delay(i16::MAX);
    assert!(!c.try_merge(&mut d, &wide, registry()).unwrap());
    c.set_pickup_delay(0);
    c.set_age(-32768);
    assert!(!c.try_merge(&mut d, &wide, registry()).unwrap());
    c.set_age(0);
    assert!(c.try_merge(&mut d, &wide, registry()).unwrap());
    assert_eq!(d.item(), Some(&stone(64)));
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn pickup_obeys_owner_range_and_no_space_retry() {
    let mut item = ground(1, 21, POS, STILL);
    let owner = [1; 16];
    item.set_target(Some(owner));
    item.set_pickup_delay(1);
    let mut inv: Inventory = std::array::from_fn(|i| (i < 36).then(|| stone(64)));
    inv[40] = Some(stone(62));
    let before = inv.clone();
    assert_eq!(item.pickup(owner, POS, &mut inv, 0, registry()).unwrap(), 0);
    assert!(!item.inactive_tick(&DropSettings::default()));
    assert_eq!(
        item.pickup([0; 16], POS, &mut inv, 0, registry()).unwrap(),
        0
    );
    assert_eq!(
        item.pickup(owner, [2., 64., -16.5], &mut inv, 0, registry())
            .unwrap(),
        0
    );
    assert!(item.pickup(owner, POS, &mut inv, 9, registry()).is_err());
    assert_eq!(inv, before);
    assert_eq!(item.pickup(owner, POS, &mut inv, 0, registry()).unwrap(), 2);
    assert_eq!(item.item(), Some(&stone(19)));
    assert_eq!(inv[40], Some(stone(64)));
    assert_eq!(item.pickup(owner, POS, &mut inv, 0, registry()).unwrap(), 0);
    assert_eq!(item.pickup_delay(), -1);
    inv[2] = None;
    assert_eq!(
        item.pickup(owner, POS, &mut inv, 0, registry()).unwrap(),
        19
    );
    assert_eq!(item.pickup_delay(), 0);
    assert_eq!(inv[2], Some(stone(19)));
    assert!(item.is_removed());
    assert_eq!(item.pickup(owner, POS, &mut inv, 0, registry()).unwrap(), 0);
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn merge_cadence_lifetime_and_inactive_maintenance() {
    let defaults = DropSettings::default();
    let mut a = ground(1, 2, POS, [1., 0., 0.]);
    let mut b = a.clone();
    let slow = DropSettings {
        always_wait_for_merge: true,
        ..defaults
    };
    for tick in 1..=40 {
        let active = a.tick(&defaults, registry(), |_, _, _| None).unwrap();
        let delayed = b.tick(&slow, registry(), |_, _, _| None).unwrap();
        if tick <= 2 {
            assert_eq!(active.merge_due, tick == 2);
        }
        assert_eq!(delayed.merge_due, tick == 40);
    }
    b.set_age(-32768);
    b.set_pickup_delay(i16::MAX);
    for _ in 0..6001 {
        assert!(!b.inactive_tick(&defaults));
    }
    assert_eq!(b.age(), -32768);
    assert_eq!(b.pickup_delay(), i16::MAX);
    a.set_age(5998);
    assert!(!a.inactive_tick(&defaults));
    assert!(
        a.tick(&defaults, registry(), |_, _, _| None)
            .unwrap()
            .removed
    );
    assert!(
        a.tick(&defaults, registry(), |_, _, _| panic!("removed item tick"))
            .unwrap()
            .removed
    );
    let mut void = ground(2, 1, [0., -128.001, 0.], STILL);
    assert!(
        void.tick(&defaults, registry(), |_, _, _| panic!("void lookup"))
            .unwrap()
            .removed
    );
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn collision_shapes_friction_and_fluid_buoyancy() {
    let defaults = DropSettings::default();
    for name in ["stone", "ice", "slime_block", "stone_slab"] {
        let block = state(name);
        let mut entity = ground(7, 2, [-0.5, 64.1, -16.5], [0.1, -1., 0.]);
        let tick = entity
            .tick(&defaults, registry(), |_, y, _| (y == 63).then_some(block))
            .unwrap();
        assert!(tick.needs_sync && entity.grounded());
        assert_eq!(
            entity.pos()[1],
            if name == "stone_slab" { 63.5 } else { 64. }
        );
        let friction = registry().block_metadata(block).unwrap().friction;
        assert_eq!(entity.motion()[0], 0.1 * f64::from(0.98f32 * friction));
        assert_eq!(entity.motion()[1] > 0., name == "slime_block");
    }
    for (name, drag) in [("water", 0.99f32), ("lava", 0.95)] {
        let block = state(name);
        let mut entity = ground(5, 1, POS, [0.1, 0., 0.]);
        entity
            .tick(&defaults, registry(), |_, y, _| (y == 64).then_some(block))
            .unwrap();
        assert_eq!(
            entity.motion()[1],
            f64::from(0.0005f32) * f64::from(0.98f32)
        );
        assert_eq!(
            entity.motion()[0],
            0.1 * f64::from(drag) * f64::from(0.98f32)
        );
    }
    let mut embedded = ground(2, 1, [0.96, 64.125, 0.5], STILL);
    let stone = state("stone");
    embedded
        .tick(&defaults, registry(), |x, y, z| {
            ([x, y, z] == [0, 64, 0]).then_some(stone)
        })
        .unwrap();
    assert!(embedded.pos()[0] > 1.);
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn corrupt_or_unsupported_data_never_becomes_a_pickup() {
    let base = ground(1, 7, POS, STILL);
    let mut fields = base.to_nbt().unwrap();
    fields.insert("plugin", Tag::Long(i64::MAX));
    fields.insert("NoGravity", Tag::Byte(1));
    fields.insert("Paper.FrictionState", Tag::String("FALSE".into()));
    fields.insert(
        "Motion",
        Tag::List([11f64, 0., 0.1].map(|n| Tag::Double(n.to_bits())).into()),
    );
    let mut loaded = GroundItem::from_nbt(2, &fields, registry()).unwrap();
    assert_eq!(loaded.motion(), [0., 0., 0.1]);
    let before = loaded.to_nbt().unwrap();
    assert!(
        loaded
            .tick(&DropSettings::default(), registry(), |_, _, _| Some(
                u32::MAX
            ))
            .is_err()
    );
    assert_eq!(loaded.to_nbt().unwrap(), before);
    loaded
        .tick(&DropSettings::default(), registry(), |_, _, _| None)
        .unwrap();
    assert_eq!(loaded.motion(), [0., 0., 0.1]);
    assert_eq!(
        loaded.to_nbt().unwrap().get("plugin"),
        Some(&Tag::Long(i64::MAX))
    );
    for (key, value) in [
        ("Age", Tag::Int(12)),
        ("Owner", Tag::IntArray(vec![1, 2, 3])),
        ("Thrower", Tag::String("foo".into())),
        ("Item", Tag::Compound(Default::default())),
        ("id", Tag::String("minecraft:pig".into())),
        ("Passengers", Tag::List(vec![Tag::Byte(1)])),
    ] {
        let mut bad = fields.clone();
        bad.insert(key, value);
        assert!(GroundItem::from_nbt(3, &bad, registry()).is_err(), "{key}");
    }
    for (name, tag) in [("count", Tag::Int(65)), ("Unrecognized", Tag::Byte(1))] {
        let mut bad = fields.clone();
        let Some(Tag::Compound(stack)) = bad.get_mut("Item") else {
            panic!()
        };
        stack.insert(name, tag);
        assert!(GroundItem::from_nbt(3, &bad, registry()).is_err(), "{name}");
    }
    let mut unbounded = ground(3, 1, POS, [1e18, 1e18, 1e18]);
    assert!(
        unbounded
            .tick(&DropSettings::default(), registry(), |_, _, _| panic!(
                "unbounded lookup"
            ))
            .is_err()
    );
    assert!(GroundItem::new(4, [4; 16], stone(1), [f64::NAN; 3], STILL, registry()).is_err());
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn configured_walls_block_merging_but_water_and_air_do_not() {
    let settings = DropSettings {
        merge_radius: 2.0,
        fix_items_merging_through_walls: true,
        ..Default::default()
    };
    let air = state("air");
    let cases = [
        (None, false),
        (Some(state("stone")), false),
        (Some(state("water")), true),
        (Some(air), true),
    ];
    for (middle, expected) in cases {
        let mut a = ground(1, 6, [-0.25, 64.5, 0.5], STILL);
        let mut b = ground(2, 7, [1.25, 64.5, 0.5], STILL);
        assert!(!a.try_merge(&mut b, &settings, registry()).unwrap());
        let merged = a
            .try_merge_with(&mut b, &settings, registry(), |[x, _, _]| {
                if x == 0 { middle } else { Some(air) }
            })
            .unwrap();
        assert_eq!(merged, expected);
        assert_eq!(a.is_removed(), expected);
        assert_eq!(b.item().unwrap().count, if expected { 13 } else { 7 });
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn indexed_item_merging_matches_the_ordered_scan_across_cells() {
    use rustolia::drops::merge_neighbors;
    for (length, spread) in [(41, 0.1), (64, 0.0), (200, 0.24), (255, 1.13)] {
        for radius in [0., 0.5, 1.5, 3., 10.] {
            let settings = DropSettings {
                merge_radius: radius,
                only_merge_horizontally: length == 200,
                ..Default::default()
            };
            let mut expected = (1..=length)
                .map(|i: u8| {
                    let x = f64::from(i % 19) * spread - 2.;
                    let z = f64::from(i / 19) * spread - 1.;
                    let mut item =
                        ground(i, 1 + i % 35, [x, 64. + f64::from(i % 5) * 0.2, z], STILL);
                    item.set_age(i32::from(i) * 4);
                    item.set_pickup_delay(i16::from(i % 16));
                    if i.is_multiple_of(8) {
                        item.set_target(Some([2; 16]));
                    }
                    (item, !i.is_multiple_of(3))
                })
                .collect::<Vec<_>>();
            let mut indexed = expected.clone();
            indexed.reverse();
            for i in 0..expected.len() {
                let (before, rest) = expected.split_at_mut(i);
                let ((item, due), after) = rest.split_first_mut().unwrap();
                if !*due || item.is_removed() {
                    continue;
                }
                for (other, _) in before.iter_mut().chain(after) {
                    item.try_merge(other, &settings, registry()).unwrap();
                    if item.is_removed() {
                        break;
                    }
                }
            }
            merge_neighbors(&mut indexed, &settings, registry(), |_| {
                panic!("wall check disabled")
            })
            .unwrap();
            for ((a, _), (b, _)) in indexed.iter().zip(&expected) {
                assert_eq!(
                    (a.id(), a.item(), a.age(), a.pickup_delay()),
                    (b.id(), b.item(), b.age(), b.pickup_delay()),
                    "n={length}, spread={spread}, radius={radius}"
                );
            }
        }
    }
}
