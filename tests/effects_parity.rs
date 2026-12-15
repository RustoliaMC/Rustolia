use rustolia::brewing::{Brewing, Effect, VANILLA_BREWING};
use rustolia::effects::{
    ActiveEffects, Event, Instance, Kind, REMOVE_MOB_EFFECT, UPDATE_MOB_EFFECT, potion_color,
    splash_intensity,
};
use rustolia::nbt::{self, Limits, Tag};
use rustolia::registry::{CollisionBox, RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::path::Path;
use std::process::Command;

const ENTITY: i32 = 16400;

struct Trace<'a>(&'a [u8]);
impl<'a> Trace<'a> {
    fn byte(&mut self) -> u8 {
        let (first, tail) = self.0.split_first().unwrap();
        self.0 = tail;
        *first
    }
    fn int(&mut self) -> i32 {
        let (head, tail) = self.0.split_at(4);
        self.0 = tail;
        i32::from_be_bytes(head.try_into().unwrap())
    }
    fn double(&mut self) -> f64 {
        let (head, tail) = self.0.split_at(8);
        self.0 = tail;
        f64::from_be_bytes(head.try_into().unwrap())
    }
    fn bytes(&mut self) -> &'a [u8] {
        let size = self.int() as usize;
        let (head, tail) = self.0.split_at(size);
        self.0 = tail;
        head
    }
    fn packet(&mut self, id: u32) -> &'a [u8] {
        let mut head = self.bytes();
        if id >= 128 {
            assert_eq!(&head[..2], &[(id & 127) as u8 | 128, (id >> 7) as u8]);
            head = &head[2..];
        } else {
            assert_eq!(u32::from(head[0]), id);
            head = &head[1..];
        }
        head
    }
    fn state(&mut self, instance: &Instance, blend: bool, r: &RegistrySnapshot) {
        let Tag::Compound(tag) = nbt::read_network(self.bytes(), Limits::default()).unwrap() else {
            panic!()
        };
        assert_eq!(instance.to_nbt(), tag);
        assert_eq!(instance, &Instance::from_nbt(&tag).unwrap());
        assert_eq!(
            instance.packet(ENTITY, r, blend).unwrap(),
            self.packet(UPDATE_MOB_EFFECT)
        );
    }
}

fn effect(kind: Kind, duration: i32, amplifier: u8) -> Effect {
    Effect {
        effect: kind.name().into(),
        duration,
        amplifier,
        ambient: false,
        visible: true,
        icon: true,
        instant: false,
    }
}

