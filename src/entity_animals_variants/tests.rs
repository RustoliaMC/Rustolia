use super::cow::{
    self, MushroomCow, MushroomInteraction, MushroomVariant, SavedVariants, flower_effect,
};
use super::equine::{Markings, Variant};
use super::frog::{self, TadpoleAi, TadpoleInput, TadpoleWorld};
use super::golem::{AbstractGolem, CopperGolemOxidationLevels, WeatherState};
use super::pig::{self, LightningResult, Pig, PigInteraction};
use super::sniffer::{
    Activity, AiInput, AiWorld, Conditions, DigWorld, Event, GlobalPos, IdleBehavior, Sniffer,
    SnifferAi, State,
};
use super::variant::*;
use super::{BlockPos, chicken, feline, nautilus, wolf};

#[derive(Default)]
struct World<'a> {
    biome: &'static str,
    tag: &'a str,
    moon: MoonPhase,
    in_hut_piece: bool,
}

impl SpawnWorld for World<'_> {
    fn biome(&self, _: BlockPos) -> &str {
        self.biome
    }
    fn moon_phase(&self, block_center: [f64; 3]) -> MoonPhase {
        assert_eq!(block_center, [4.5, 63.5, -4.5]);
        self.moon
    }
    fn biome_in_tag(&self, biome: &str, tag: &str) -> bool {
        biome == self.biome && tag == self.tag
    }
    fn has_structure_piece(&self, pos: BlockPos, structures: &HolderSet<'_>) -> bool {
        self.in_hut_piece
            && pos == [4, 63, -5]
            && matches!(
                structures,
                HolderSet::Tag("minecraft:cats_spawn_as_black")
                    | HolderSet::Direct(["minecraft:swamp_hut"])
            )
    }
}

fn context<'a>(world: &'a World<'_>) -> SpawnContext<'a> {
    SpawnContext::new(world, [4, 63, -5])
}

#[test]
fn selectors_keep_only_highest_matches_and_preserve_duplicate_weight() {
    struct Provider<'a>(&'a [Selector<SpawnCondition<'a>>]);
    impl<'a> PriorityProvider<SpawnContext<'_>> for Provider<'a> {
        type Condition = SpawnCondition<'a>;
        fn selectors(&self) -> &[Selector<Self::Condition>] {
            self.0
        }
    }

    let world = World {
        biome: "minecraft:grove",
        ..World::default()
    };
    let ctx = context(&world);
    let never = SpawnCondition::Biome(BiomeCheck(HolderSet::Direct(&["minecraft:plains"])));
    let entries = [
        Provider(&[Selector::fallback(i32::MIN)]),
        Provider(&[
            Selector::new(never, i32::MAX),
            Selector::fallback(4),
            Selector::fallback(4),
        ]),
        Provider(&[Selector::fallback(4), Selector::fallback(0)]),
        Provider(&[]),
    ];
    let selected = PriorityProvider::select(&entries, &ctx);
    assert_eq!(selected.len(), 3);
    assert!(std::ptr::eq(selected[0], &entries[1]));
    assert!(std::ptr::eq(selected[1], &entries[1]));
    assert!(std::ptr::eq(selected[2], &entries[2]));
    for (index, expected) in selected.iter().enumerate() {
        let picked = PriorityProvider::pick(
            &entries,
            &mut |bound| {
                assert_eq!(bound, 3);
                index
            },
            &ctx,
        )
        .unwrap();
        assert!(std::ptr::eq(picked, *expected));
    }
    assert!(PriorityProvider::pick(&entries, &mut |_| usize::MAX, &ctx).is_none());
    assert!(
        PriorityProvider::pick(
            &entries[3..],
            &mut |_| panic!("empty selection drew a value"),
            &ctx
        )
        .is_none()
    );
    assert_eq!(PriorityProvider::select(&entries[..1], &ctx).len(), 1);
}

#[test]
fn spawn_conditions_query_biome_structure_pieces_and_inclusive_moon_bounds() {
    let world = World {
        biome: "minecraft:grove",
        tag: "minecraft:is_snowy",
        moon: MoonPhase::WaningGibbous,
        in_hut_piece: true,
    };
    let ctx = context(&world);
    assert!(BiomeCheck(HolderSet::Direct(&["minecraft:grove"])).test(&ctx));
    assert!(!BiomeCheck(HolderSet::Direct(&[])).test(&ctx));
    assert!(BiomeCheck(HolderSet::Tag("minecraft:is_snowy")).test(&ctx));
    assert!(!BiomeCheck(HolderSet::Tag("minecraft:is_jungle")).test(&ctx));
    assert!(StructureCheck(HolderSet::Direct(&["minecraft:swamp_hut"])).test(&ctx));
    assert!(StructureCheck(HolderSet::Tag("minecraft:cats_spawn_as_black")).test(&ctx));
    assert!(
        !StructureCheck(HolderSet::Tag("minecraft:cats_spawn_as_black"))
            .test(&SpawnContext::new(&world, [4, 63, -6]))
    );
    assert!(
        MoonBrightnessCheck {
            min: Some(0.75),
            max: Some(0.75)
        }
        .test(&ctx)
    );
    assert!(!MoonBrightnessCheck::at_least(0.9).test(&ctx));
    assert!(
        !MoonBrightnessCheck {
            min: None,
            max: Some(0.5)
        }
        .test(&ctx)
    );
    assert_eq!(
        [
            MoonPhase::Full,
            MoonPhase::WaningGibbous,
            MoonPhase::ThirdQuarter,
            MoonPhase::WaningCrescent,
            MoonPhase::New,
            MoonPhase::WaxingCrescent,
            MoonPhase::FirstQuarter,
            MoonPhase::WaxingGibbous,
        ]
        .map(MoonPhase::brightness),
        [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75],
    );
    assert_eq!(
        SpawnConditions::IDS,
        [
            "minecraft:structure",
            "minecraft:moon_brightness",
            "minecraft:biome"
        ]
    );
}

