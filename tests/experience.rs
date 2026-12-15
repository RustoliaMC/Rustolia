use rustolia::experience::*;
use rustolia::nbt::{Compound, Tag};
use rustolia::player_data::{PlayerData, PlayerPose};
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

const STILL: [f64; 3] = [0.; 3];
const POS: [f64; 3] = [-1., 64., -16.125];

fn orb(id: u8, value: i32) -> Orb {
    Orb::new(id.into(), [id; 16], value, POS, STILL).unwrap()
}

#[test]
fn level_transitions_debt_and_persistent_player_state() {
    let mut profile = PlayerData::new_creative("Restorer", [7; 16], PlayerPose::default()).unwrap();
    let mut xp = profile.experience().unwrap();
    assert_eq!(xp, Experience::default());
    let mut seed = LegacyRandomSource::new(99);
    let expected = seed.clone().next_int();
    xp.initialize_seed(&mut seed);
    xp.initialize_seed(&mut seed);
    assert_eq!(xp.seed, expected);
    xp.give(7);
    assert_eq!((xp.level, xp.progress, xp.total, xp.score), (1, 0., 7, 7));
    xp.give(-1);
    assert_eq!((xp.level, xp.total, xp.score), (0, 6, 6));
    xp.give(-99);
    assert_eq!((xp.level, xp.total, xp.progress, xp.score), (0, 0, 0., -93));
    xp.give_levels(15);
    assert_eq!(xp.needed(), 37);
    xp.give_levels(15);
    assert_eq!(xp.needed(), 112);
    xp.give(112);
    assert_eq!((xp.level, xp.total, xp.score), (31, 112, 19));
    profile.set_experience(xp).unwrap();
    let mut data = profile.into_nbt();
    data.insert("Mod", Tag::Long(-1));
    let mut profile = PlayerData::from_nbt(data.clone(), [7; 16]).unwrap();
    assert_eq!(profile.experience().unwrap(), xp);
    for progress in [f32::NAN, -0.125, 1.125, f32::INFINITY] {
        assert!(
            profile
                .set_experience(Experience { progress, ..xp })
                .is_err()
        );
        assert_eq!(profile.as_nbt(), &data);
    }
    let full_bar = Experience { progress: 1., ..xp };
    profile.set_experience(full_bar).unwrap();
    assert_eq!(profile.experience().unwrap(), full_bar);
    xp.give_levels(-200);
    profile.set_experience(xp).unwrap();
    assert_eq!(profile.as_nbt().get("Mod"), Some(&Tag::Long(-1)));
    assert_eq!(xp.total, 0);
    let mut root = profile.into_nbt();
    root.insert("XpP", Tag::Float(f32::NAN.to_bits()));
    assert!(
        PlayerData::from_nbt(root, [7; 16])
            .unwrap()
            .experience()
            .is_err()
    );
}

#[test]
fn splitting_signed_overflow_and_fast_orbs() {
    let normal = OrbSettings::default();
    let fast = OrbSettings {
        fast_orbs: true,
        ..normal
    };
    for amount in [
        0,
        -1,
        1,
        3,
        7,
        72,
        100,
        2477,
        4957,
        4958,
        162670129,
        162670130,
        i32::MAX,
    ] {
        let values = split(amount, &normal);
        assert_eq!(values.iter().sum::<i32>(), amount.max(0));
        assert!(values.len() < 64);
        assert_eq!(
            split(amount, &fast),
            values.into_iter().take(1).collect::<Vec<_>>()
        );
    }
    assert_eq!(split(4957, &normal), [2477, 2477, 3]);
    assert_eq!(split(4958, &normal), [4957, 1]);
    let mut max = orb(1, i32::MAX);
    let mut other = orb(2, 1);
    assert!(!max.try_merge(&mut other, &fast));
    assert_eq!(max.value(), i32::MAX);
    assert_eq!(other.count(), 1);
}

