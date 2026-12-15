use rustolia::consumption::*;
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde_json::json;
use std::fs;
use std::sync::OnceLock;
use std::time::Duration;

fn registry() -> &'static RegistrySnapshot {
    static DATA: OnceLock<RegistrySnapshot> = OnceLock::new();
    DATA.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}
fn data() -> &'static Consumables {
    static DATA: OnceLock<Consumables> = OnceLock::new();
    DATA.get_or_init(|| Consumables::load(VANILLA_CONSUMABLES, registry()).unwrap())
}
fn stack(id: &str, n: u8) -> Item {
    Item::new(id, n).unwrap()
}

#[test]
fn use_bits_preserve_unrelated_flags_and_keep_hand_until_next_start() {
    for start in 0..=u8::MAX {
        let main = Hand::Main.living_flags(start, true);
        let off = Hand::Off.living_flags(start, true);
        assert_eq!(main, (start & !3) | 1);
        assert_eq!(off, (start & !3) | 3);
        assert_eq!(Hand::Main.living_flags(main, false), start & !3);
        assert_eq!(Hand::Off.living_flags(off, false), (start & !3) | 2);
    }
    assert_eq!(flags_packet(128, 3), [0x80, 1, 8, 0, 3, 0xff]);
}

#[test]
#[ignore = "requires vanilla registry and consumption snapshots"]
fn normal_fast_always_edible_and_effects() {
    let data = data();
    assert_eq!(data.len(), 43);
    assert!(data.unavailable().is_empty());
    let apple = stack("apple", 3);
    let food = data.get(&apple).unwrap();
    assert_eq!((food.nutrition, food.saturation, food.ticks), (4, 2.4, 32));
    assert!(food.has_particles && food.food);
    assert_eq!(food.animation, Animation::Eat);
    assert!(data.start(Hand::Main, &apple, 20, false).is_none());
    assert!(data.start(Hand::Main, &apple, 20, true).is_some());
    assert_eq!(data.get(&stack("dried_kelp", 1)).unwrap().ticks, 16);
    assert!(
        data.start(Hand::Off, &stack("suspicious_stew", 1), 20, false)
            .is_some()
    );
    for item in [
        "golden_apple",
        "chicken",
        "honey_bottle",
        "milk_bucket",
        "chorus_fruit",
        "ominous_bottle",
    ] {
        assert!(data.start(Hand::Main, &stack(item, 1), 4, false).is_some());
    }
    assert!(
        data.start(Hand::Main, &stack("stone", 1), 4, false)
            .is_none()
    );
    let mut invalid = stack("bread", 1);
    invalid.set_damage(10).unwrap();
    assert!(data.get(&invalid).is_none());
    assert!(data.get(&stack("mushroom_stew", 2)).is_none());
}

#[test]
#[ignore = "requires vanilla registry and consumption snapshots"]
fn actions_and_hand_changes_cancel_without_consuming() {
    let food = stack("bread", 3);
    let start = || data().start(Hand::Main, &food, 4, false).unwrap();
    let mut held = Some(food.clone());
    for action in [6, 7] {
        let mut active = start();
        assert!(!active.on_action(0));
        assert!(active.on_action(action));
        assert_eq!(active.tick(held.as_ref()), UseTick::Cancelled);
        assert!(active.finish(&mut held, false).is_none());
    }
    let mut active = start();
    assert_eq!(
        active.tick_hand(Hand::Off, held.as_ref()),
        UseTick::Cancelled
    );
    assert_eq!(
        active.tick_hand(Hand::Main, held.as_ref()),
        UseTick::Cancelled
    );
    assert!(active.finish(&mut held, false).is_none());
    assert!(start().finish(&mut held, false).is_none());
    assert_eq!(start().tick(None), UseTick::Cancelled);
    assert_eq!(start().tick(Some(&stack("apple", 1))), UseTick::Cancelled);
    assert_eq!(held, Some(food.clone()));
    let mut changed = Some(stack("apple", 1));
    let mut active = start();
    for _ in 0..32 {
        active.tick(held.as_ref());
    }
    assert!(active.finish(&mut changed, false).is_none());
    assert_eq!(changed, Some(stack("apple", 1)));
}

