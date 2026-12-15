use rustolia::brewing::{Brewing, Effect, VANILLA_BREWING};
use rustolia::consumption::{Consumables, Hand, UseTick, VANILLA_CONSUMABLES};
use rustolia::effects::{ActiveEffects, Event, Kind};
use rustolia::nbt::Tag;
use rustolia::player_data::{Item, PlayerData, PlayerPose};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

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

#[test]
fn timed_stew_effects_tick_before_decrement_and_restore_hidden_levels() {
    let mut active = ActiveEffects::default();
    active
        .drink(&[
            effect(Kind::Wither, 41, 0),
            effect(Kind::Saturation, 2, 0),
            effect(Kind::Blindness, 2, 0),
            effect(Kind::Weakness, 20, 0),
        ])
        .unwrap();
    active.drink(&[effect(Kind::Weakness, 1, 1)]).unwrap();
    assert!(active.mobility_restricted());
    assert_eq!(active.weakness_modifier(), -8.);
    assert_eq!(
        active.tick(1),
        [Event::Saturation(0), Event::Updated(Kind::Weakness)]
    );
    assert_eq!(active.weakness_modifier(), -4.);
    assert_eq!(
        active.tick(2),
        [
            Event::Wither,
            Event::Saturation(0),
            Event::Removed(Kind::Saturation),
            Event::Removed(Kind::Blindness),
        ]
    );
    assert!(!active.mobility_restricted());
    active.clear();
    assert_eq!(active.weakness_modifier(), 0.);
}

#[test]
fn a_stronger_splash_temporarily_overrides_saved_drink_damage() {
    let mut active = ActiveEffects::default();
    active
        .drink(&[
            effect(Kind::Strength, 600, 0),
            effect(Kind::Weakness, 300, 0),
        ])
        .unwrap();
    assert_eq!(active.attack_damage_modifier(), -1.);
    let updates = active
        .splash(&[effect(Kind::Strength, 42, 1)], 0.5)
        .unwrap();
    assert_eq!(updates, [Event::Updated(Kind::Strength)]);
    assert_eq!(active.attack_damage_modifier(), 2.);
    let mut data = PlayerData::new_creative("Potion", [1; 16], PlayerPose::default()).unwrap();
    data.set_active_effects(&active).unwrap();
    let mut loaded = data.active_effects().unwrap();
    assert_eq!(loaded, active);
    for age in 1..=21 {
        loaded.tick(age);
    }
    assert_eq!(loaded.get(Kind::Strength).unwrap().current().duration, 579);
    assert_eq!(loaded.attack_damage_modifier(), -1.);
    loaded.clear();
    assert_eq!(loaded.attack_damage_modifier(), 0.);
}

#[test]
fn shorter_stronger_potions_suspend_the_current_layer_and_advance_hidden_time() {
    let mut active = ActiveEffects::default();
    assert_eq!(
        active.drink(&[effect(Kind::Poison, 35, 0)]).unwrap(),
        [Event::Added(Kind::Poison)]
    );
    assert_eq!(
        active.drink(&[effect(Kind::Poison, 12, 1)]).unwrap(),
        [Event::Updated(Kind::Poison)]
    );
    assert!(
        active
            .drink(&[effect(Kind::Poison, 37, 0)])
            .unwrap()
            .is_empty()
    );
    assert_eq!(active.tick(0), [Event::Poison]);
    for age in 1..11 {
        assert!(active.tick(age).is_empty());
    }
    assert_eq!(active.tick(11), [Event::Updated(Kind::Poison)]);
    let current = active.get(Kind::Poison).unwrap().current();
    assert_eq!((current.duration, current.amplifier), (25, 0));
    assert_eq!(active.tick(12), [Event::Poison]);
    for age in 13..36 {
        assert!(active.tick(age).is_empty());
    }
    assert_eq!(active.tick(36), [Event::Removed(Kind::Poison)]);
    assert_eq!(active.iter().len(), 0);
}

#[test]
fn infinite_regen_uses_player_ticks_and_six_hundred_tick_refresh_observes_decrement() {
    let mut active = ActiveEffects::default();
    active
        .drink(&[
            effect(Kind::Regeneration, -1, 1),
            effect(Kind::NightVision, 601, 0),
        ])
        .unwrap();
    assert_eq!(active.tick(24), [Event::Updated(Kind::NightVision)]);
    assert_eq!(active.tick(25), [Event::Regenerate]);
    assert_eq!(
        active.get(Kind::Regeneration).unwrap().current().duration,
        -1
    );
    assert_eq!(
        active.clear(),
        [
            Event::Removed(Kind::Regeneration),
            Event::Removed(Kind::NightVision)
        ]
    );
    assert!(active.clear().is_empty());
}

#[test]
fn failed_effect_import_preserves_saved_data_and_drink_is_all_or_nothing() {
    let mut data = PlayerData::new_creative("Potion", [1; 16], PlayerPose::default()).unwrap();
    let mut active = ActiveEffects::default();
    let poison = effect(Kind::Poison, 950, 0);
    let custom = Effect {
        effect: "example:custom".into(),
        ..poison.clone()
    };
    assert!(active.drink(&[poison.clone(), custom]).is_err());
    assert_eq!(active.iter().len(), 0);
    active
        .drink(&[poison, effect(Kind::Poison, 200, 1)])
        .unwrap();
    data.set_active_effects(&active).unwrap();
    assert_eq!(data.active_effects().unwrap(), active);
    let mut root = data.into_nbt();
    let Some(Tag::List(list)) = root.get_mut("active_effects") else {
        panic!()
    };
    let Tag::Compound(row) = &mut list[0] else {
        panic!()
    };
    row.insert("PluginData", Tag::Int(123));
    let mut saved = PlayerData::from_nbt(root.clone(), [1; 16]).unwrap();
    assert!(saved.active_effects().is_err());
    assert!(saved.set_active_effects(&ActiveEffects::default()).is_err());
    assert_eq!(saved.into_nbt(), root);
}