#[test]
fn grouped_awards_and_touch_areas_respect_pickup_delay() {
    let mut rng = LegacyRandomSource::new(215);
    let mut a = orb(1, 17);
    let mut b = orb(41, 17);
    let normal = OrbSettings::default();
    assert!(!a.try_merge(&mut orb(2, 17), &normal));
    assert!(!a.try_merge(&mut orb(41, 1), &normal));
    assert!(a.try_merge(&mut b, &normal));
    assert!(b.is_removed());
    assert_eq!(a.count(), 2);
    assert!(Orb::merge_award(
        std::slice::from_mut(&mut a),
        POS,
        17,
        &OrbSettings {
            groups_per_area: 1,
            ..normal
        },
        &mut rng
    ));
    assert_eq!(a.count(), 3);
    assert!(a.touches([POS[0] - 1.54, 64., POS[2]]));
    assert!(!a.touches([POS[0] - 1.56, 64., POS[2]]));
    assert!(!a.touches([POS[0], 65., POS[2]]));
    let mut delay = 0;
    assert_eq!(a.pickup(STILL, &mut delay, &normal), 0);
    assert_eq!(a.pickup(POS, &mut delay, &normal), 17);
    assert_eq!(a.pickup(POS, &mut delay, &normal), 0);
    assert_eq!((delay, a.count()), (2, 2));
    let fast = OrbSettings {
        fast_orbs: true,
        ..normal
    };
    let mut fast_orb = orb(4, 7);
    assert!(Orb::merge_award(
        std::slice::from_mut(&mut fast_orb),
        POS,
        3,
        &fast,
        &mut rng
    ));
    assert_eq!((fast_orb.value(), fast_orb.count()), (10, 1));
    delay = 0;
    assert_eq!(fast_orb.pickup(POS, &mut delay, &fast), 10);
    assert_eq!(delay, 0);
    assert!(fast_orb.is_removed());
    assert!(fast_orb.to_nbt().is_err());
}

#[test]
fn directional_spawn_and_orb_save_preserve_unknown_data() {
    let mut rng = LegacyRandomSource::new(100);
    let a = Orb::spawn(19, [9; 16], 100000, POS, [0., 0., -4.], &mut rng).unwrap();
    assert_eq!(a.pos(), [-1., 64., -16.375]);
    assert_eq!(a.chunk(), ChunkPos::new(-1, -2));
    assert!(a.motion()[2] <= 0.);
    let mut root = a.to_nbt().unwrap();
    root.insert("Data", Tag::Int(100));
    let mut paper = Compound::new();
    paper.insert("reason", Tag::String("BLOCK_BREAK".into()));
    paper.insert("custom", Tag::IntArray(vec![7, -12]));
    root.insert("Paper.ExpData", Tag::Compound(paper));
    root.insert("Age", Tag::Short(103));
    root.insert("Count", Tag::Int(3));
    let mut a = Orb::from_nbt(91, &root).unwrap();
    assert_eq!(a.to_nbt().unwrap(), root);
    assert_eq!(a.id(), 91);
    assert_eq!(a.age(), 103);
    assert_eq!(a.pickup(POS, &mut 0, &OrbSettings::default()), 100000);
    root.insert("Count", Tag::Int(2));
    assert_eq!(a.to_nbt().unwrap(), root);
    for (field, bad) in [
        ("Count", Tag::Int(0)),
        ("Health", Tag::Int(5)),
        ("Value", Tag::Int(-1)),
        ("id", Tag::String("minecraft:item".into())),
        (
            "Passengers",
            Tag::List(vec![Tag::Compound(Compound::new())]),
        ),
        ("Paper.ExpData", Tag::String("other".into())),
    ] {
        let mut corrupted = root.clone();
        corrupted.insert(field, bad);
        assert!(Orb::from_nbt(91, &corrupted).is_err());
    }
    assert!(Orb::new(3, [5; 16], 0, POS, STILL).is_err());
    assert!(Orb::new(3, [5; 16], 1, [f64::NAN; 3], STILL).is_err());
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn acquisition_tracking_expiration_and_collision_validation() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let settings = OrbSettings::default();
    let mut a = orb(1, 7);
    let air = |_, _, _| None;
    let mut players = [
        Collector {
            id: 1,
            pos: [-2., 64., POS[2]],
            eye_height: 1.62,
        },
        Collector {
            id: 2,
            pos: [-4., 64., POS[2]],
            eye_height: 1.62,
        },
    ];
    assert!(a.merge_due(&settings));
    a.tick(&settings, &registry, &players, air).unwrap();
    assert_eq!(a.following(), Some(1));
    assert!(a.motion()[0] < 0.);
    assert!(!a.merge_due(&settings));
    players[1].pos = a.pos();
    a.tick(&settings, &registry, &players, air).unwrap();
    assert_eq!(a.following(), Some(1));
    players[0].pos = [9., 64., POS[2]];
    a.tick(&settings, &registry, &players, air).unwrap();
    assert_eq!(a.following(), Some(2));
    a.tick(&settings, &registry, &[], air).unwrap();
    assert_eq!(a.following(), None);
    let old = a.to_nbt().unwrap();
    assert!(
        a.tick(&settings, &registry, &[], |_, _, _| Some(u32::MAX))
            .is_err()
    );
    assert_eq!(a.to_nbt().unwrap(), old);
    let mut old = old;
    old.insert("Age", Tag::Short(5999));
    let mut b = Orb::from_nbt(7, &old).unwrap();
    assert!(b.tick(&settings, &registry, &[], air).unwrap().removed);
    assert!(b.is_removed());
    let mut void = Orb::new(6, [6; 16], 17, [-0.25, -128.01, 0.], STILL).unwrap();
    assert!(void.tick(&settings, &registry, &[], air).unwrap().removed);
}
