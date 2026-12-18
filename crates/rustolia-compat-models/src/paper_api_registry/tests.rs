use super::{
    data::{
        dialog::{
            ActionButton, DialogAfterAction, DialogBase, DialogRegistryEntry,
            input::{
                MultilineOptions, NumberRangeDialogInput, OptionEntry, SingleOptionDialogInput,
                TextDialogInput,
            },
            types::{DialogListType, DialogType, MultiActionType},
        },
        *,
    },
    event::{ListenerOrder, RegistryEntryAddConfiguration, RegistryEvent, RegistryEvents},
    keys, *,
};

fn key(value: &str) -> Key {
    value.parse().unwrap()
}

#[test]
fn typed_keys_validate_and_distinguish_registry_and_tag_identity() {
    let game = registries::GAME_EVENT;
    let other = RegistryKey::new(key("pack:game_event"));
    let first = game.parse_key("pack:a/b-_.0").unwrap();
    assert_eq!((first.namespace(), first.value()), ("pack", "a/b-_.0"));
    assert_eq!(first.as_string(), "pack:a/b-_.0");
    assert_ne!(first, other.typed_key(first.key().clone()));
    assert_ne!(
        game.parse_tag("pack:listen").unwrap(),
        other.parse_tag("pack:listen").unwrap()
    );
    assert_eq!(
        game.parse_tag("pack:listen").unwrap().to_string(),
        "#pack:listen (in minecraft:game_event)"
    );
    assert_eq!(key("foo"), key(":foo"));
    assert_eq!(key("foo").to_string(), "minecraft:foo");
    assert!(key("z:a") < key("a:b"));
    for invalid in [
        "a:b:c",
        "a/B",
        "a/b:c",
        "space:has space",
        "💡",
        "#foo",
        "..:foo",
    ] {
        assert!(matches!(
            invalid.parse::<Key>(),
            Err(RegistryError::InvalidKey(_))
        ));
    }
}

#[test]
fn registry_access_distinguishes_missing_delayed_and_published_registries() {
    let mut access = RegistryAccess::new();
    let game = registries::GAME_EVENT;
    assert!(matches!(
        access.get_registry(&game),
        Err(RegistryError::UnknownRegistry(_))
    ));
    access.declare(&game).unwrap();
    assert!(matches!(
        access.get_registry(&game),
        Err(RegistryError::UnavailableRegistry(_))
    ));
    access.publish(Registry::new(game.clone())).unwrap();
    assert_eq!(access.get_registry(&game).unwrap().registry_key(), &game);
    assert!(
        access
            .get_registry_by_type::<GameEventRegistryEntry>()
            .is_some()
    );
    assert!(matches!(
        access.publish(Registry::new(game)),
        Err(RegistryError::DuplicateRegistry(_))
    ));
    let invalid_type = RegistryKey::<String>::new(key("game_event"));
    assert!(matches!(
        access.get_registry(&invalid_type),
        Err(RegistryError::RegistryTypeMismatch(_))
    ));
}

#[test]
fn key_sets_preserve_order_and_duplicates_and_resolve_live_registry_members() {
    let mut registry = Registry::new(registries::ITEM);
    let a = keys::item_type::APPLE;
    let b = keys::item_type::BAKED_POTATO;
    let unknown = registries::ITEM.parse_key("pack:missing").unwrap();
    let value = types::ItemType(a.key().clone());
    registry.register(a.clone(), value.clone()).unwrap();
    registry
        .register(b.clone(), types::ItemType(b.key().clone()))
        .unwrap();
    let set = RegistryKeySet::new(registries::ITEM, [b.clone(), a.clone(), b.clone()]);
    assert_eq!(
        set.values().unwrap().as_ref(),
        &[b.clone(), a.clone(), b.clone()]
    );
    assert_eq!(set.size(), Ok(3));
    let values = set.resolve(&registry).unwrap();
    assert_eq!(RegistryKeySet::from_values(&registry, values).unwrap(), set);
    assert!(matches!(
        RegistryKeySet::from_values(&registry, [&value]),
        Err(RegistryError::UnregisteredValue(_))
    ));
    assert!(matches!(
        RegistryKeySet::new(registries::ITEM, [unknown.clone()]).resolve(&registry),
        Err(RegistryError::MissingEntry(_))
    ));
    assert_eq!(
        Reference::new(&registry, unknown).unwrap().value_or_none(),
        None
    );
    assert_eq!(
        Reference::new(&registry, a).unwrap().value().unwrap(),
        &value
    );
    let wrong = Registry::new(RegistryKey::new(key("pack:item")));
    assert!(matches!(
        set.resolve(&wrong),
        Err(RegistryError::WrongRegistry { .. })
    ));
}