#[test]
fn variant_holder_persistence_handles_missing_and_unknown_keys() {
    assert_eq!(
        VariantUtils::write_variant(Some(&cow::VARIANTS[0])),
        Some("minecraft:temperate")
    );
    assert_eq!(VariantUtils::write_variant::<cow::CowVariant>(None), None);
    assert_eq!(
        VariantUtils::read_variant(&cow::VARIANTS, Some("warm"))
            .unwrap()
            .id,
        "minecraft:warm"
    );
    assert!(VariantUtils::read_variant(&cow::VARIANTS, Some("other:warm")).is_none());
    assert_eq!(
        VariantUtils::get_default_or_any(&cow::VARIANTS, "missing"),
        cow::VARIANTS.first()
    );
    assert!(VariantUtils::get_default_or_any::<cow::CowVariant>(&[], "missing").is_none());
    assert!(
        VariantUtils::pick_random_sound_variant::<cow::CowSoundVariant>(&[], &mut |_| panic!(
            "empty registry drew a value"
        ))
        .is_none()
    );
    assert_eq!(
        ResourceTexture("custom:entity/example").texture_path(),
        "custom:textures/entity/example.png"
    );
}

fn ids<T, const N: usize>(rows: &[RegistryEntry<T>; N]) -> [&str; N] {
    std::array::from_fn(|index| rows[index].id)
}

#[test]
fn temperature_registries_have_exact_models_assets_and_spawn_tags() {
    let expected = ["minecraft:temperate", "minecraft:warm", "minecraft:cold"];
    assert_eq!(ids(&chicken::VARIANTS), expected);
    assert_eq!(ids(&cow::VARIANTS), expected);
    assert_eq!(ids(&pig::VARIANTS), expected);
    assert_eq!(ids(&frog::VARIANTS), expected);
    assert_eq!(ids(&nautilus::VARIANTS), &expected[..2]);

    macro_rules! farm {
        ($registry:ident, $animal:literal, $model:expr) => {
            for (index, temperature) in ["temperate", "warm", "cold"].into_iter().enumerate() {
                let variant = $registry::VARIANTS[index].value;
                let path = format!("minecraft:entity/{}/{}_{}", $animal, $animal, temperature);
                assert_eq!(variant.model_and_texture.asset.0, path);
                assert_eq!(variant.baby_asset.0, format!("{path}_baby"));
                assert_eq!(
                    variant.model_and_texture.model.serialized_name(),
                    $model[index]
                );
                let tag = format!("minecraft:spawns_{temperature}_variant_farm_animals");
                let test_world = World {
                    tag: &tag,
                    ..World::default()
                };
                let selected =
                    PriorityProvider::pick(&$registry::VARIANTS, &mut |_| 0, &context(&test_world))
                        .unwrap();
                assert_eq!(selected.id, expected[index]);
            }
        };
    }
    farm!(chicken, "chicken", ["normal", "normal", "cold"]);
    farm!(cow, "cow", ["normal", "warm", "cold"]);
    farm!(pig, "pig", ["normal", "normal", "cold"]);
    for (index, temperature) in ["temperate", "warm", "cold"].into_iter().enumerate() {
        assert_eq!(
            frog::VARIANTS[index].value.asset.0,
            format!("minecraft:entity/frog/frog_{temperature}")
        );
        let tag = format!("minecraft:spawns_{temperature}_variant_frogs");
        let test_world = World {
            tag: &tag,
            ..World::default()
        };
        assert_eq!(
            PriorityProvider::select(&frog::VARIANTS, &context(&test_world))[0].id,
            expected[index]
        );
    }
    for (row, model, texture) in [
        (
            &nautilus::VARIANTS[0],
            "normal",
            "minecraft:entity/nautilus/zombie_nautilus",
        ),
        (
            &nautilus::VARIANTS[1],
            "warm",
            "minecraft:entity/nautilus/zombie_nautilus_coral",
        ),
    ] {
        assert_eq!(row.value.model_and_texture.asset.0, texture);
        assert_eq!(row.value.model_and_texture.model.serialized_name(), model);
    }
    let world = World {
        tag: "minecraft:spawns_coral_variant_zombie_nautilus",
        ..World::default()
    };
    assert_eq!(
        PriorityProvider::select(&nautilus::VARIANTS, &context(&world))[0].id,
        "minecraft:warm"
    );
}