fn splashes(t: &mut Trace<'_>, r: &RegistrySnapshot) {
    let brewing = Brewing::load(VANILLA_BREWING, r).unwrap();
    let samples = (0..t.int())
        .map(|_| {
            let ticks = t.double() as i32;
            let min @ [x, y, z] = [t.double(), t.double(), t.double()];
            let target = CollisionBox {
                min,
                max: [x + 0.625, y + 1.75, z + 0.625],
            };
            splash_intensity([0.; 3], ticks, target)
        })
        .collect::<Vec<_>>();
    let mut supported = 0;
    for (index, name) in r.entries("minecraft:potion").unwrap().iter().enumerate() {
        let effects = brewing.effects(name).unwrap();
        let allowed = ActiveEffects::supports(effects);
        supported += usize::from(allowed);
        assert_eq!(t.int() as usize, index);
        assert_eq!(potion_color(effects), Some(t.int() as u32), "{name}");
        // The final sample is a single cloud application with no splash cutoff.
        for i in 0..=samples.len() {
            let mut active = ActiveEffects::default();
            let result = if let Some(&scale) = samples.get(i) {
                assert_eq!(scale.unwrap_or(-1.), t.double(), "{name} sample {i}");
                scale.map(|n| active.splash(effects, n))
            } else {
                Some(active.cloud(effects))
            };
            let delta = t.int();
            let durations = (0..t.byte())
                .map(|_| (t.int() as u32, t.int()))
                .collect::<Vec<_>>();
            let Some(result) = result else {
                assert_eq!(delta, i32::MIN);
                assert!(durations.is_empty());
                continue;
            };
            if !allowed {
                assert!(result.is_err() && active.is_empty());
                continue;
            }
            let events = result.unwrap();
            let amount = events.iter().find_map(|event| match *event {
                Event::Heal(n) => Some(n),
                Event::Harm(n) => Some(-n),
                _ => None,
            });
            assert_eq!(amount.unwrap_or(i32::MIN), delta, "{name} sample {i}");
            let actual = active
                .iter()
                .map(|instance| {
                    let id = r.id("minecraft:mob_effect", instance.kind.name()).unwrap();
                    (id, instance.current().duration)
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, durations, "{name} sample {i}");
        }
    }
    assert_eq!(supported, 46);
}

fn infested(t: &mut Trace<'_>, r: &RegistrySnapshot) {
    use rustolia::properties::Difficulty;
    use rustolia::random::{RandomSource, XoroshiroRandomSource};
    let mut active = ActiveEffects::default();
    let mut untouched = XoroshiroRandomSource::new(777);
    assert!(
        active
            .infested_angles(&mut untouched, Difficulty::Normal)
            .is_empty()
    );
    assert_eq!(untouched.state(), XoroshiroRandomSource::new(777).state());
    active.drink(&[effect(Kind::Infested, 3600, 0)]).unwrap();
    t.state(active.get(Kind::Infested).unwrap(), true, r);
    for difficulty in [Difficulty::Normal, Difficulty::Peaceful] {
        let mut random = XoroshiroRandomSource::new(777);
        let mut counts = [false; 3];
        for _ in 0..128 {
            let angles = active.infested_angles(&mut random, difficulty);
            assert_eq!(angles.len(), usize::from(t.byte()));
            counts[angles.len()] = true;
            for angle in angles {
                // A +Z look vector rotates toward +X with positive Y angles.
                assert!((f64::from(0.3_f32 * angle.sin()) - t.double()).abs() < 1e-6);
            }
            assert_eq!(random.next_int(), t.int());
        }
        let spawn = difficulty != Difficulty::Peaceful;
        assert_eq!(counts, [true, spawn, spawn]);
    }
}

fn attack_bonuses(t: &mut Trace<'_>, r: &RegistrySnapshot) {
    for amplifier in [0, 1, 255] {
        let mut active = ActiveEffects::default();
        active
            .drink(&[effect(Kind::Strength, 1800, amplifier)])
            .unwrap();
        t.state(active.get(Kind::Strength).unwrap(), true, r);
    }
    let amplifiers = [None, Some(0), Some(1), Some(255)];
    for strength in amplifiers {
        for weakness in amplifiers {
            let mut active = ActiveEffects::default();
            for (kind, amp) in [(Kind::Strength, strength), (Kind::Weakness, weakness)] {
                if let Some(amp) = amp {
                    active.drink(&[effect(kind, 1800, amp)]).unwrap();
                    assert!(
                        active
                            .attribute_packet(kind, ENTITY, r, 0.1, false)
                            .unwrap()
                            .is_none()
                    );
                }
            }
            for base in [1., 6., 10.] {
                assert_eq!(
                    (base + active.attack_damage_modifier()).clamp(0., 2048.),
                    t.double()
                );
            }
        }
    }
}

fn luck(t: &mut Trace<'_>, registry: &RegistrySnapshot) {
    let mut data =
        rustolia::player_data::PlayerData::new_creative("Potion", [1; 16], Default::default())
            .unwrap();
    for (first, second) in [(Kind::Luck, Kind::Unluck), (Kind::Unluck, Kind::Luck)] {
        let mut active = ActiveEffects::default();
        let packet = |t: &mut Trace<'_>, active: &ActiveEffects, changed| {
            let expected = t.packet(rustolia::armor::UPDATE_ATTRIBUTES);
            assert_eq!(
                active
                    .attribute_packet(changed, ENTITY, registry, 0.1, false)
                    .unwrap()
                    .unwrap(),
                expected
            );
        };
        active
            .drink(&[effect(first, 30, 1), effect(second, 30, 1)])
            .unwrap();
        t.state(active.get(second).unwrap(), true, registry);
        packet(t, &active, second);
        active.drink(&[effect(first, 1, 255)]).unwrap();
        data.set_active_effects(&active).unwrap();
        active = data.active_effects().unwrap();
        packet(t, &active, first);
        assert_eq!(active.tick(1), [Event::Updated(first)]);
        packet(t, &active, first);
        assert_eq!(active.remove(second), Some(Event::Removed(second)));
        packet(t, &active, second);
        assert_eq!(active.clear(), [Event::Removed(first)]);
        packet(t, &active, first);
    }
}

