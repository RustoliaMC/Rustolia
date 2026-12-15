use super::super::*;

fn world(id: u128) -> WorldHandle {
    WorldHandle {
        id,
        key: NamespacedKey::minecraft("overworld").unwrap(),
    }
}

#[test]
fn color_channels_named_colors_and_serialization() {
    assert_eq!(Color::ORANGE.as_rgb(), 0xffa500);
    assert_eq!(Color::checked_argb(256, 0, 0, 0), None);
    assert_eq!(Color::checked_argb(0, -1, 0, 0), None);
    assert_eq!(Color::from_packed_rgb(1 << 24), None);
    assert_eq!(Color::from_packed_bgr(1 << 24), None);
    let color = Color::from_packed_argb(0x42123456);
    assert_eq!(color.as_rgb(), 0x123456);
    assert_eq!(color.as_bgr(), 0x563412);
    assert_eq!(
        Color::from_packed_bgr(0x563412).unwrap(),
        color.with_alpha(255)
    );
    assert_eq!(Color::deserialize(&color.serialize()), Some(color));
}

#[test]
fn color_mixing_matches_canvas_reference() {
    assert_eq!(Color::RED.mix_colors(&[Color::BLUE]).as_rgb(), 16_711_935);
    assert_eq!(
        Color::RED
            .mix_dyes(&[DyeColor::Blue, DyeColor::Cyan])
            .as_rgb(),
        12_681_146
    );
    assert_eq!(Color::BLACK.with_alpha(0).mix_colors(&[]), Color::BLACK);
    assert_eq!(
        Color::from_rgb(1, 0, 0).mix_colors(&[Color::from_rgb(0, 1, 0)]),
        Color::BLACK
    );
    for dye in DyeColor::ALL {
        assert_eq!(DyeColor::by_dye_data(dye.dye_data()), Some(dye));
        assert_eq!(DyeColor::by_wool_data(dye.wool_data()), Some(dye));
        assert_eq!(DyeColor::by_color(dye.color()), Some(dye));
        assert_eq!(DyeColor::by_firework_color(dye.firework_color()), Some(dye));
    }
}

#[test]
fn firework_builder_requires_a_primary_color() {
    assert!(
        FireworkEffect::builder()
            .fade_colors([Color::RED])
            .build()
            .is_none()
    );
    let effect = FireworkEffect::builder()
        .kind(FireworkType::Star)
        .flicker(true)
        .trail(true)
        .colors([Color::RED])
        .colors([Color::BLUE])
        .fade_colors([Color::WHITE])
        .build()
        .unwrap();
    assert_eq!(effect.colors(), &[Color::RED, Color::BLUE]);
    assert_eq!(effect.fade_colors, [Color::WHITE]);
    assert!(effect.flicker && effect.trail);
}

#[test]
fn note_tones_cover_every_pitch() {
    assert!(Note::new(-1).is_none());
    assert!(Note::new(25).is_none());
    assert_eq!(Note::flat(0, Tone::G).unwrap().id(), 0);
    assert_eq!(Note::sharp(1, Tone::E).unwrap().id(), 23);
    assert_eq!(Note::sharp(2, Tone::F).unwrap().id(), 24);
    assert!(Note::flat(2, Tone::G).is_none());
    assert!(Note::sharp(2, Tone::B).is_none());
    assert!(Note::new(24).unwrap().sharped().is_none());
    assert!(Note::new(0).unwrap().flattened().is_none());
    assert_eq!(Note::new(0).unwrap().pitch(), 0.5);
    assert_eq!(Note::new(12).unwrap().pitch(), 1.0);
    assert_eq!(Note::new(24).unwrap().pitch(), 2.0);
    for id in 0..=24 {
        let note = Note::new(id).unwrap();
        assert_eq!(
            Note::from_tone(note.octave().into(), note.tone(), note.is_sharped()),
            Some(note)
        );
    }
}

#[test]
fn keys_follow_canvas_adventure_validation() {
    assert_eq!(
        NamespacedKey::from_string(":", None).unwrap().to_string(),
        "minecraft:"
    );
    assert_eq!(
        NamespacedKey::from_string("test:", None)
            .unwrap()
            .to_string(),
        "test:"
    );
    assert_eq!(
        NamespacedKey::from_string(":path/x", Some("plugin"))
            .unwrap()
            .to_string(),
        "plugin:path/x"
    );
    assert_eq!(NamespacedKey::new("", "").unwrap().to_string(), ":");
    assert_eq!(
        NamespacedKey::plugin("plugin", "Foo").unwrap().value(),
        "foo"
    );
    for key in ["", "abc:UP", "abc:x:y", "a/b:c", "un:space here", "é:a"] {
        assert!(NamespacedKey::from_string(key, None).is_none(), "{key}");
    }
    assert!(NamespacedKey::new("a", "x".repeat(32_765)).is_ok());
    assert_eq!(
        NamespacedKey::new("a", "x".repeat(32_766)),
        Err(InvalidKey::TooLong)
    );
}