#[test]
fn cat_and_wolf_visual_tables() {
    let cats = [
        "tabby",
        "black",
        "red",
        "siamese",
        "british_shorthair",
        "calico",
        "persian",
        "ragdoll",
        "white",
        "jellie",
        "all_black",
    ];
    for (cat, key) in feline::VARIANTS.iter().zip(cats) {
        assert_eq!(cat.id, format!("minecraft:{key}"));
        assert_eq!(cat.value.asset.0, format!("minecraft:entity/cat/cat_{key}"));
        assert_eq!(
            cat.value.baby_asset.0,
            format!("minecraft:entity/cat/cat_{key}_baby")
        );
    }
    let mut world = World {
        moon: MoonPhase::New,
        ..World::default()
    };
    assert_eq!(
        PriorityProvider::select(&feline::VARIANTS, &context(&world)).len(),
        10
    );
    world.moon = MoonPhase::Full;
    assert_eq!(
        PriorityProvider::select(&feline::VARIANTS, &context(&world)).len(),
        11
    );
    world.in_hut_piece = true;
    assert_eq!(
        PriorityProvider::select(&feline::VARIANTS, &context(&world)),
        vec![&feline::VARIANTS[10]]
    );

    let wolves = [
        ("pale", "wolf", "", ""),
        ("spotted", "wolf_spotted", "", "minecraft:is_savanna"),
        ("snowy", "wolf_snowy", "minecraft:grove", ""),
        ("black", "wolf_black", "minecraft:old_growth_pine_taiga", ""),
        ("ashen", "wolf_ashen", "minecraft:snowy_taiga", ""),
        ("rusty", "wolf_rusty", "", "minecraft:is_jungle"),
        ("woods", "wolf_woods", "minecraft:forest", ""),
        (
            "chestnut",
            "wolf_chestnut",
            "minecraft:old_growth_spruce_taiga",
            "",
        ),
        ("striped", "wolf_striped", "", "minecraft:is_badlands"),
    ];
    for (wolf, (key, texture, biome, tag)) in wolf::VARIANTS.iter().zip(wolves) {
        assert_eq!(wolf.id, format!("minecraft:{key}"));
        let assets = wolf.value.assets;
        let baby = wolf.value.baby_assets;
        let base = format!("minecraft:entity/wolf/{texture}");
        assert_eq!(assets.wild.0, base);
        assert_eq!(assets.tame.0, format!("{base}_tame"));
        assert_eq!(assets.angry.0, format!("{base}_angry"));
        assert_eq!(baby.wild.0, format!("{base}_baby"));
        assert_eq!(baby.tame.0, format!("{base}_tame_baby"));
        assert_eq!(baby.angry.0, format!("{base}_angry_baby"));
        let world = World {
            biome,
            tag,
            ..World::default()
        };
        assert_eq!(
            PriorityProvider::select(&wolf::VARIANTS, &context(&world)),
            vec![wolf]
        );
    }
}

#[test]
fn all_sound_variant_keys_and_event_ids() {
    macro_rules! expect_events {
        ($sound:expr, $entity:expr, $($field:ident => $event:literal),+ $(,)?) => {
            $(assert_eq!($sound.$field, format!("minecraft:entity.{}.{}", $entity, $event));)+
        };
    }
    macro_rules! check_set {
        ($module:ident, $animal:literal, $rows:expr; $($field:ident => $event:literal),+ $(,)?) => {{
            for (row, (key, family)) in $module::SOUND_VARIANTS.iter().zip($rows) {
                let adult = row.value.for_age(false);
                let baby = row.value.for_age(true);
                assert_eq!(row.id, format!("minecraft:{key}"));
                expect_events!(adult, family, $($field => $event),+);
                expect_events!(baby, concat!("baby_", $animal), $($field => $event),+);
            }
            assert_eq!($module::SOUND_VARIANTS.len(), $rows.len());
        }};
    }
    check_set!(chicken, "chicken", [("classic", "chicken"), ("picky", "chicken_picky")];
        ambient_sound => "ambient", hurt_sound => "hurt", death_sound => "death");
    check_set!(pig, "pig", [("classic", "pig"), ("big", "pig_big"), ("mini", "pig_mini")];
        ambient_sound => "ambient", hurt_sound => "hurt", death_sound => "death", eat_sound => "eat");
    check_set!(feline, "cat", [("classic", "cat"), ("royal", "cat_royal")];
        ambient_sound => "ambient", stray_ambient_sound => "stray_ambient", hiss_sound => "hiss",
        hurt_sound => "hurt", death_sound => "death", eat_sound => "eat", beg_for_food_sound => "beg_for_food",
        purr_sound => "purr", purreow_sound => "purreow");
    check_set!(wolf, "wolf", [("classic", "wolf"), ("puglin", "wolf_puglin"), ("sad", "wolf_sad"),
        ("angry", "wolf_angry"), ("grumpy", "wolf_grumpy"), ("big", "wolf_big"), ("cute", "wolf_cute")];
        ambient_sound => "ambient", death_sound => "death", growl_sound => "growl", hurt_sound => "hurt",
        pant_sound => "pant", whine_sound => "whine");
    for (steps, entity) in [
        (
            chicken::SOUND_VARIANTS
                .iter()
                .map(|v| {
                    (
                        v.value.adult_sounds.step_sound,
                        v.value.baby_sounds.step_sound,
                    )
                })
                .collect::<Vec<_>>(),
            "chicken",
        ),
        (
            pig::SOUND_VARIANTS
                .iter()
                .map(|v| {
                    (
                        v.value.adult_sounds.step_sound,
                        v.value.baby_sounds.step_sound,
                    )
                })
                .collect(),
            "pig",
        ),
        (
            wolf::SOUND_VARIANTS
                .iter()
                .map(|v| {
                    (
                        v.value.adult_sounds.step_sound,
                        v.value.baby_sounds.step_sound,
                    )
                })
                .collect(),
            "wolf",
        ),
    ] {
        for (adult, baby) in steps {
            assert_eq!(adult, format!("minecraft:entity.{entity}.step"));
            assert_eq!(baby, format!("minecraft:entity.baby_{entity}.step"));
        }
    }
    assert_eq!(
        ids(&cow::SOUND_VARIANTS),
        ["minecraft:classic", "minecraft:moody"]
    );
    for (row, entity) in cow::SOUND_VARIANTS.iter().zip(["cow", "cow_moody"]) {
        expect_events!(row.value, entity, ambient_sound => "ambient", hurt_sound => "hurt",
            death_sound => "death", step_sound => "step");
    }
}

