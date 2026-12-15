use rustolia::brewing::Effect;
use rustolia::consumption::*;
use rustolia::effects::{ActiveEffects, Event, Kind};
use rustolia::player_data::Item;
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde::Deserialize;
use std::fs;
use std::process::Command;

#[derive(Deserialize)]
struct Step {
    item: String,
    count: u8,
    creative: bool,
    food: i32,
    accepted: bool,
    emissions: Option<Vec<bool>>,
    after: Option<i32>,
    saturation: Option<f32>,
    held: Option<String>,
    held_count: Option<u8>,
    extra: Option<String>,
}

#[derive(Deserialize)]
struct Action {
    item: String,
    seed: i64,
    next: i32,
    events: Vec<String>,
}

fn compare_effects(path: &std::path::Path, data: &Consumables) {
    let rows: Vec<Action> = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(rows.len(), 576);
    for row in rows {
        let mut rng = LegacyRandomSource::new(row.seed);
        let mut held = Some(Item::new(&row.item, 1).unwrap());
        let mut active = data
            .start(Hand::Main, held.as_ref().unwrap(), 9, false)
            .unwrap();
        while active.remaining() > 0 {
            active.tick(held.as_ref());
        }
        let used = active.finish(&mut held, false).unwrap();
        let mut effects = ActiveEffects::default();
        if matches!(
            row.item.as_str(),
            "minecraft:honey_bottle" | "minecraft:milk_bucket"
        ) {
            for kind in [Kind::Poison, Kind::Hunger] {
                effects
                    .drink(&[Effect {
                        effect: kind.name().into(),
                        duration: 99,
                        amplifier: 0,
                        ambient: false,
                        visible: true,
                        icon: true,
                        instant: false,
                    }])
                    .unwrap();
            }
        }
        let events = used.apply_effects(&mut effects, &mut rng).unwrap();
        let actual: Vec<String> = if row.item == "minecraft:milk_bucket" {
            assert_eq!(
                events,
                [Event::Removed(Kind::Poison), Event::Removed(Kind::Hunger)]
            );
            assert!(effects.is_empty());
            vec!["clear".into()]
        } else {
            if row.item == "minecraft:honey_bottle" {
                assert_eq!(effects.level(Kind::Hunger), 1);
                assert_eq!(effects.level(Kind::Poison), 0);
            }
            events
                .into_iter()
                .map(|event| match event {
                    Event::Added(kind) => {
                        let layer = effects.get(kind).unwrap().current();
                        format!("{} {} {}", kind.name(), layer.amplifier, layer.duration)
                    }
                    Event::Removed(kind) => format!("remove {}", kind.name()),
                    _ => panic!("unexpected consume action"),
                })
                .collect()
        };
        assert_eq!(actual, row.events, "{} seed {}", row.item, row.seed);
        assert_eq!(rng.next_int(), row.next, "{} seed {}", row.item, row.seed);
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_consume_eligibility_timing_nutrition_remainders_and_hand_flags() {
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("trace.json");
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
        "parity/consumption/trace.gradle",
        ":canvas-server:rustoliaConsumptionDump",
    ])
    .arg(format!("-PrustoliaConsumptionTrace={}", trace.display()))
    .output()
    .expect("start Gradle");
    assert!(
        output.status.success(),
        "Canvas consumption trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let data = Consumables::load(VANILLA_CONSUMABLES, &registry).unwrap();
    compare_effects(&temp.path().join("effects.json"), &data);
    compare_ominous(&temp.path().join("ominous.json"), &data, &registry);
    let rows: Vec<Step> = serde_json::from_slice(&fs::read(trace).unwrap()).unwrap();
    assert_eq!(rows.len(), (data.len() + data.unavailable().len()) * 6);
    let mut supported = 0;
    for row in rows {
        let mut held = Some(Item::new(&row.item, row.count).unwrap());
        let hand = if row.count == 1 {
            Hand::Main
        } else {
            Hand::Off
        };
        let start = data.start(hand, held.as_ref().unwrap(), row.food, row.creative);
        if data.unavailable().contains(&row.item) {
            assert!(start.is_none());
            continue;
        }
        supported += 1;
        assert_eq!(start.is_some(), row.accepted, "{}", row.item);
        let Some(mut active) = start else {
            continue;
        };
        assert_eq!(active.hand(), hand);
        let emissions = row.emissions.unwrap();
        assert_eq!(active.remaining() as usize, emissions.len());
        for emit in emissions {
            let tick = active.tick(held.as_ref());
            if active.remaining() == 0 {
                assert_eq!(tick, UseTick::Complete);
            } else {
                assert_eq!(tick, UseTick::Using { emit });
            }
        }
        let result = active.finish(&mut held, row.creative).unwrap();
        let food = (row.food + result.nutrition).min(20);
        assert_eq!(food, row.after.unwrap());
        assert_eq!(result.saturation.min(food as f32), row.saturation.unwrap());
        assert_eq!(
            held.map(|it| (it.id, it.count)),
            row.held.zip(row.held_count)
        );
        assert_eq!(result.remainder.map(|it| it.id), row.extra);
    }
    assert_eq!(supported, data.len() * 6);
    let packets = fs::read_to_string(temp.path().join("flags.hex")).unwrap();
    let mut lines = packets.lines();
    let mut flags = 4;
    for hand in [Hand::Off, Hand::Main] {
        for active in [true, false] {
            flags = hand.living_flags(flags, active);
            let bytes = flags_packet(16777, flags);
            let hex = bytes.iter().map(|n| format!("{n:02x}")).collect::<String>();
            assert_eq!(hex, lines.next().unwrap());
        }
    }
    assert_eq!(lines.next(), None);
}

fn compare_ominous(path: &std::path::Path, data: &Consumables, registry: &RegistrySnapshot) {
    use rustolia::effects::Instance;
    let row: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let hex = |bytes: Vec<u8>| bytes.iter().map(|n| format!("{n:02x}")).collect::<String>();
    let mut held = Some(Item::new(ominous::OMINOUS_BOTTLE, 2).unwrap());
    let mut drink = data
        .start(Hand::Main, held.as_ref().unwrap(), 20, false)
        .unwrap();
    let sound = drink.consumable().sound.clone();
    assert_eq!(
        hex(drink
            .veto_removal()
            .unwrap()
            .remove_packet(16777, registry)
            .unwrap()),
        row["remove"]
    );
    for _ in 0..32 {
        drink.tick(held.as_ref());
    }
    let used = drink.finish(&mut held, false).unwrap();
    let mut effects = ActiveEffects::default();
    let mut rng = LegacyRandomSource::new(777);
    let events = used.clone().apply_effects(&mut effects, &mut rng).unwrap();
    assert_eq!(events, [Event::Added(Kind::BadOmen)]);
    assert_eq!(rng.next_int(), LegacyRandomSource::new(777).next_int());
    let instance = effects.get(Kind::BadOmen).unwrap();
    assert_eq!(
        hex(instance.packet(16777, registry, true).unwrap()),
        row["update"]
    );
    assert_eq!(Instance::from_nbt(&instance.to_nbt()).unwrap(), *instance);
    let (_, packet) = used.ominous.unwrap().disposal([-3.2, 80.1, 6.9], 777);
    assert_eq!(packet.id, 119);
    assert_eq!(hex(packet.payload), row["dispose"]);
    assert_eq!(
        serde_json::json!([
            sound,
            instance.kind.name(),
            ominous::DISPOSE,
            "drink 2",
            format!("held {}", held.unwrap().count)
        ]),
        row["order"]
    );
    // A stronger existing effect is never removed or downgraded. The
    // listener suspends its longer, weaker effect until that one expires.
    let mut prior = used.effects[0].clone();
    prior.duration = 30;
    prior.amplifier = 4;
    let mut effects = ActiveEffects::default();
    effects.drink(&[prior]).unwrap();
    let changes = used.apply_effects(&mut effects, &mut rng).unwrap();
    assert_eq!(!changes.is_empty(), row["changed"]);
    let stronger = effects.get(Kind::BadOmen).unwrap();
    assert_eq!(
        hex(stronger.packet(16777, registry, false).unwrap()),
        row["stronger"]
    );
    assert_eq!(stronger.layers(), &[stronger.current(), instance.current()]);
    assert_eq!(
        hex(instance.packet(16777, registry, false).unwrap()),
        row["hidden"]
    );
    for age in 1..=30 {
        effects.tick(age);
    }
    let restored = effects.get(Kind::BadOmen).unwrap().current();
    assert_eq!((restored.duration, restored.amplifier), (119970, 0));
}