#[test]
#[ignore = "requires vanilla registry, consumption and brewing snapshots"]
fn ordinary_drink_tokens_bind_the_potion_and_preserve_unsupported_bottles() {
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let recipes = Brewing::load(VANILLA_BREWING, r).unwrap();
    let use_items = Consumables::load(VANILLA_CONSUMABLES, r).unwrap();
    let start =
        |stack: &Item| use_items.start_with_brewing(Hand::Main, stack, 20, false, Some(&recipes));
    let mut num = 0;
    for name in r.entries("minecraft:potion").unwrap() {
        let mut stack = Item::new("potion", 1).unwrap();
        stack.set_potion(name, r).unwrap();
        assert!(use_items.start(Hand::Main, &stack, 20, false).is_none());
        let mut token = start(&stack).unwrap_or_else(|| panic!("unsupported potion {name}"));
        num += 1;
        let mut held = Some(stack.clone());
        for _ in 1..32 {
            assert!(matches!(token.tick(held.as_ref()), UseTick::Using { .. }));
        }
        assert_eq!(token.tick(held.as_ref()), UseTick::Complete);
        let result = token.finish(&mut held, false).unwrap();
        assert_eq!(result.effects, recipes.effects(name).unwrap());
        assert_eq!(held, Some(Item::new("glass_bottle", 1).unwrap()));
        let mut cancelled = start(&stack).unwrap();
        stack
            .set_potion(
                if name == "minecraft:water" {
                    "healing"
                } else {
                    "water"
                },
                r,
            )
            .unwrap();
        assert_eq!(cancelled.tick(Some(&stack)), UseTick::Cancelled);
        assert!(cancelled.finish(&mut Some(stack), false).is_none());
    }
    assert_eq!(num, 46);
    let mut thrown = Item::new("splash_potion", 1).unwrap();
    thrown.set_potion("infested", r).unwrap();
    assert!(start(&thrown).is_none());
}

#[test]
#[ignore = "requires vanilla registry, consumption and brewing snapshots"]
fn turtle_master_applies_both_effects_and_creative_keeps_the_drink() {
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let recipes = Brewing::load(VANILLA_BREWING, r).unwrap();
    let use_items = Consumables::load(VANILLA_CONSUMABLES, r).unwrap();
    let mut stack = Item::new("potion", 1).unwrap();
    stack.set_potion("strong_turtle_master", r).unwrap();
    let mut held = Some(stack.clone());
    let mut token = use_items
        .start_with_brewing(Hand::Off, &stack, 20, true, Some(&recipes))
        .unwrap();
    for _ in 0..32 {
        token.tick(held.as_ref());
    }
    let result = token.finish(&mut held, true).unwrap();
    assert_eq!(held, Some(stack));
    let mut active = ActiveEffects::default();
    assert_eq!(active.drink(&result.effects).unwrap().len(), 2);
    assert_eq!(
        (active.level(Kind::Slowness), active.level(Kind::Resistance)),
        (6, 4)
    );
    assert!(result.remainder.is_none());
}

#[test]
fn absorption_reapplication_restores_only_granted_hearts_and_depletion_ends_the_effect() {
    let mut active = ActiveEffects::default();
    active.drink(&[effect(Kind::Absorption, 100, 0)]).unwrap();
    assert_eq!(active.absorption(), 4.);
    assert_eq!(active.absorb(3.75), 3.75);
    assert!(
        active
            .drink(&[effect(Kind::Absorption, 60, 0)])
            .unwrap()
            .is_empty()
    );
    assert_eq!(active.absorption(), 4.);
    active.drink(&[effect(Kind::Absorption, 2, 3)]).unwrap();
    assert_eq!(active.absorption(), 16.);
    active.absorb(2.);
    let mut data = PlayerData::new_creative("Tester", [4; 16], PlayerPose::default()).unwrap();
    data.set_active_effects(&active).unwrap();
    assert_eq!(data.active_effects().unwrap(), active);
    assert!(active.tick(1).is_empty());
    assert_eq!(active.tick(2), [Event::Updated(Kind::Absorption)]);
    assert_eq!(active.absorption(), 4.);
    assert_eq!(active.absorb(11.), 4.);
    assert_eq!(active.absorption(), 0.);
    assert_eq!(active.level(Kind::Absorption), 1);
    assert_eq!(active.tick(3), [Event::Removed(Kind::Absorption)]);
    assert!(active.is_empty());
    let mut bad = data.into_nbt();
    bad.insert("AbsorptionAmount", Tag::Float(17f32.to_bits()));
    let data = PlayerData::from_nbt(bad, [4; 16]).unwrap();
    assert!(data.active_effects().is_err());
}

#[test]
fn hunger_ticks_each_owner_step_including_its_final_tick() {
    let mut active = ActiveEffects::default();
    active.drink(&[effect(Kind::Hunger, 2, 2)]).unwrap();
    let next = active.tick(1);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].hunger_exhaustion(), Some(0.015));
    assert_eq!(
        active.tick(2),
        [Event::Hunger(2), Event::Removed(Kind::Hunger)]
    );
    assert!(active.tick(3).is_empty());
}