#[test]
fn equine_ids_and_copper_golem_levels() {
    let names = [
        "white",
        "creamy",
        "chestnut",
        "brown",
        "black",
        "gray",
        "dark_brown",
    ];
    for (index, name) in names.into_iter().enumerate() {
        let variant = Variant::by_id(index as i32 - 7);
        assert_eq!(usize::from(variant.id()), index);
        assert_eq!(variant.serialized_name(), name);
        assert_eq!(Variant::from_serialized_name(name), Some(variant));
    }
    assert_eq!(Markings::by_id(-1), Markings::BlackDots);
    assert_eq!(Markings::by_id(5), Markings::None);
    assert_eq!(Markings::by_id(i32::MIN).id(), 2);

    for (weather, texture, sound) in [
        (WeatherState::Unaffected, "", ""),
        (WeatherState::Exposed, "_exposed", ""),
        (WeatherState::Weathered, "_weathered", "_weathered"),
        (WeatherState::Oxidized, "_oxidized", "_oxidized"),
    ] {
        let level = CopperGolemOxidationLevels::get(weather);
        assert_eq!(
            level.texture,
            format!("minecraft:textures/entity/copper_golem/copper_golem{texture}.png")
        );
        assert_eq!(
            level.eye_texture,
            format!("minecraft:textures/entity/copper_golem/copper_golem_eyes{texture}.png")
        );
        for (actual, action) in [
            (level.spin_head_sound, "spin"),
            (level.hurt_sound, "hurt"),
            (level.death_sound, "death"),
            (level.step_sound, "step"),
        ] {
            assert_eq!(
                actual,
                format!("minecraft:entity.copper_golem{sound}.{action}")
            );
        }
    }
    assert_eq!(AbstractGolem::AMBIENT_SOUND_INTERVAL, 120);
    assert_eq!(AbstractGolem.ambient_sound(), None);
    assert_eq!(AbstractGolem.hurt_sound(), None);
    assert_eq!(AbstractGolem.death_sound(), None);
    assert!(!AbstractGolem.remove_when_far_away(f64::MAX));
}

#[test]
fn cow_spawn_and_saved_variants() {
    let mut cow = cow::Cow::default();
    assert_eq!(
        cow.base.milk("minecraft:bucket", true).unwrap().item,
        "minecraft:milk_bucket"
    );
    assert!(cow.base.milk("minecraft:bucket", false).is_none());
    let world = World {
        tag: "minecraft:spawns_warm_variant_farm_animals",
        ..World::default()
    };
    cow.finalize_spawn(
        &cow::VARIANTS,
        &cow::SOUND_VARIANTS,
        &context(&world),
        &mut |bound| bound - 1,
    );
    assert_eq!(cow.variant.id, "minecraft:warm");
    assert_eq!(
        cow.sound_set().ambient_sound,
        "minecraft:entity.cow_moody.ambient"
    );
    let mut loaded = cow::Cow::default();
    loaded.load_variants(cow.save_variants(), &cow::VARIANTS, &cow::SOUND_VARIANTS);
    assert_eq!(loaded, cow);
    loaded.load_variants(
        SavedVariants {
            variant: Some("missing"),
            sound_variant: None,
        },
        &cow::VARIANTS,
        &cow::SOUND_VARIANTS,
    );
    assert_eq!(loaded, cow);
    loaded.base.baby = true;
    assert_eq!(loaded.dimensions().eye_height, 0.69);
    assert!(loaded.base.milk("minecraft:bucket", true).is_none());
}

#[test]
fn mooshroom_lightning_flips_once_per_bolt_and_brown_flower_milking_is_one_shot() {
    let mut mooshroom = MushroomCow::default();
    let interact = |cow: &mut MushroomCow, item| cow.interact(item, true, Some, None);
    assert_eq!(
        interact(&mut mooshroom, "minecraft:allium"),
        MushroomInteraction::Pass
    );
    assert_eq!(
        mooshroom.thunder_hit(7).unwrap().id,
        "minecraft:entity.mooshroom.convert"
    );
    assert_eq!(mooshroom.variant, MushroomVariant::Brown);
    assert!(mooshroom.thunder_hit(7).is_none());
    assert!(matches!(
        interact(&mut mooshroom, "minecraft:allium"),
        MushroomInteraction::AteFlower {
            effect_particles: 4,
            ..
        }
    ));
    assert_eq!(
        interact(&mut mooshroom, "minecraft:poppy"),
        MushroomInteraction::AlreadyFed { smoke_particles: 2 }
    );

    // Stored stew survives another bolt, and milking clears it.
    mooshroom.thunder_hit(8).unwrap();
    assert_eq!(mooshroom.variant, MushroomVariant::Red);
    let (kind, effects) = mooshroom.save();
    let mut loaded = MushroomCow::default();
    loaded.load(Some(kind), effects.map(<[_]>::to_vec));
    let first = interact(&mut loaded, "minecraft:bowl");
    assert_eq!(first.stew_item(), Some("minecraft:suspicious_stew"));
    let MushroomInteraction::Stew {
        effects: Some(effects),
        sound,
    } = first
    else {
        panic!("expected suspicious stew");
    };
    assert_eq!(effects, [flower_effect("minecraft:allium").unwrap()]);
    assert_eq!(sound.id, "minecraft:entity.mooshroom.suspicious_milk");
    assert_eq!(
        interact(&mut loaded, "minecraft:bowl").stew_item(),
        Some("minecraft:mushroom_stew")
    );
}

