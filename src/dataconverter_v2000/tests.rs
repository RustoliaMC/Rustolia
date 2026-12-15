use super::{
    ConversionError, MapTag, Tag, Version, VersionRegistry,
    ir::{Fields, map},
    registry::DataTypeId::{self, *},
};

fn upgrade(kind: DataTypeId, root: MapTag, from: i32, to: i32) -> MapTag {
    match VersionRegistry::new()
        .update(kind, root.into(), from, to)
        .unwrap()
    {
        Tag::Compound(output) => output,
        other => panic!("expected compound, got {other:?}"),
    }
}

fn list(values: impl IntoIterator<Item = Tag>) -> Tag {
    Tag::List(values.into_iter().collect())
}

#[test]
fn canvas_version_steps() {
    // Inventory entries cross-checked with MCVersions and MCTypeRegistry.
    let majors = [
        2100, 2202, 2209, 2211, 2218, 2501, 2502, 2503, 2505, 2508, 2509, 2511, 2514, 2516, 2518,
        2519, 2522, 2523, 2527, 2528, 2529, 2531, 2533, 2535, 2537, 2538, 2550, 2551, 2552, 2553,
        2556, 2558, 2568, 2671, 2679, 2680, 2684, 2686, 2688, 2690, 2691, 2693, 2696, 2700, 2701,
        2702, 2707, 2710, 2717, 2825, 2831, 2832, 2833, 2838, 2841, 2842, 2843, 2846, 2852, 2967,
        2970, 3077, 3078, 3081, 3082, 3083, 3084, 3086, 3087, 3088, 3090, 3093, 3094, 3097, 3108,
        3201, 3202, 3203, 3204, 3209, 3214, 3319, 3322, 3325, 3326, 3327, 3328, 3438, 3439, 3440,
        3441, 3447, 3448, 3450, 3451, 3459,
    ];
    let registry = VersionRegistry::new();
    let expected = majors.map(|major| Version::new(major, 0));
    assert_eq!(expected.len(), 96);
    assert_eq!(registry.versions(), expected);

    let active: std::collections::BTreeSet<_> = registry
        .converters
        .iter()
        .map(|r| r.version)
        .chain(registry.walkers.iter().map(|r| r.version))
        .collect();
    for version in active.iter() {
        assert!(registry.versions().contains(version), "{version:?}");
    }
    let empty: Vec<_> = expected
        .iter()
        .filter(|version| !active.contains(version))
        .map(|version| version.major)
        .collect();
    assert_eq!(
        empty,
        [2502, 2519, 2522, 2568, 2671, 2686, 3203, 3326, 3328]
    );
}

#[test]
fn subversion_range_excludes_the_source_and_includes_the_target() {
    let registry = VersionRegistry::new();
    let mut value = Tag::from("minecraft:grimstone");
    registry
        .convert(
            BlockName,
            &mut value,
            Version::end(2695),
            Version::new(2696, 0),
        )
        .unwrap();
    assert_eq!(value, "minecraft:deepslate".into());
    let mut value = Tag::from("minecraft:grimstone");
    registry
        .convert(
            BlockName,
            &mut value,
            Version::new(2696, 0),
            Version::end(2696),
        )
        .unwrap();
    assert_eq!(value, "minecraft:grimstone".into());
}

#[test]
fn furnace_recipes_skip_slot_zero_and_walk_the_new_keys() {
    let input = map([
        ("id", "minecraft:furnace".into()),
        ("RecipesUsedSize", Tag::Int(3)),
        ("RecipeLocation0", "minecraft:ignored".into()),
        ("RecipeAmount0", Tag::Int(1)),
        ("RecipeLocation1", "minecraft:sugar".into()),
        ("RecipeAmount1", Tag::Int(2)),
    ]);
    assert_eq!(
        upgrade(TileEntity, input, 2099, 2501),
        map([
            ("id", "minecraft:furnace".into()),
            (
                "RecipesUsed",
                map([("minecraft:sugar_from_sugar_cane", Tag::Int(2))]).into()
            ),
        ])
    );
}