#[test]
fn location_direction_and_block_conversion_match_canvas() {
    let mut location = Location::new(
        Some(world(1)),
        util::Vector::new(-0.1, 0.1, -16.1),
        0.0,
        0.0,
    );
    location.set_direction(util::Vector::new(1.0, 2.0, -1.0));
    assert_eq!(location.yaw, 225.0);
    assert_eq!(location.pitch, -54.735_61);
    let direction = location.direction();
    assert!((direction.x - 0.4082482839677535).abs() < 1e-14);
    assert!((direction.y - 0.8164965874238355).abs() < 1e-14);
    assert!((direction.z + 0.4082482839677536).abs() < 1e-14);
    assert_eq!(location.block_coordinates(), [-1, 0, -17]);
    assert_eq!(location.chunk_coordinates(), [-1, -2]);
    let block = location.to_block_location();
    assert_eq!(block.position, util::Vector::new(-1.0, 0.0, -17.0));
    assert_eq!((block.yaw, block.pitch), (location.yaw, location.pitch));

    location.set_direction(util::Vector::new(0.0, 1.0, -0.0));
    assert_eq!((location.yaw, location.pitch), (225.0, -90.0));
    location.set_direction(util::Vector::ZERO);
    assert_eq!((location.yaw, location.pitch), (225.0, 90.0));
    assert_eq!(Location::normalize_yaw(540.0), -180.0);
    assert_eq!(Location::normalize_pitch(-100.0), -90.0);
    assert_eq!(
        Location::deserialize_coordinates(Some(world(1)), &location.serialize_coordinates()),
        location
    );
}

#[test]
fn location_rejects_missing_and_distinct_worlds() {
    let first = Location::new(Some(world(1)), util::Vector::ZERO, 0.0, 0.0);
    let mut other = Location::new(Some(world(2)), util::Vector::new(3.0, 4.0, 0.0), 0.0, 0.0);
    assert_eq!(
        first.distance_squared(&other),
        Err(LocationError::DifferentWorld)
    );
    other.world = None;
    assert_eq!(
        first.distance_squared(&other),
        Err(LocationError::MissingWorld)
    );
    other.world = first.world.clone();
    assert_eq!(first.distance(&other), Ok(5.0));
}

#[test]
fn root_catalog_identifiers_and_registries() {
    for material in Material::ALL {
        assert_eq!(Material::by_name(material.name()), Some(*material));
    }
    for sound in Sound::ALL {
        assert_eq!(sound.key().value(), sound.key_value());
    }
    assert_eq!(
        Material::match_material("minecraft:oak planks", false),
        Some(Material::OAK_PLANKS)
    );
    assert_eq!(
        Fluid::FLOWING_LAVA.key().to_string(),
        "minecraft:flowing_lava"
    );
    assert_eq!(GameMode::by_value(0), Some(GameMode::SURVIVAL));
    assert_eq!(Difficulty::by_data(3), Some(Difficulty::HARD));
    assert_eq!(Axis::by_name("Z"), Some(Axis::Z));
    assert_eq!(Particle::DUST.data_type(), Some("DustOptions"));
    assert_eq!(Effect::ANVIL_BREAK.kind(), EffectType::Sound);
    assert_eq!(
        Instrument::PIANO.sound(),
        Some(Sound::BLOCK_NOTE_BLOCK_HARP)
    );
    assert_eq!(
        GameRules::ADVANCE_TIME.validated_key().unwrap().value(),
        "advance_time"
    );
    assert_eq!(Statistic::MINE_BLOCK.kind(), StatisticType::Block);
    assert_eq!(WorldType::by_world_name("default"), Some(WorldType::NORMAL));
    assert_eq!(StructureType::NETHER_FORTRESS.key().value(), "fortress");
    assert_eq!(TagKeys::ACACIA_LOGS.registry, "blocks");

    let mut registry = Registry::default();
    registry.insert(Fluid::LAVA);
    assert_eq!(registry.match_name("LAVA"), Some(&Fluid::LAVA));
    assert_eq!(registry.get(&Fluid::WATER.key()), None);
    let hot = NamespacedKey::minecraft("hot").unwrap();
    registry.set_tag(hot.clone(), [Fluid::LAVA.key(), Fluid::FLOWING_LAVA.key()]);
    assert_eq!(
        registry.tag_values(&hot).unwrap().collect::<Vec<_>>(),
        [&Fluid::LAVA]
    );
    assert_eq!(MusicInstrument::SING_GOAT_HORN.duration(), 7.0);
    assert_eq!(MusicInstrument::SING_GOAT_HORN.range(), 256.0);
    assert_eq!(
        MusicInstrument::SING_GOAT_HORN.sound(),
        Sound::ITEM_GOAT_HORN_SOUND_1
    );

    let tag = Tag::new(
        NamespacedKey::minecraft("acacia_logs").unwrap(),
        [Material::ACACIA_LOG],
    );
    assert!(tag.is_tagged(&Material::ACACIA_LOG));
    assert!(!tag.is_tagged(&Material::OAK_LOG));
}