#[test]
fn mooshroom_flower_catalog_shearing_and_breeding() {
    for (flower, expected, ticks) in [
        ("dandelion", "saturation", 7),
        ("golden_dandelion", "saturation", 7),
        ("blue_orchid", "saturation", 7),
        ("poppy", "night_vision", 100),
        ("torchflower", "night_vision", 100),
        ("allium", "fire_resistance", 60),
        ("azure_bluet", "blindness", 220),
        ("open_eyeblossom", "blindness", 220),
        ("closed_eyeblossom", "nausea", 140),
        ("red_tulip", "weakness", 140),
        ("pink_tulip", "weakness", 140),
        ("orange_tulip", "weakness", 140),
        ("white_tulip", "weakness", 140),
        ("oxeye_daisy", "regeneration", 140),
        ("cornflower", "jump_boost", 100),
        ("wither_rose", "wither", 140),
        ("lily_of_the_valley", "poison", 220),
    ] {
        let effect = flower_effect(&format!("minecraft:{flower}")).unwrap();
        assert_eq!(effect.effect, format!("minecraft:{expected}"));
        assert_eq!(effect.duration_ticks, ticks);
    }
    assert!(flower_effect("minecraft:sunflower").is_none());
    let mut mooshroom = MushroomCow::default();
    assert_eq!(
        mooshroom.default_shear_drops(),
        vec!["minecraft:red_mushroom"; 5]
    );
    mooshroom.variant = MushroomVariant::Brown;
    let event = mooshroom.interact("minecraft:shears", true, Some, None);
    let MushroomInteraction::Sheared {
        drops,
        tool_damage,
        sound,
        conversion,
    } = event
    else {
        panic!("expected shearing");
    };
    assert_eq!(drops, vec!["minecraft:brown_mushroom"; 5]);
    assert_eq!(tool_damage, 1);
    assert_eq!(sound.id, "minecraft:entity.mooshroom.shear");
    assert_eq!(conversion.entity_type, "minecraft:cow");
    assert_eq!(conversion.reason, "SHEARED");
    assert_eq!(conversion.explosion_particles, 1);
    assert_eq!(
        mooshroom.interact("minecraft:shears", true, |_| None, None),
        MushroomInteraction::Pass
    );
    assert_eq!(
        mooshroom.offspring_variant(&mooshroom, &mut |bound| {
            assert_eq!(bound, 1024);
            0
        }),
        MushroomVariant::Red
    );
    mooshroom.base.baby = true;
    assert_eq!(
        mooshroom.interact(
            "minecraft:shears",
            true,
            |_| panic!("baby cannot be sheared"),
            None
        ),
        MushroomInteraction::Pass
    );
    assert!(MushroomCow::check_spawn(true, 9));
    assert!(!MushroomCow::check_spawn(true, 8));
    assert!(!MushroomCow::check_spawn(false, 15));
}