#[test]
fn walls_and_jigsaw_use_the_exact_property_names() {
    let input = map([
        ("Name", "minecraft:cobblestone_wall".into()),
        (
            "Properties",
            map([
                ("north", "true".into()),
                ("south", "false".into()),
                ("up", "true".into()),
            ])
            .into(),
        ),
    ]);
    assert_eq!(
        upgrade(BlockState, input, 2499, 2503),
        map([
            ("Name", "minecraft:cobblestone_wall".into()),
            (
                "Properties",
                map([
                    ("north", "low".into()),
                    ("south", "none".into()),
                    ("up", "true".into())
                ])
                .into()
            ),
        ])
    );
    let input = map([
        ("id", "minecraft:jigsaw".into()),
        ("attachement_type", "minecraft:street".into()),
        ("target_pool", "minecraft:village".into()),
    ]);
    assert_eq!(
        upgrade(TileEntity, input, 2517, 2518),
        map([
            ("id", "minecraft:jigsaw".into()),
            ("name", "minecraft:street".into()),
            ("target", "minecraft:street".into()),
            ("pool", "minecraft:village".into()),
        ])
    );
    let input = map([
        ("Name", "minecraft:jigsaw".into()),
        ("Properties", map([("facing", "up".into())]).into()),
    ]);
    let output = upgrade(BlockState, input, 2517, 2518);
    assert_eq!(
        output.map("Properties"),
        Some(&map([("orientation", "up_north".into())]))
    );
}

#[test]
fn projectile_owner_and_entity_uuid_preserve_all_128_bits() {
    let input = map([
        ("id", "minecraft:arrow".into()),
        ("OwnerUUIDMost", Tag::Long(0x1_0000_0002)),
        ("OwnerUUIDLeast", Tag::Long(-3)),
        ("UUIDMost", Tag::Long(-2)),
        ("UUIDLeast", Tag::Long(0)),
    ]);
    assert_eq!(
        upgrade(Entity, input, 2510, 2514),
        map([
            ("id", "minecraft:arrow".into()),
            ("Owner", Tag::IntArray(vec![1, 2, -1, -3])),
            ("UUID", Tag::IntArray(vec![-1, -2, 0, 0])),
        ])
    );
    let input = map([
        ("id", "minecraft:wolf".into()),
        ("OwnerUUID", "01234567-89ab-cdef-fedc-ba9876543210".into()),
    ]);
    let output = upgrade(Entity, input, 2513, 2514);
    assert_eq!(
        output.get("Owner"),
        Some(&Tag::IntArray(vec![
            0x01234567,
            0x89abcdef_u32 as i32,
            0xfedcba98_u32 as i32,
            0x76543210
        ]))
    );
}

#[test]
fn gossip_uuid_is_reached_through_the_separate_entity_chunk() {
    let input = map([(
        "Entities",
        list([map([
            ("id", "minecraft:villager".into()),
            (
                "Gossips",
                list([map([("TargetMost", Tag::Long(1)), ("TargetLeast", Tag::Long(1))]).into()]),
            ),
        ])
        .into()]),
    )]);
    assert_eq!(
        upgrade(EntityChunk, input, 2515, 2717),
        map([(
            "Entities",
            list([map([
                ("id", "minecraft:villager".into()),
                (
                    "Gossips",
                    list([map([("Target", Tag::IntArray(vec![0, 1, 0, 1]))]).into()])
                ),
            ])
            .into()])
        )])
    );
}