#[test]
#[ignore = "requires vanilla registry and consumption snapshots"]
fn food_lag_compensation_is_strict_and_handles_count_changes() {
    let mut held = Some(stack("bread", 2));
    let mut active = data()
        .start(Hand::Off, held.as_ref().unwrap(), 4, false)
        .unwrap();
    assert_eq!(
        active.tick_with_elapsed(held.as_ref(), Duration::from_millis(1650)),
        UseTick::Using { emit: false }
    );
    held = Some(stack("bread", 8));
    assert_eq!(
        active.tick_with_elapsed(held.as_ref(), Duration::from_nanos(1_650_000_001)),
        UseTick::Complete
    );
    let result = active.finish(&mut held, false).unwrap();
    assert_eq!(held, Some(stack("bread", 7)));
    assert_eq!(result.nutrition, 5);
    assert_eq!(result.saturation, 6.);
    assert!(result.remainder.is_none());
    let mut drink = Some(stack("potion", 1));
    let mut active = data()
        .start(Hand::Main, drink.as_ref().unwrap(), 20, false)
        .unwrap();
    assert_eq!(active.animation(), Animation::Drink);
    assert!(!active.consumable().has_particles);
    assert_eq!(
        active.tick_with_elapsed(drink.as_ref(), Duration::from_secs(20)),
        UseTick::Using { emit: false }
    );
    for _ in 1..32 {
        active.tick(drink.as_ref());
    }
    let result = active.finish(&mut drink, false).unwrap();
    assert!(!result.food);
    assert_eq!(drink, Some(stack("glass_bottle", 1)));
    assert!(result.remainder.is_none());
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn stacked_remainders_and_invalid_snapshot_guards() {
    let registry = registry();
    let path = tempfile::NamedTempFile::new().unwrap();
    let valid = json!({"format":2,"protocol":registry.protocol_version(),"data_version":registry.data_version(),
        "entries":[{"id":"minecraft:apple","ticks":2,"animation":"eat","sound":"minecraft:entity.generic.eat",
             "particles":true,"nutrition":4,"saturation":2.4,"can_always_eat":false,
             "remainder":{"id":"minecraft:bowl","count":1},"unsupported":false}]});
    fs::write(path.path(), valid.to_string()).unwrap();
    let data = Consumables::load(path.path(), registry).unwrap();
    for (count, creative) in [(1, false), (3, false), (3, true)] {
        let mut held = Some(stack("apple", count));
        let mut active = data
            .start(Hand::Main, held.as_ref().unwrap(), 0, creative)
            .unwrap();
        active.tick(held.as_ref());
        assert_eq!(active.tick(held.as_ref()), UseTick::Complete);
        let used = active.finish(&mut held, creative).unwrap();
        let expected = if count == 1 {
            stack("bowl", 1)
        } else {
            stack("apple", count - u8::from(!creative))
        };
        assert_eq!(held, Some(expected));
        assert_eq!(
            used.remainder,
            (count > 1 && !creative).then(|| stack("bowl", 1))
        );
    }
    for (key, value) in [
        ("/protocol", json!(1)),
        ("/data_version", json!(1)),
        ("/entries/0/animation", json!("weird")),
        ("/entries/0/ticks", json!(-1)),
        ("/entries/0/saturation", json!(-0.5)),
        ("/entries/0/remainder/count", json!(90)),
        ("/entries/0/id", json!("minecraft:unknown")),
    ] {
        let mut corrupt = valid.clone();
        *corrupt.pointer_mut(key).unwrap() = value;
        fs::write(path.path(), corrupt.to_string()).unwrap();
        assert!(Consumables::load(path.path(), registry).is_err(), "{key}");
    }
}

#[test]
#[ignore = "requires vanilla registry and consumption snapshots"]
fn malformed_status_effect_operations_are_rejected() {
    let path = tempfile::NamedTempFile::new().unwrap();
    let vanilla: serde_json::Value =
        serde_json::from_slice(&fs::read(VANILLA_CONSUMABLES).unwrap()).unwrap();
    for (key, replacement) in [
        ("/operation/probability", json!(-0.1)),
        ("/operation/probability", json!(1.5)),
        ("/operation/action", json!("custom")),
        ("/operation/effects/0/effect", json!("example:hunger")),
        ("/operation/effects/0/instant", json!(true)),
        ("/operation/effects/0/duration", json!(0)),
        ("/operation/effects", json!([])),
    ] {
        let mut raw = vanilla.clone();
        let chicken = raw["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"] == "minecraft:chicken")
            .unwrap();
        *chicken.pointer_mut(key).unwrap() = replacement;
        fs::write(path.path(), serde_json::to_vec(&raw).unwrap()).unwrap();
        assert!(Consumables::load(path.path(), registry()).is_err(), "{key}");
    }
}

#[test]
#[ignore = "requires vanilla registry and consumption snapshots"]
fn ominous_bottle_accepts_names_and_veto_keeps_the_stack() {
    use rustolia::effects::Kind;
    let data = data();
    let plain = stack("ominous_bottle", 2);
    let mut custom = plain.clone();
    custom.set_custom_name(Some("changed")).unwrap();
    assert_eq!(
        data.start(Hand::Off, &custom, 20, false)
            .unwrap()
            .veto_removal(),
        Some(Kind::BadOmen)
    );
    let mut drink = data.start(Hand::Off, &plain, 20, false).unwrap();
    assert_eq!(drink.veto_removal(), Some(Kind::BadOmen));
    assert_eq!(drink.tick(Some(&custom)), UseTick::Cancelled);
    let mut held = Some(plain.clone());
    assert!(drink.finish(&mut held, false).is_none());
    assert_eq!(held, Some(plain));
    assert_eq!(
        data.start(Hand::Main, &stack("apple", 1), 2, false)
            .unwrap()
            .veto_removal(),
        None
    );

    let path = tempfile::NamedTempFile::new().unwrap();
    let vanilla: serde_json::Value =
        serde_json::from_slice(&fs::read(VANILLA_CONSUMABLES).unwrap()).unwrap();
    for (key, value) in [
        ("unsupported", json!(false)),
        ("ticks", json!(30)),
        ("animation", json!("eat")),
        ("operation", json!({"action":"clear"})),
        (
            "remainder",
            json!({"id":"minecraft:glass_bottle","count":1}),
        ),
    ] {
        let mut raw = vanilla.clone();
        let bottle = raw["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["id"] == ominous::OMINOUS_BOTTLE)
            .unwrap();
        bottle[key] = value;
        fs::write(path.path(), serde_json::to_vec(&raw).unwrap()).unwrap();
        assert!(Consumables::load(path.path(), registry()).is_err(), "{key}");
    }
}