#[test]
fn root_legacy_values_and_metadata() {
    assert_eq!(CoalType::by_data(1), Some(CoalType::CHARCOAL));
    assert_eq!(CropState::by_data(7), Some(CropState::RIPE));
    assert_eq!(GrassSpecies::by_data(2), Some(GrassSpecies::FERN_LIKE));
    assert_eq!(NetherWartsState::by_data(3), Some(NetherWartsState::RIPE));
    assert_eq!(SandstoneType::by_data(1), Some(SandstoneType::GLYPHED));
    assert_eq!(TreeSpecies::by_data(5), Some(TreeSpecies::DARK_OAK));
    assert_eq!(SkullType::by_name("PIGLIN"), Some(SkullType::PIGLIN));
    assert_eq!(
        HeightMap::by_name("WORLD_SURFACE"),
        Some(HeightMap::WORLD_SURFACE)
    );
    assert_eq!(
        FluidCollisionMode::by_name("SOURCE_ONLY"),
        Some(FluidCollisionMode::SOURCE_ONLY)
    );
    assert_eq!(
        MusicInstrument::ADMIRE_GOAT_HORN.translation_key(),
        "instrument.minecraft.admire_goat_horn"
    );
    assert_eq!(WarningState::value(Some("YeS")), WarningState::On);
    assert!(!WarningState::Default.print_for(Some(&Warning::default()), false));
    assert!(WarningState::Off.print_for(None, true));
    assert_eq!(UndefinedNullability::default().0, "");
    assert_eq!(
        MinecraftExperimental(ExperimentalFeature::TradeRebalance).0,
        ExperimentalFeature::TradeRebalance
    );
    let flag = FeatureFlagImpl(NamespacedKey::minecraft("vanilla").unwrap());
    let contract: &dyn FeatureFlag = &flag;
    assert_eq!(contract.key(), flag.0);
}

#[test]
fn world_creation_and_signed_chunk_keys() {
    let main = WorldCreator::from_name("world", "world").unwrap();
    assert_eq!(main.key.value(), "overworld");
    assert_eq!(
        WorldCreator::from_name("world_nether", "world")
            .unwrap()
            .key
            .value(),
        "the_nether"
    );
    assert_eq!(
        WorldCreator::from_name("Other World", "world")
            .unwrap()
            .key
            .value(),
        "other_world"
    );
    let creator = WorldCreator::of_key(NamespacedKey::new("project", "moon").unwrap());
    assert_eq!(creator.name, "project_moon");
    assert!(creator.generate_structures);
    assert!(
        creator
            .forced_spawn(util::Vector::ZERO, 20.0, 30.0)
            .clear_forced_spawn()
            .forced_spawn
            .is_none()
    );
    assert_eq!(
        chunk_coordinates(chunk_key(i32::MIN, -123)),
        [i32::MIN, -123]
    );
}

#[test]
fn world_border_validates_bounds_and_interpolates_game_ticks() {
    let handle = world(1);
    let mut border = WorldBorderState::new(Some(handle.clone()));
    assert_eq!(border.size(), 59_999_968.0);
    assert_eq!(border.warning_time_ticks(), 300);
    assert_eq!(border.set_size(0.0), Err(BorderError::Size));
    assert_eq!(border.set_center(f64::NAN, 0.0), Err(BorderError::Center));
    border.set_size(10.0).unwrap();
    border.change_size(30.0, 10).unwrap();
    border.advance_to(5);
    assert_eq!(border.size(), 20.0);
    border.change_size(10.0, 5).unwrap();
    border.advance_to(10);
    assert_eq!(border.size(), 10.0);
    let location = |world, x| Location::new(Some(world), util::Vector::new(x, 0.0, 0.0), 0.0, 0.0);
    assert!(border.is_inside(&location(handle.clone(), -5.0)));
    assert!(!border.is_inside(&location(handle, 5.0)));
    assert!(!border.is_inside(&location(world(2), 0.0)));
}

#[test]
fn world_creator_requires_legacy_name_and_key_to_agree() {
    assert!(matches!(
        WorldCreator::of_name_and_key(
            "world",
            NamespacedKey::minecraft("custom").unwrap(),
            "world"
        ),
        Err(WorldCreatorError::IdentityMismatch)
    ));
    let mut destination = WorldCreator::from_name("world", "world").unwrap();
    let mut source = WorldCreator::from_name("custom", "world").unwrap();
    source.seed = 42;
    source.generate_structures = false;
    source.generator_settings = "flat".to_owned();
    destination.copy_options(&source);
    assert_eq!(destination.key.value(), "overworld");
    assert_eq!(destination.seed, 42);
    assert_eq!(destination.generator_settings, "flat");
    assert!(!destination.generate_structures);
}