#[test]
fn pre_118_chunk_crosses_biome_palette_and_level_flattening() {
    let bedrock = map([("Name", "minecraft:bedrock".into())]);
    let mut biomes = vec![3; 1024];
    biomes[1] = 47;
    let root = map([
        ("DataVersion", Tag::Int(2730)),
        ("xPos", Tag::Int(9)),
        (
            "__context",
            map([
                ("dimension", "minecraft:overworld".into()),
                ("generator", "minecraft:noise".into()),
            ])
            .into(),
        ),
        (
            "Level",
            map([
                ("xPos", Tag::Int(0)),
                ("zPos", Tag::Int(-1)),
                ("Status", "full".into()),
                ("Biomes", Tag::IntArray(biomes)),
                (
                    "Sections",
                    list([map([
                        ("Y", Tag::Byte(0)),
                        ("Palette", list([bedrock.clone().into()])),
                        ("BlockStates", Tag::LongArray(vec![0; 256])),
                    ])
                    .into()]),
                ),
                (
                    "TileTicks",
                    list([map([
                        ("i", "minecraft:stone".into()),
                        ("x", Tag::Int(16)),
                        ("y", Tag::Int(2)),
                        ("z", Tag::Int(-16)),
                    ])
                    .into()]),
                ),
                ("TileEntities", list([])),
            ])
            .into(),
        ),
    ]);
    let output = upgrade(Chunk, root, 2730, 3459);
    assert!(!output.contains_key("Level"));
    assert!(!output.contains_key("Biomes"));
    assert!(!output.contains_key("isLightOn"));
    assert_eq!(output.get("DataVersion"), Some(&Tag::Int(2730)));
    assert_eq!(output.get("xPos"), Some(&Tag::Int(0)));
    assert_eq!(output.get("yPos"), Some(&Tag::Byte(-4)));
    assert_eq!(output.str("Status"), Some("minecraft:empty"));
    assert_eq!(
        output.get("blending_data"),
        Some(&map([("min_section", Tag::Int(0)), ("max_section", Tag::Int(16))]).into())
    );
    assert_eq!(
        output
            .map("below_zero_retrogen")
            .and_then(|data| data.str("target_status")),
        Some("minecraft:spawn")
    );
    let sections = output.list("sections").unwrap();
    assert_eq!(sections.len(), 24);
    let section = sections[0].as_map().unwrap();
    assert_eq!(
        section.map("block_states"),
        Some(&map([("palette", list([bedrock.into()]))]))
    );
    assert_eq!(
        section.map("biomes"),
        Some(&map([
            (
                "palette",
                list([
                    "minecraft:windswept_hills".into(),
                    "minecraft:warm_ocean".into()
                ])
            ),
            ("data", Tag::LongArray(vec![2])),
        ]))
    );
    let lower = sections[1].as_map().unwrap();
    assert_eq!(lower.get("Y"), Some(&Tag::Byte(-4)));
    assert_eq!(
        lower.map("biomes").and_then(|data| data.get("data")),
        Some(&Tag::LongArray(vec![0x0002_0002_0002_0002]))
    );
    assert_eq!(
        output
            .map("UpgradeData")
            .and_then(|data| data.list("neighbor_block_ticks")),
        output.list("block_ticks")
    );
}

#[test]
fn queued_ticks_decode_local_coordinates_and_palette_fluids() {
    let water = map([
        ("Name", "minecraft:water".into()),
        ("Properties", map([("level", "0".into())]).into()),
    ]);
    let root = map([(
        "Level",
        map([
            ("xPos", Tag::Int(-2)),
            ("zPos", Tag::Int(3)),
            (
                "Sections",
                list([map([
                    ("Y", Tag::Byte(-4)),
                    ("biomes", MapTag::new().into()),
                    (
                        "block_states",
                        map([("palette", list([water.into()]))]).into(),
                    ),
                ])
                .into()]),
            ),
            ("LiquidsToBeTicked", list([list([Tag::Short(0x321)])])),
        ])
        .into(),
    )]);
    let output = upgrade(Chunk, root, 2840, 2842);
    assert_eq!(
        output.get("fluid_ticks"),
        Some(&list([map([
            ("i", "minecraft:water".into()),
            ("x", Tag::Int(-31)),
            ("y", Tag::Int(-61)),
            ("z", Tag::Int(50)),
            ("t", Tag::Int(0)),
            ("p", Tag::Int(0)),
        ])
        .into()]))
    );
}