#[test]
fn pig_saddle_interaction_steering_lightning_and_variants() {
    let mut pig = Pig {
        baby: true,
        ..Pig::default()
    };
    assert!(pig.equip_saddle().is_none());
    pig.baby = false;
    assert_eq!(
        pig.interact(false, false, false, || false, true),
        PigInteraction::EquipSaddle
    );
    assert_eq!(pig.equip_saddle(), Some(Pig::SADDLE_SOUND));
    assert_eq!(
        pig.interact(false, false, false, || panic!("mount first"), false),
        PigInteraction::Mount
    );
    assert_eq!(
        pig.interact(true, false, false, || true, false),
        PigInteraction::HandledByAnimal
    );
    assert_eq!(
        pig.interact(false, false, true, || false, false),
        PigInteraction::Pass
    );
    assert_eq!(
        pig.interact(false, true, false, || false, false),
        PigInteraction::Pass
    );
    assert!(pig.is_controlled_by_player(true, true));
    assert!(!pig.is_controlled_by_player(true, false));
    assert!(pig.steering.boost(&mut |bound| {
        assert_eq!(bound, 841);
        840
    }));
    assert_eq!(pig.steering.total(), 980);
    assert!(!pig.steering.boost(&mut |_| panic!("already boosting")));
    for _ in 0..490 {
        assert_eq!(pig.tick_ridden(90.0, 30.0), [90.0, 15.0]);
    }
    assert!((pig.ridden_speed(Pig::MOVEMENT_SPEED) - 0.1209375).abs() < 0.000001);
    for _ in 490..982 {
        pig.steering.tick();
    }
    assert_eq!(pig.steering.factor(), 1.0);

    assert_eq!(
        pig.thunder_hit(true, true, true),
        LightningResult::BaseLightning
    );
    assert_eq!(
        pig.thunder_hit(false, false, true),
        LightningResult::BaseLightning
    );
    assert_eq!(
        pig.thunder_hit(false, true, false),
        LightningResult::Cancelled
    );
    let LightningResult::Convert(conversion) = pig.thunder_hit(false, true, true) else {
        panic!("expected conversion");
    };
    assert_eq!(conversion.entity_type, "minecraft:zombified_piglin");
    assert_eq!(conversion.spawn_reason, "LIGHTNING");
    assert!(
        conversion.persistent
            && conversion.populate_default_equipment
            && conversion.preserve_can_pick_up_loot
    );
    assert!(!conversion.keep_equipment);

    let world = World {
        tag: "minecraft:spawns_cold_variant_farm_animals",
        ..World::default()
    };
    pig.finalize_spawn(
        &pig::VARIANTS,
        &pig::SOUND_VARIANTS,
        &context(&world),
        &mut |bound| bound - 1,
    );
    assert_eq!(pig.variant.id, "minecraft:cold");
    assert_eq!(pig.sound_set().eat_sound, "minecraft:entity.pig_mini.eat");
    let mut baby = Pig {
        baby: true,
        ..Pig::default()
    };
    baby.load_variants(pig.save_variants(), &pig::VARIANTS, &pig::SOUND_VARIANTS);
    assert_eq!(baby.sound_set().eat_sound, "minecraft:entity.baby_pig.eat");
    assert_eq!(baby.variant, pig.variant);
}

#[derive(Default)]
struct SnifferWorld {
    draws: Vec<(i32, i32)>,
    diggable: bool,
    reachable: bool,
    owns_explored: bool,
}

impl DigWorld for SnifferWorld {
    fn dimension(&self) -> &str {
        "minecraft:overworld"
    }
    fn inside_world_border(&self, [x, _, _]: BlockPos) -> bool {
        x > -100
    }
    fn is_diggable(&self, _: BlockPos) -> bool {
        self.diggable
    }
    fn can_reach(&self, _: BlockPos, accuracy: u8) -> bool {
        accuracy == 1 && self.reachable
    }
    fn random_land_position(&mut self, horizontal: i32, vertical: i32) -> Option<BlockPos> {
        self.draws.push((horizontal, vertical));
        match horizontal {
            10 => None,
            12 => Some([-100, 64, 0]),
            _ => Some([horizontal, 64, 0]),
        }
    }
    fn owns_explored_position(&self, _: &GlobalPos) -> bool {
        self.owns_explored
    }
}

impl AiWorld for SnifferWorld {
    fn try_idle_behavior(
        &mut self,
        _: IdleBehavior,
        _: f32,
        _: u8,
        _: &mut Option<super::sniffer::WalkTarget>,
    ) -> bool {
        false
    }
}

#[test]
fn sniffer_runs_all_seven_phases_with_exact_timing_and_seed_drop() {
    let mut sniffer = Sniffer::default();
    let mut ai = SnifferAi::default();
    let mut world = SnifferWorld {
        diggable: true,
        reachable: true,
        ..SnifferWorld::default()
    };
    let input = AiInput {
        conditions: Conditions {
            on_ground: true,
            ..Conditions::default()
        },
        head: [14, 64, 0],
        on_pos: [14, 63, 0],
        ..AiInput::default()
    };
    assert_eq!(sniffer.state(), State::Idling);
    // Highest shuffle key for scenting, then the minimum duration.
    let mut draws = [0, 16_777_215, 0, 0, 0, 0, 0].into_iter();
    ai.tick(&mut sniffer, 0, input, &mut world, &mut |_| {
        draws.next().unwrap_or(0)
    });
    assert_eq!(sniffer.state(), State::Scenting);
    ai.tick(&mut sniffer, 40, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Scenting);
    ai.tick(&mut sniffer, 41, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Idling);
    let mut draws = [0, 0, 16_777_215, 0, 0, 0, 0].into_iter();
    ai.tick(&mut sniffer, 42, input, &mut world, &mut |_| {
        draws.next().unwrap_or(0)
    });
    assert_eq!(sniffer.state(), State::Sniffing);
    ai.tick(&mut sniffer, 83, input, &mut world, &mut |_| 0);
    assert_eq!(world.draws, [(10, 3), (12, 3), (14, 3)]);
    assert_eq!(ai.activity, Activity::Sniff);
    assert_eq!(ai.walk_target.unwrap().pos, [14, 63, 0]);
    ai.tick(&mut sniffer, 84, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Searching);
    assert!(sniffer.ambient_sound().is_none());
    ai.walk_target = None;
    ai.tick(&mut sniffer, 85, input, &mut world, &mut |_| 0);
    assert_eq!(ai.activity, Activity::Dig);
    let events = ai.tick(&mut sniffer, 86, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Digging);
    assert!(events.contains(&Event::DiggingSound));
    let mut events = Vec::new();
    sniffer.tick_effects(120, input.head, false, true, &mut events);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::DigParticles { .. }))
    );
    sniffer.tick_effects(121, input.head, false, true, &mut events);
    assert!(events.contains(&Event::DigParticles {
        at: input.head,
        count: 30
    }));
    events.clear();
    sniffer.tick_effects(205, input.head, false, true, &mut events);
    assert!(events.contains(&Event::DigParticles {
        at: input.head,
        count: 30
    }));
    events.clear();
    sniffer.tick_effects(206, input.head, false, true, &mut events);
    sniffer.tick_effects(206, input.head, false, true, &mut events);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::DropLoot { .. }))
            .count(),
        1
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::DigParticles { .. }))
    );

    ai.tick(&mut sniffer, 246, input, &mut world, &mut |_| 0);
    assert_eq!(ai.sniff_cooldown_until, None);
    ai.tick(&mut sniffer, 247, input, &mut world, &mut |_| 0);
    assert_eq!(ai.sniff_cooldown_until, Some(9847));
    ai.tick(&mut sniffer, 248, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Rising);
    ai.tick(&mut sniffer, 289, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Idling);
    assert_eq!(
        sniffer.explored_positions().next().unwrap().pos,
        input.on_pos
    );
    ai.tick(&mut sniffer, 290, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::FeelingHappy);
    ai.tick(&mut sniffer, 331, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Idling);
    assert!(!ai.happy);
}