fn compare(path: &Path) {
    let bytes = fs::read(path).unwrap();
    let mut t = Trace(&bytes);
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    for infinite in [false, true] {
        let mut active = ActiveEffects::default();
        let duration = if infinite { -1 } else { 1280 };
        active.drink(&[effect(Kind::Speed, duration, 0)]).unwrap();
        t.state(active.get(Kind::Speed).unwrap(), true, r);
        for tick in 0..1700 {
            let incoming = match tick {
                10 => Some((64, 2)),
                13 => Some((380, 1)),
                14 => Some((120, 0)),
                16 => Some((1500, 0)),
                20 => Some((36, 3)),
                21 => Some((50, 3)),
                22 => Some((2, 255)),
                180 => Some((60, 4)),
                _ => None,
            };
            if let Some((duration, amp)) = incoming {
                let mut add = effect(Kind::Speed, duration, amp);
                if tick == 10 || tick == 20 {
                    add.ambient = true;
                    add.visible = false;
                    add.icon = tick == 10;
                }
                let events = active.drink(&[add]).unwrap();
                assert_eq!(t.byte() != 0, events == [Event::Updated(Kind::Speed)]);
                t.state(active.get(Kind::Speed).unwrap(), false, r);
            }
            let events = active.tick(tick);
            let keep = t.byte() != 0;
            let updates = t.byte();
            assert_eq!(keep, active.get(Kind::Speed).is_some());
            if !keep {
                assert_eq!(events, [Event::Removed(Kind::Speed)]);
                break;
            }
            assert_eq!(events, vec![Event::Updated(Kind::Speed); updates as usize]);
            if tick % 8 == 0 || updates > 0 {
                t.state(active.get(Kind::Speed).unwrap(), false, r);
            }
        }
        assert_eq!(
            Kind::Speed.remove_packet(ENTITY, r).unwrap(),
            t.packet(REMOVE_MOB_EFFECT)
        );
    }
    for kind in [
        Kind::Speed,
        Kind::Slowness,
        Kind::Luck,
        Kind::Unluck,
        Kind::Haste,
        Kind::MiningFatigue,
        Kind::JumpBoost,
        Kind::Absorption,
    ] {
        for amp in 0..=5 {
            let mut active = ActiveEffects::default();
            active.drink(&[effect(kind, 30, amp)]).unwrap();
            for _ in 0..2 {
                assert_eq!(
                    active
                        .attribute_packet(kind, ENTITY, r, 0.1, false)
                        .unwrap()
                        .unwrap(),
                    t.packet(rustolia::armor::UPDATE_ATTRIBUTES)
                );
                active.clear();
            }
        }
    }
    luck(&mut t, r);
    for kind in [Kind::Regeneration, Kind::Poison] {
        for amp in [0, 1, 2, 3, 5, 6, 31, 32, 255] {
            let mut active = ActiveEffects::default();
            active.drink(&[effect(kind, 257, amp)]).unwrap();
            for duration in (1..=257).rev() {
                let health = duration % 21;
                let mut delta = 0;
                for event in active.tick(0) {
                    match event {
                        Event::Regenerate if health < 20 => delta += 1,
                        Event::Poison if health > 1 => delta -= 1,
                        _ => (),
                    }
                }
                assert_eq!(delta, t.int(), "{kind:?} {amp} {duration}");
            }
        }
    }
    for name in ["minecraft:instant_health", "minecraft:instant_damage"] {
        for amplifier in [0, 1] {
            let instant = Effect {
                effect: name.into(),
                instant: true,
                ..effect(Kind::Speed, 1, amplifier)
            };
            let events = ActiveEffects::default().drink(&[instant]).unwrap();
            let delta = match events.as_slice() {
                [Event::Heal(n)] => *n,
                [Event::Harm(n)] => -*n,
                _ => panic!(),
            };
            assert_eq!(delta, t.int());
        }
    }
    for amp in [0, 1, 2, 3, 6, 127, 255] {
        let mut active = ActiveEffects::default();
        active.drink(&[effect(Kind::Hunger, 120, amp)]).unwrap();
        let events = active.tick(1);
        assert_eq!(
            events[0].hunger_exhaustion().unwrap().to_bits(),
            t.int() as u32
        );
        for amount in [0., 1.25, 4., 12.5] {
            let mut active = ActiveEffects::default();
            active.drink(&[effect(Kind::Absorption, 200, 3)]).unwrap();
            active.absorb(16. - amount);
            let mut refreshed = active.clone();
            refreshed
                .drink(&[effect(Kind::Absorption, 200, amp)])
                .unwrap();
            assert_eq!(
                rustolia::effects::absorption_field(refreshed.absorption()),
                t.bytes()
            );
            active.tick(3);
            assert_eq!(!active.is_empty(), t.byte() != 0);
        }
    }
    splashes(&mut t, r);
    attack_bonuses(&mut t, r);
    let brewing = Brewing::load(VANILLA_BREWING, r).unwrap();
    for kind in [Kind::Oozing, Kind::Weaving, Kind::WindCharged] {
        let mut active = ActiveEffects::default();
        active.drink(brewing.effects(kind.name()).unwrap()).unwrap();
        t.state(active.get(kind).unwrap(), true, r);
        assert_eq!(active.clear(), [Event::Removed(kind)]);
        assert!(active.is_empty());
    }
    infested(&mut t, r);
    assert!(t.0.is_empty());
}

#[test]
#[ignore = "requires registry and brewing snapshots, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_effect_timing_packets_and_saved_chains() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("trace");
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
        "parity/effects/trace.gradle",
        ":canvas-server:rustoliaEffectsTrace",
    ])
    .arg(format!("-PrustoliaEffectsTrace={}", trace.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "effects trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    compare(&trace);
}