#[test]
fn worldgen_height_updates_biome_source_and_flat_layers() {
    let normal = upgrade(
        WorldGenSettings,
        map([
            ("RandomSeed", Tag::Long(42)),
            ("generatorName", "largebiomes".into()),
            ("MapFeatures", Tag::Byte(0)),
        ]),
        2549,
        2852,
    );
    assert_eq!(normal.get("seed"), Some(&Tag::Long(42)));
    assert_eq!(normal.get("generate_features"), Some(&Tag::Byte(0)));
    assert_eq!(normal.map("dimensions").unwrap().len(), 3);
    let overworld = normal
        .map("dimensions")
        .unwrap()
        .map("minecraft:overworld")
        .unwrap();
    let generator = overworld.map("generator").unwrap();
    assert_eq!(generator.str("settings"), Some("minecraft:large_biomes"));
    assert_eq!(
        generator.map("biome_source"),
        Some(&map([
            ("type", "minecraft:multi_noise".into()),
            ("preset", "minecraft:overworld".into())
        ]))
    );

    let flat = upgrade(
        WorldGenSettings,
        map([
            ("generatorName", "flat".into()),
            (
                "generatorOptions",
                map([("biome", "minecraft:mountains".into())]).into(),
            ),
        ]),
        2549,
        2852,
    );
    let settings = flat
        .map("dimensions")
        .unwrap()
        .map("minecraft:overworld")
        .unwrap()
        .map("generator")
        .unwrap()
        .map("settings")
        .unwrap();
    assert_eq!(settings.str("biome"), Some("minecraft:windswept_hills"));
    assert_eq!(
        settings.list("layers").unwrap()[0],
        map([("height", Tag::Int(64)), ("block", "minecraft:air".into())]).into()
    );
}

#[test]
fn warden_game_event_and_cat_variant_are_renamed() {
    let event = map([
        (
            "listener",
            map([("event", map([("game_event", "ring_bell".into())]).into())]).into(),
        ),
        ("id", "minecraft:warden".into()),
    ]);
    assert_eq!(
        upgrade(Entity, event, 3080, 3084),
        map([
            ("id", "minecraft:warden".into()),
            (
                "listener",
                map([(
                    "event",
                    map([("game_event", "minecraft:block_change".into())]).into()
                )])
                .into()
            ),
        ])
    );
    assert_eq!(
        upgrade(
            Entity,
            map([("id", "minecraft:cat".into()), ("CatType", Tag::Int(4))]),
            3085,
            3097
        ),
        map([
            ("id", "minecraft:cat".into()),
            ("CatType", Tag::Int(4)),
            ("variant", "minecraft:british_shorthair".into()),
        ])
    );
}