#[test]
fn sniffer_interruption_bounds_and_explored_dimension_ownership() {
    let mut sniffer = Sniffer::default();
    for (id, state) in State::ALL.into_iter().enumerate() {
        assert_eq!(State::by_id(id as i32), state);
        assert_eq!(usize::from(state.id()), id);
    }
    assert_eq!(State::by_id(-1), State::Idling);
    assert_eq!(State::by_id(i32::MAX), State::Idling);
    for index in 0..30 {
        sniffer.store_explored_position("minecraft:overworld", [index, 63, 0]);
    }
    assert_eq!(sniffer.explored_positions().len(), 20);
    assert_eq!(
        sniffer.explored_positions().next().unwrap().pos,
        [29, 63, 0]
    );
    assert_eq!(
        sniffer.explored_positions().last().unwrap().pos,
        [10, 63, 0]
    );
    sniffer.store_explored_position("minecraft:the_nether", [2, 63, 0]);
    let mut world = SnifferWorld {
        diggable: true,
        reachable: true,
        owns_explored: true,
        ..SnifferWorld::default()
    };
    assert!(sniffer.can_dig_at(&world, [2, 63, 0]));
    assert!(!sniffer.can_dig_at(&world, [29, 63, 0]));
    world.owns_explored = false;
    assert!(sniffer.can_dig_at(&world, [29, 63, 0]));
    let mut ai = SnifferAi::default();
    ai.activity = Activity::Dig;
    ai.digging = true;
    let mut input = AiInput {
        conditions: Conditions {
            on_ground: true,
            ..Conditions::default()
        },
        ..AiInput::default()
    };
    ai.tick(&mut sniffer, 1, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Digging);
    input.panic_started = true;
    input.conditions.panicking = true;
    ai.tick(&mut sniffer, 2, input, &mut world, &mut |_| 0);
    assert_eq!(sniffer.state(), State::Idling);
    assert!(!ai.digging);
    assert_eq!(ai.sniff_cooldown_until, None);
    let mut events = Vec::new();
    sniffer.transition_to(State::Digging, u64::MAX, &mut events);
    sniffer.tick_effects(u64::MAX, [0; 3], false, true, &mut events);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::DropLoot { .. }))
    );
}

#[derive(Default)]
struct Pond {
    swim_target: Option<BlockPos>,
    core_actions: Vec<&'static str>,
}

impl TadpoleWorld for Pond {
    fn panic(&mut self, speed: f32, _: &mut TadpoleAi) {
        assert_eq!(speed, 2.0);
        self.core_actions.push("panic");
    }
    fn look_at_target_sink(&mut self, yaw: u8, pitch: u8, _: &mut TadpoleAi) {
        assert_eq!((yaw, pitch), (45, 90));
        self.core_actions.push("look");
    }
    fn move_to_target_sink(&mut self, _: &mut TadpoleAi) {
        self.core_actions.push("move");
    }
    fn random_swim_target(&mut self) -> Option<BlockPos> {
        self.swim_target
    }
}

#[test]
fn tadpole_idle_gate_order_swimming_look_interval_and_temptation() {
    let mut tadpole = TadpoleAi::default();
    let mut pond = Pond {
        swim_target: Some([1, 0, 0]),
        ..Pond::default()
    };
    let target = frog::PlayerTarget {
        pos: [2, 0, 0],
        distance_squared: 36.0,
    };
    let mut input = TadpoleInput {
        nearest_visible_player: Some(target),
        in_water: true,
        ..TadpoleInput::default()
    };
    assert_eq!(tadpole.active_activity(), frog::Activity::Idle);
    for _ in 0..29 {
        tadpole.tick(input, &mut pond, &mut |_| 0);
        assert_eq!(tadpole.look_target, None);
    }
    tadpole.tick(input, &mut pond, &mut |_| 0);
    assert_eq!(pond.core_actions[..3], ["panic", "look", "move"]);
    assert_eq!(tadpole.look_target, Some(target.pos));
    assert_eq!(tadpole.walk_target.unwrap().pos, [1, 0, 0]);
    assert_eq!(tadpole.walk_target.unwrap().speed, 0.5);

    tadpole.walk_target = None;
    pond.swim_target = None;
    tadpole.tick(input, &mut pond, &mut |_| 0);
    assert_eq!(tadpole.walk_target.unwrap().pos, target.pos);
    assert_eq!(tadpole.walk_target.unwrap().close_enough, 3);
    input.tempting_player = Some(target);
    tadpole.tick(input, &mut pond, &mut |_| 0);
    assert_eq!(tadpole.walk_target.unwrap().speed, 1.25);
    assert_eq!(tadpole.walk_target.unwrap().close_enough, 2);
    input.tempting_player = Some(frog::PlayerTarget {
        distance_squared: 6.24,
        ..target
    });
    tadpole.tick(input, &mut pond, &mut |_| 0);
    assert!(tadpole.walk_target.is_none());
    input.panicking = true;
    tadpole.tick(input, &mut pond, &mut |_| 0);
    assert_eq!(tadpole.temptation_cooldown, Some(100));
    assert!(tadpole.look_target.is_none());
    input.panicking = false;
    input.nearest_visible_player = None;
    input.tempting_player = Some(target);
    tadpole.tick(input, &mut pond, &mut |_| 0);
    assert_eq!(tadpole.temptation_cooldown, Some(99));
    assert!(tadpole.walk_target.is_none());
}