#[test]
fn value_builder_copies_staged_values_and_leaves_failed_adds_out_of_snapshots() {
    let game = registries::GAME_EVENT;
    let a = game.parse_key("pack:staged").unwrap();
    let mut registry = Registry::new(game.clone());
    let mut builder = GameEventRegistryEntry::builder();
    builder.set_range(4).unwrap();
    registry
        .stage_copy_source(a.clone(), builder.build().unwrap())
        .unwrap();

    let mut set = RegistryValueSetBuilder::<_, GameEventBuilder>::with_registry(&registry);
    assert!(matches!(
        set.add(|_| Ok(())),
        Err(RegistryError::BuilderNotCreated)
    ));
    assert!(matches!(
        set.add(|factory| {
            factory.empty()?;
            factory.empty()?;
            Ok(())
        }),
        Err(RegistryError::BuilderAlreadyCreated)
    ));
    set.add(|factory| {
        assert_eq!(*factory.copy_from(&a)?.range()?, 4);
        Ok(())
    })
    .unwrap();
    let first = set.build();
    set.add(|factory| {
        factory.empty()?.set_range(7)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(first.size(), 1);
    assert_eq!(
        set.into_set()
            .values()
            .iter()
            .map(|entry| *entry.range())
            .collect::<Vec<_>>(),
        [4, 7]
    );
    assert!(registry.get_typed(&a).unwrap().is_none());
}

#[test]
fn tags_bind_late_and_distinguish_empty_from_missing() {
    let mut tags = TagStore::new();
    let mut registry = Registry::new(registries::ITEM);
    let item = keys::item_type::APPLE;
    let tag_key = registries::ITEM.parse_tag("pack:fruit").unwrap();
    let tag = tags.get_or_create(tag_key.clone()).unwrap();
    assert!(matches!(tag.size(), Err(RegistryError::MissingTag(_))));
    assert!(matches!(
        registry.freeze(&mut tags),
        Err(RegistryError::MissingTag(_))
    ));
    tags.bind(tag_key.clone(), [item.clone()]).unwrap();
    assert!(matches!(
        registry.freeze(&mut tags),
        Err(RegistryError::MissingEntry(_))
    ));
    registry
        .register(item.clone(), types::ItemType(item.key().clone()))
        .unwrap();
    assert_eq!(tag.contains(&item), Ok(true));
    assert_eq!(tag.resolve(&registry).unwrap().len(), 1);
    assert!(matches!(
        tags.bind(tag_key, []),
        Err(RegistryError::TagAlreadyBound(_))
    ));
    let empty = tags
        .bind(registries::ITEM.parse_tag("pack:empty").unwrap(), [])
        .unwrap();
    assert_eq!(empty.is_empty(), Ok(true));
    registry.freeze(&mut tags).unwrap();
    let late_tag = registries::ITEM.parse_tag("pack:late").unwrap();
    assert!(matches!(
        tags.get_or_create(late_tag.clone()),
        Err(RegistryError::MissingTag(_))
    ));
    assert!(matches!(
        tags.bind(late_tag, []),
        Err(RegistryError::Frozen(_))
    ));
    assert!(matches!(
        registry.register(item, types::ItemType(key("apple"))),
        Err(RegistryError::Frozen(_))
    ));
}

#[test]
fn entry_add_and_compose_run_in_bootstrap_order() {
    let game = registries::GAME_EVENT;
    let original = game.parse_key("pack:first").unwrap();
    let additional = game.parse_key("pack:additional").unwrap();
    let mut registry = Registry::new(game);
    let mut tags = TagStore::new();
    let mut events = RegistryEvents::GAME_EVENT.event_types();

    events
        .entry_add()
        .listen(RegistryEntryAddConfiguration::new().monitor(), |event| {
            assert_eq!(*event.builder().range()?, 6);
            Ok(())
        });
    events.entry_add().listen(
        RegistryEntryAddConfiguration::new()
            .filter_key(original.clone())
            .priority(-2),
        |event| {
            let range = *event.builder().range()?;
            event.builder().set_range(range * 2)?;
            Ok(())
        },
    );
    let original_copy = original.clone();
    let additional_copy = additional.clone();
    let cross_tag = registries::ITEM.parse_tag("pack:fruit").unwrap();
    tags.bind(cross_tag.clone(), []).unwrap();
    events
        .freeze_event()
        .listen(ListenerOrder::Priority(0), move |event| {
            assert_eq!(event.registry_key(), &registries::GAME_EVENT);
            assert_eq!(event.get_or_create_tag(cross_tag.clone())?.size(), Ok(0));
            event
                .registry()
                .register_with(additional_copy.clone(), |factory| {
                    assert_eq!(*factory.copy_from(&original_copy)?.range()?, 6);
                    Ok(())
                })?;
            assert!(matches!(
                event
                    .registry()
                    .register(additional_copy.clone(), |_| unreachable!()),
                Err(RegistryError::DuplicateEntry(_))
            ));
            Ok(())
        });

    let mut normal = GameEventRegistryEntry::builder();
    normal.set_range(3).unwrap();
    events
        .add_loaded(
            &mut registry,
            &mut tags,
            original.clone(),
            normal.build().unwrap(),
        )
        .unwrap();
    events.finish(&mut registry, &mut tags).unwrap();
    assert!(registry.is_frozen());
    assert_eq!(*registry.get_typed(&original).unwrap().unwrap().range(), 6);
    assert_eq!(
        *registry.get_typed(&additional).unwrap().unwrap().range(),
        6
    );
    assert!(matches!(
        events.finish(&mut registry, &mut tags),
        Err(RegistryError::Frozen(_))
    ));
}

#[test]
fn composed_registry_can_bind_requested_tags_before_freeze() {
    let game = registries::GAME_EVENT;
    let tag = game.parse_tag("pack:required").unwrap();
    let entry = game.parse_key("pack:added").unwrap();
    let mut events = RegistryEvents::GAME_EVENT.event_types();
    let requested = tag.clone();
    let added = entry.clone();
    events
        .compose()
        .listen(ListenerOrder::Priority(0), move |event| {
            event.get_or_create_tag(requested.clone())?;
            event.registry().register(added.clone(), |builder| {
                builder.set_range(16)?;
                Ok(())
            })
        });
    let mut registry = Registry::new(game);
    let mut tags = TagStore::new();
    assert!(matches!(
        events.finish(&mut registry, &mut tags),
        Err(RegistryError::MissingTag(_))
    ));
    assert!(registry.is_composed());
    assert!(registry.get_typed(&entry).unwrap().is_some());
    tags.bind(tag, [entry.clone()]).unwrap();
    events.finish(&mut registry, &mut tags).unwrap();
    assert_eq!(registry.iter().len(), 1);
}

#[test]
fn failed_compose_rolls_back_new_entries_and_tag_requests() {
    let game = registries::GAME_EVENT;
    let tag = game.parse_tag("pack:required").unwrap();
    let entry = game.parse_key("pack:added").unwrap();
    let mut events = RegistryEvents::GAME_EVENT.event_types();
    let added = entry.clone();
    events
        .compose()
        .listen(ListenerOrder::Priority(0), move |event| {
            event.get_or_create_tag(tag.clone())?;
            event.registry().register(added.clone(), |builder| {
                builder.set_range(4)?;
                Ok(())
            })
        });
    events.compose().listen(ListenerOrder::Priority(1), |_| {
        Err(RegistryError::InvalidField("listener"))
    });
    let mut registry = Registry::new(game);
    let mut tags = TagStore::new();
    assert_eq!(
        events.run_compose(&mut registry, &mut tags),
        Err(RegistryError::InvalidField("listener"))
    );
    assert!(!registry.is_composed());
    assert!(registry.get_typed(&entry).unwrap().is_none());
    registry.freeze(&mut tags).unwrap();
}

#[test]
fn data_builders_validate_required_fields_defaults_and_bounds() {
    assert!(matches!(
        DamageTypeRegistryEntry::builder().build(),
        Err(RegistryError::MissingField("message_id"))
    ));
    let mut damage = DamageTypeRegistryEntry::builder();
    damage
        .set_message_id("test".into())
        .set_exhaustion(0.1)
        .set_damage_scaling(DamageScaling::Never);
    assert_eq!(*damage.build().unwrap().damage_effect(), DamageEffect::Hurt);

    let mut painting = PaintingVariantRegistryEntry::builder();
    assert!(painting.set_width(17).is_err());
    assert!(painting.set_height(0).is_err());
    painting
        .set_width(1)
        .unwrap()
        .set_height(16)
        .unwrap()
        .set_asset_id(key("pack:painting"));
    assert_eq!(painting.build().unwrap().title(), &None);

    let mut enchantment = EnchantmentRegistryEntry::builder();
    assert!(enchantment.set_weight(1025).is_err());
    assert!(enchantment.set_max_level(256).is_err());
    assert!(enchantment.set_anvil_cost(-1).is_err());
    enchantment
        .set_description("spell".into())
        .set_supported_items(RegistryKeySet::new(registries::ITEM, []))
        .unwrap();
    enchantment
        .set_weight(1024)
        .unwrap()
        .set_max_level(255)
        .unwrap()
        .set_anvil_cost(0)
        .unwrap();
    enchantment
        .set_minimum_cost(EnchantmentCost::of(1, 2))
        .set_maximum_cost(EnchantmentCost::of(3, 4))
        .set_active_slots(vec![EquipmentSlotGroup::MainHand]);
    assert_eq!(
        enchantment.build().unwrap().exclusive_with().is_empty(),
        Ok(true)
    );

    let mut instrument = InstrumentRegistryEntry::builder();
    assert!(instrument.set_duration(-0.0).is_err());
    assert!(instrument.set_range(f32::INFINITY).is_err());
    assert!(instrument.set_range(f32::NAN).is_err());
    instrument
        .set_inline_sound_event(None, |factory| {
            factory.empty()?.set_location(key("pack:music"));
            Ok(())
        })
        .unwrap()
        .set_duration(0.0)
        .unwrap()
        .set_range(1.0)
        .unwrap()
        .set_description("music".into());
    assert_eq!(*instrument.build().unwrap().durability_damage(), 0);
    assert!(
        JukeboxSongRegistryEntry::builder()
            .set_comparator_output(16)
            .is_err()
    );

    let texture: ClientTextureAsset = "pack:entity/variant".parse().unwrap();
    assert_eq!(
        texture.texture_path,
        key("pack:textures/entity/variant.png")
    );
    let mut cow = CowVariantRegistryEntry::builder();
    cow.set_client_texture_asset(texture.clone())
        .set_baby_client_texture_asset(texture)
        .set_model(CowModel::Warm);
    assert_eq!(*cow.build().unwrap().model(), CowModel::Warm);

    assert!(ExplosionSettings::of(0, false, 0).is_err());
    assert!(ContactDamage::of(keys::damage_type::GENERIC, -1.0, true).is_err());
    let mut timeline = TimelineRegistryEntry::builder();
    assert!(timeline.set_period_ticks(0).is_err());
    timeline
        .set_clock(keys::world_clock::OVERWORLD)
        .unwrap()
        .set_period_ticks(12)
        .unwrap();
    timeline.add_time_marker(key("pack:noon"), 5, true).unwrap();
    timeline
        .add_time_marker(key("pack:noon"), 6, false)
        .unwrap();
    timeline.clear_period_ticks();
    let timeline = timeline.build().unwrap();
    assert_eq!(timeline.period_ticks(), &None);
    assert_eq!(timeline.time_markers()[&key("pack:noon")].ticks(), 6);
}

#[test]
fn dialog_types_inputs_and_inline_value_sets_apply_paper_defaults() {
    assert!(
        DialogBase::builder("hello".into())
            .after_action(DialogAfterAction::None)
            .build()
            .is_err()
    );
    assert!(ActionButton::builder("yes".into()).width(1025).is_err());
    assert!(MultiActionType::builder(vec![]).is_err());
    assert!(TextDialogInput::builder("💡", "label".into()).is_err());
    assert!(
        TextDialogInput::builder("é_2", "label".into())
            .unwrap()
            .max_length(1)
            .unwrap()
            .initial("💡".into())
            .build()
            .is_err()
    );
    assert!(MultilineOptions::new(None, Some(513)).is_err());
    assert!(
        NumberRangeDialogInput::builder("control", "value".into(), 0.0, 1.0)
            .unwrap()
            .initial(Some(2.0))
            .is_err()
    );
    let option = OptionEntry {
        id: "a".into(),
        display: None,
        initial: true,
    };
    assert!(
        SingleOptionDialogInput::builder("choice", "choose".into(), vec![option.clone(), option])
            .is_err()
    );
    let base = DialogBase::builder("hello".into()).build().unwrap();
    assert!(base.pause());
    let mut builder = DialogRegistryEntry::builder();
    let mut dialogs = builder.registry_value_set();
    dialogs
        .add(|factory| {
            factory
                .empty()?
                .set_base(base.clone())
                .set_type(DialogType::notice(None));
            Ok(())
        })
        .unwrap();
    let list = DialogListType::builder(dialogs.build()).unwrap().build();
    assert_eq!(list.columns(), 2);
    assert_eq!(list.dialogs().size(), Ok(1));
    builder
        .set_base(base)
        .set_type(DialogType::DialogList(list));
    assert!(builder.build().is_ok());
}

// Fingerprints of the ordered Java field-name/identifier pairs at Paper 1f0289c0.
// Keeping the expected data compact lets each test check the entire catalog.
fn fingerprint(pairs: impl IntoIterator<Item = (impl AsRef<str>, String)>) -> u64 {
    pairs
        .into_iter()
        .fold(0xcbf29ce484222325_u64, |hash, (name, id)| {
            name.as_ref()
                .bytes()
                .chain([0])
                .chain(id.bytes())
                .chain(*b"\n")
                .fold(hash, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
                })
        })
}

#[test]
fn catalogs_match_pinned_paper_constants() {
    assert_eq!(registries::ALL.len(), 46);
    assert_eq!(
        fingerprint(
            registries::ALL
                .iter()
                .map(|(name, id)| (name, id.to_string()))
        ),
        0x5e8211b0b70d4eae
    );

    macro_rules! check {
        ($catalog:path, $registry:ident, $count:literal, $hash:literal) => {{
            use $catalog as catalog;
            assert_eq!(catalog::ALL.len(), $count, stringify!($catalog));
            for (_, key) in catalog::ALL {
                assert_eq!(key.registry_key(), &registries::$registry);
                let reparsed = key.key().to_string().parse::<Key>().unwrap();
                assert_eq!(key.key(), &reparsed);
            }
            assert_eq!(
                fingerprint(
                    catalog::ALL
                        .iter()
                        .map(|(name, key)| (name, key.key().to_string()))
                ),
                $hash,
                stringify!($catalog)
            );
        }};
    }

    check!(keys::attribute, ATTRIBUTE, 40, 0xb26654b08c6d93e3);
    check!(keys::banner_pattern, BANNER_PATTERN, 43, 0x808a2447c01a343c);
    check!(keys::biome, BIOME, 67, 0xde472cbb63140ed2);
    check!(keys::block_type, BLOCK, 1286, 0x7ef34ec3d56d2823);
    check!(
        keys::cat_sound_variant,
        CAT_SOUND_VARIANT,
        2,
        0x9f121623854c4345
    );
    check!(keys::cat_variant, CAT_VARIANT, 11, 0x10f5ba5c7b48b494);
    check!(
        keys::chicken_sound_variant,
        CHICKEN_SOUND_VARIANT,
        2,
        0x30be84fae686329d
    );
    check!(
        keys::chicken_variant,
        CHICKEN_VARIANT,
        3,
        0x280c1834795f9566
    );
    check!(
        keys::cow_sound_variant,
        COW_SOUND_VARIANT,
        2,
        0x508467e49a780781
    );
    check!(keys::cow_variant, COW_VARIANT, 3, 0x280c1834795f9566);
    check!(keys::damage_type, DAMAGE_TYPE, 51, 0x9338bb5d2b723b8a);
    check!(
        keys::data_component_type,
        DATA_COMPONENT_TYPE,
        122,
        0x5dcf4c82ad2a9529
    );
    check!(
        keys::decorated_pot_pattern,
        DECORATED_POT_PATTERN,
        23,
        0xd78fbaa380dab320
    );
    check!(keys::dialog, DIALOG, 3, 0x4a136d9963d22b7e);
    check!(keys::enchantment, ENCHANTMENT, 43, 0xc4c714ce12c052fc);
    check!(keys::fluid, FLUID, 5, 0x371a63a036a1c1c6);
    check!(keys::frog_variant, FROG_VARIANT, 3, 0x280c1834795f9566);
    check!(keys::game_event, GAME_EVENT, 61, 0x4ce5b875a88d3502);
    check!(keys::game_rule, GAME_RULE, 59, 0x1e7fe481317654f2);
    check!(keys::instrument, INSTRUMENT, 8, 0x4c49ddf403e5e30b);
    check!(keys::item_type, ITEM, 1658, 0x2affa83abaff5569);
    check!(keys::jukebox_song, JUKEBOX_SONG, 22, 0x37489fa5da67d542);
    check!(
        keys::map_decoration_type,
        MAP_DECORATION_TYPE,
        40,
        0xd31c973d80885e07
    );
    check!(keys::menu_type, MENU, 25, 0x1695784c9a234044);
    check!(keys::mob_effect, MOB_EFFECT, 40, 0xc19301ae161cb217);
    check!(
        keys::painting_variant,
        PAINTING_VARIANT,
        51,
        0xf3170600378b0dee
    );
    check!(
        keys::pig_sound_variant,
        PIG_SOUND_VARIANT,
        3,
        0xe4e94b2fadcbe60c
    );
    check!(keys::pig_variant, PIG_VARIANT, 3, 0x280c1834795f9566);
    check!(
        keys::poi_type,
        POINT_OF_INTEREST_TYPE,
        21,
        0x7b57d1ed139ffd3c
    );
    check!(keys::sound_event, SOUND_EVENT, 1991, 0x33772de24ba0e042);
    check!(keys::structure, STRUCTURE, 52, 0x6b9fdec83f9a5935);
    check!(keys::structure_type, STRUCTURE_TYPE, 16, 0xfe01deb42d150777);
    check!(
        keys::sulfur_cube_archetype,
        SULFUR_CUBE_ARCHETYPE,
        12,
        0x8ba2068d65348685
    );
    check!(keys::timeline, TIMELINE, 4, 0xe15b302ce429833f);
    check!(keys::trim_material, TRIM_MATERIAL, 11, 0x953ad17d724dadea);
    check!(keys::trim_pattern, TRIM_PATTERN, 18, 0xf0942bba66a551ab);
    check!(
        keys::villager_profession,
        VILLAGER_PROFESSION,
        15,
        0xf7cf8aa4ca470cee
    );
    check!(keys::villager_type, VILLAGER_TYPE, 7, 0x42b780d4acc31c0c);
    check!(
        keys::wolf_sound_variant,
        WOLF_SOUND_VARIANT,
        7,
        0x6daaeeae35e65cce
    );
    check!(keys::wolf_variant, WOLF_VARIANT, 9, 0xc811042b034d4c44);
    check!(keys::world_clock, WORLD_CLOCK, 2, 0xbdeeb79b31184729);
    check!(
        keys::zombie_nautilus_variant,
        ZOMBIE_NAUTILUS_VARIANT,
        2,
        0xdacceb24dd18d209
    );
    check!(
        keys::tags::banner_pattern,
        BANNER_PATTERN,
        11,
        0xb530a2a9f0ad3c14
    );
    check!(keys::tags::biome, BIOME, 86, 0x1004a345c8e397c7);
    check!(keys::tags::block_type, BLOCK, 300, 0x43db46e364d22609);
    check!(keys::tags::damage_type, DAMAGE_TYPE, 36, 0xe8dfaf352cbdc5b9);
    check!(keys::tags::dialog, DIALOG, 2, 0x03b7c85c48e30c1d);
    check!(keys::tags::enchantment, ENCHANTMENT, 29, 0x04c8d8b2fa512cf2);
    check!(keys::tags::entity_type, ENTITY_TYPE, 49, 0x0510affb26b3f016);
    check!(keys::tags::fluid, FLUID, 10, 0xc3b11884c0c8bea9);
    check!(keys::tags::game_event, GAME_EVENT, 5, 0xdcda7a887f22218a);
    check!(keys::tags::instrument, INSTRUMENT, 3, 0xee653e587c0ca334);
    check!(keys::tags::item_type, ITEM, 236, 0xab7c12b4de4548fd);
    check!(
        keys::tags::painting_variant,
        PAINTING_VARIANT,
        1,
        0x728a0bdfd89323fc
    );
    check!(
        keys::tags::poi_type,
        POINT_OF_INTEREST_TYPE,
        3,
        0x4c1c397327b6a956
    );
    check!(keys::tags::potion_type, POTION, 5, 0xd225fc91291374a4);
    check!(keys::tags::structure, STRUCTURE, 33, 0xe2d62d16807b68e4);
    check!(keys::tags::timeline, TIMELINE, 4, 0x4325068c357f2a33);
    check!(keys::entity_type, ENTITY_TYPE, 161, 0x3bb55be12819fd30);
    check!(keys::particle, PARTICLE_TYPE, 128, 0xb0625ada3fc54a31);
    check!(keys::potion, POTION, 46, 0x42f3e6a0b341c56b);
    check!(
        keys::memory_module_type,
        MEMORY_MODULE_TYPE,
        115,
        0xdd4277ce9fd28e3e
    );
}