#[test]
fn sign_migration_copies_four_lines_to_each_face() {
    let mut input = map([
        ("id", "minecraft:hanging_sign".into()),
        ("Text1", r#"{"text":"front"}"#.into()),
        ("Text3", r#"{"text":"third"}"#.into()),
        ("FilteredText0", r#"{"text":"zero"}"#.into()),
        ("FilteredText1", r#"{"text":"filtered"}"#.into()),
        ("FilteredText4", r#"{"text":"four"}"#.into()),
        ("Color", "blue".into()),
        ("GlowingText", Tag::Byte(1)),
    ]);
    let output = upgrade(TileEntity, input.clone(), 3438, 3459);
    const EMPTY: &str = r#"{"text":""}"#;
    input.put(
        "front_text",
        map([
            ("_filtered_correct", Tag::Byte(1)),
            ("color", "blue".into()),
            ("has_glowing_text", Tag::Byte(1)),
            (
                "messages",
                list([
                    r#"{"text":"front"}"#.into(),
                    EMPTY.into(),
                    r#"{"text":"third"}"#.into(),
                    EMPTY.into(),
                ]),
            ),
            (
                "filtered_messages",
                list([
                    r#"{"text":"zero"}"#.into(),
                    r#"{"text":"filtered"}"#.into(),
                    r#"{"text":"third"}"#.into(),
                    EMPTY.into(),
                ]),
            ),
        ]),
    );
    input.put(
        "back_text",
        map([
            ("color", "black".into()),
            ("has_glowing_text", Tag::Byte(0)),
            (
                "messages",
                list([EMPTY.into(), EMPTY.into(), EMPTY.into(), EMPTY.into()]),
            ),
        ]),
    );
    input.put("is_waxed", Tag::Byte(0));
    assert_eq!(output, input);
}

#[test]
fn decorated_pot_walks_item_names_in_the_new_sherds_key() {
    let input = map([
        ("id", "minecraft:decorated_pot".into()),
        (
            "shards",
            list([
                "minecraft:pottery_shard_arms_up".into(),
                "minecraft:prize_pottery_shard".into(),
            ]),
        ),
        (
            "item",
            map([
                ("id", "minecraft:angler_pottery_shard".into()),
                ("Count", Tag::Byte(1)),
            ])
            .into(),
        ),
    ]);
    assert_eq!(
        upgrade(TileEntity, input, 3327, 3459),
        map([
            ("id", "minecraft:decorated_pot".into()),
            (
                "sherds",
                list([
                    "minecraft:arms_up_pottery_sherd".into(),
                    "minecraft:prize_pottery_sherd".into()
                ])
            ),
            (
                "item",
                map([
                    ("id", "minecraft:angler_pottery_sherd".into()),
                    ("Count", Tag::Byte(1))
                ])
                .into()
            ),
        ])
    );
}

#[test]
fn malformed_tags_are_bounded_and_custom_worlds_return_an_error() {
    let registry = VersionRegistry::new();
    for rule in &registry.converters {
        let empty = MapTag::new();
        let mut wrong = map([
            ("Level", "string".into()),
            ("dimensions", Tag::List(Vec::new())),
        ]);
        if let Some(id) = rule.id {
            wrong.put("id", id);
        }
        for mut input in [Tag::Int(-1), empty.into(), wrong.into()] {
            (rule.apply)(&mut input).unwrap();
        }
    }
    let root = map([(
        "Level",
        map([
            ("Sections", list([Tag::Int(0)])),
            (
                "CarvingMasks",
                map([("AIR", Tag::ByteArray(vec![0; 12_289]))]).into(),
            ),
        ])
        .into(),
    )]);
    assert!(registry.update(Chunk, root.into(), 2510, 3459).is_ok());
    let custom = map([(
        "dimensions",
        map([("example:custom", MapTag::new().into())]).into(),
    )]);
    assert_eq!(
        registry.update(WorldGenSettings, custom.into(), 2832, 2833),
        Err(ConversionError::OldCustomWorld)
    );
    let deep = (0..130).fold(Tag::End, |child, _| Tag::List(vec![child]));
    assert_eq!(
        registry.update(Chunk, deep, 2100, 3459),
        Err(ConversionError::DepthLimit)
    );
}

#[test]
fn scoreboard_objectives_and_stats_walk_their_typed_criteria() {
    let scoreboard = map([(
        "data",
        map([(
            "Objectives",
            list([
                map([(
                    "CriteriaName",
                    "minecraft.custom:minecraft.play_one_minute".into(),
                )])
                .into(),
                map([(
                    "CriteriaName",
                    "minecraft.mined:minecraft.grass_path".into(),
                )])
                .into(),
            ]),
        )])
        .into(),
    )]);
    let output = upgrade(SavedDataScoreboard, scoreboard, 2679, 2710);
    assert_eq!(
        output.map("data").unwrap().list("Objectives"),
        Some(
            [
                map([(
                    "CriteriaName",
                    "minecraft.custom:minecraft.play_time".into()
                )])
                .into(),
                map([("CriteriaName", "minecraft.mined:minecraft.dirt_path".into())]).into(),
            ]
            .as_slice()
        )
    );
    let stats = map([(
        "stats",
        map([
            (
                "minecraft:used",
                map([("minecraft:grass_path", Tag::Int(4))]).into(),
            ),
            (
                "minecraft:custom",
                map([("minecraft:play_one_minute", Tag::Int(22))]).into(),
            ),
        ])
        .into(),
    )]);
    assert_eq!(
        upgrade(Stats, stats, 2679, 2710),
        map([(
            "stats",
            map([
                (
                    "minecraft:used",
                    map([("minecraft:dirt_path", Tag::Int(4))]).into()
                ),
                (
                    "minecraft:custom",
                    map([("minecraft:play_time", Tag::Int(22))]).into()
                ),
            ])
            .into(),
        )])
    );
}