#[test]
fn package_contracts_cover_all_null_marked_sources() {
    let packages = super::packages::NULL_MARKED_ANIMAL_PACKAGES;
    assert_eq!(packages.len(), 28);
    assert!(packages.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(super::packages::NULL_MARKED_VARIANT_PACKAGE, "variant");
}

#[test]
fn variant_stream_codecs_preserve_ids_and_reject_malformed_input() {
    use super::wire::*;

    let mut bytes = Vec::new();
    write_var_int(-1, &mut bytes);
    write_sniffer_state(State::Rising, &mut bytes);
    write_horse_variant(Variant::DarkBrown, &mut bytes);
    write_holder("minecraft:moody", &cow::SOUND_VARIANTS, &mut bytes).unwrap();
    assert_eq!(bytes, [255, 255, 255, 255, 15, 6, 6, 1]);
    let mut input = bytes.as_slice();
    assert_eq!(read_horse_variant(&mut input), Ok(Variant::DarkBrown));
    assert_eq!(read_sniffer_state(&mut input), Ok(State::Rising));
    assert_eq!(read_horse_variant(&mut input), Ok(Variant::DarkBrown));
    assert_eq!(
        read_holder(&cow::SOUND_VARIANTS, &mut input).unwrap().id,
        "minecraft:moody"
    );
    assert!(input.is_empty());
    assert_eq!(
        read_holder(&cow::SOUND_VARIANTS, &mut &[2][..]),
        Err(DecodeError::UnknownRegistryId)
    );
    assert_eq!(
        read_var_int(&mut &[0x80; 5][..]),
        Err(DecodeError::VarIntTooLong)
    );
    assert_eq!(read_var_int(&mut &[0x80][..]), Err(DecodeError::Truncated));

    let original = cow::VARIANTS[0].value.model_and_texture;
    bytes.clear();
    write_model_and_texture(&original, &mut bytes, |model, output| {
        write_var_int(*model as i32, output)
    })
    .unwrap();
    let mut input = bytes.as_slice();
    let decoded = read_model_and_texture(&mut input, read_var_int).unwrap();
    assert_eq!(decoded.model, cow::ModelType::Normal as i32);
    assert_eq!(decoded.asset.0, original.asset.0);
    assert!(input.is_empty());
    assert_eq!(
        read_model_and_texture(&mut &[0, 1, b'!'][..], read_var_int),
        Err(DecodeError::InvalidIdentifier)
    );
}

#[test]
fn pack_condition_can_borrow_runtime_ids_and_selector_storage() {
    let world = World {
        biome: "example:meadow",
        ..World::default()
    };
    let biome = world.biome.to_string();
    let ids = [biome.as_str()];
    let selector = Selector::new(
        SpawnCondition::Biome(BiomeCheck(HolderSet::Direct(&ids))),
        1,
    );
    let pack = SpawnPrioritySelectors::single(&selector);
    let entries = [SpawnPrioritySelectors::FALLBACK, pack];
    assert_eq!(
        PriorityProvider::select(&entries, &context(&world)),
        vec![&pack]
    );
}

#[test]
fn condition_data_dispatch_and_network_variant_projection() {
    let condition = SpawnCondition::Biome(BiomeCheck(HolderSet::Tag("minecraft:is_jungle")));
    let (id, fields) = condition.to_fields();
    assert_eq!(SpawnCondition::from_fields(id, fields), Ok(condition));
    assert_eq!(
        SpawnCondition::from_fields("structure", fields),
        Err(ConditionDecodeError::MissingField("structures"))
    );
    let inverted = SpawnConditionFields {
        range: Some(MoonBrightnessCheck {
            min: Some(0.8),
            max: Some(0.2),
        }),
        ..Default::default()
    };
    assert_eq!(
        SpawnCondition::from_fields("moon_brightness", inverted),
        Err(ConditionDecodeError::InvertedMoonRange)
    );
    let warm = cow::VARIANTS[1].value;
    let synced = warm.network_value();
    assert_eq!(warm.model_and_texture, synced.model_and_texture);
    assert_eq!(warm.baby_asset, synced.baby_asset);
    assert_eq!(synced.spawn_conditions, SpawnPrioritySelectors::EMPTY);
}
