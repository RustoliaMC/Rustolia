use super::{DataFix, Dynamic as D, FIXES, FixError, FixOptions, Node, Registry, UuidSource};
use super::{legacy_block_state, uuid_from_words, uuid_words};

const SOURCES: &[&str] = &[
    "AbstractArrowPickupFix",
    "AbstractPoiSectionFix",
    "AbstractUUIDFix",
    "AddFieldFix",
    "AddFlagIfNotPresentFix",
    "AddNewChoices",
    "AdvancementsFix",
    "AdvancementsRenameFix",
    "AreaEffectCloudDurationScaleFix",
    "AreaEffectCloudPotionFix",
    "AttributeIdPrefixFix",
    "AttributeModifierIdFix",
    "AttributesRenameFix",
    "AttributesRenameLegacy",
    "BannerEntityCustomNameToOverrideComponentFix",
    "BannerPatternFormatFix",
    "BedItemColorFix",
    "BeehiveFieldRenameFix",
    "BiomeFix",
    "BitStorageAlignFix",
    "BlendingDataFix",
    "BlendingDataNoValueHeightFix",
    "BlendingDataRemoveFromNetherEndFix",
    "BlockEntityBannerColorFix",
    "BlockEntityBlockStateFix",
    "BlockEntityCustomNameToComponentFix",
    "BlockEntityFurnaceBurnTimeFix",
    "BlockEntityIdFix",
    "BlockEntityJukeboxFix",
    "BlockEntityKeepPacked",
    "BlockEntityRenameFix",
    "BlockEntityShulkerBoxColorFix",
    "BlockEntitySignDoubleSidedEditableTextFix",
    "BlockEntityUUIDFix",
    "BlockNameFlatteningFix",
    "BlockPosFormatAndRenamesFix",
    "BlockStateData",
    "BlockStateFieldNamesFix",
    "BlockStateStructureTemplateFix",
    "BoatSplitFix",
    "CatTypeFix",
    "CauldronRenameFix",
    "CavesAndCliffsRenames",
    "ChestedHorsesInventoryZeroIndexingFix",
    "ChunkBedBlockEntityInjecterFix",
    "ChunkBiomeFix",
    "ChunkDeleteIgnoredLightDataFix",
    "ChunkDeleteLightFix",
    "ChunkHeightAndBiomeFix",
    "ChunkLightRemoveFix",
    "ChunkPalettedStorageFix",
    "ChunkProtoTickListFix",
    "ChunkRenamesFix",
    "ChunkStatusFix",
    "ChunkStatusFix2",
    "ChunkStructuresTemplateRenameFix",
    "ChunkTicketUnpackPosFix",
    "ChunkToProtochunkFix",
    "ColorlessShulkerEntityFix",
    "ContainerBlockEntityLockPredicateFix",
    "CopperGolemWeatherStateFix",
    "CriteriaRenameFix",
    "CustomModelDataExpandFix",
    "DataComponentRemainderFix",
    "DayTimeToClockFix",
    "DebugProfileLookingAtSplitFix",
    "DebugProfileOverlayReferenceFix",
    "DebugProfileRenameEntryFix",
    "DecoratedPotFieldRenameFix",
    "DropChancesFormatFix",
    "DropInvalidSignDataFix",
    "DyeItemRenameFix",
    "EffectDurationFix",
    "EmptyItemInHotbarFix",
    "EmptyItemInVillagerTradeFix",
    "EntityArmorStandSilentFix",
    "EntityAttributeBaseValueFix",
    "EntityBlockStateFix",
    "EntityBrushableBlockFieldsRenameFix",
    "EntityCatSplitFix",
    "EntityCodSalmonFix",
    "EntityCustomNameToComponentFix",
    "EntityElderGuardianSplitFix",
    "EntityEquipmentToArmorAndHandFix",
    "EntityFallDistanceFloatToDoubleFix",
    "EntityFieldsRenameFix",
    "EntityGoatMissingStateFix",
    "EntityHealthFix",
    "EntityHorseSaddleFix",
    "EntityHorseSplitFix",
    "EntityIdFix",
    "EntityItemFrameDirectionFix",
    "EntityMinecartIdentifiersFix",
    "EntityPaintingItemFrameDirectionFix",
];

fn apply(name: &str, node: Node, mut tag: D) -> D {
    Registry::apply(name, node, &mut tag, &FixOptions::default()).unwrap();
    tag
}

fn fix(name: &str, mut tag: D) -> D {
    let fix = Registry::get(name).unwrap();
    fix.apply_to(fix.nodes()[0], &mut tag, &FixOptions::default())
        .unwrap();
    tag
}

fn id(name: &str) -> D {
    D::compound([("id", name.into())])
}

#[test]
fn inventory_has_all_94_sources_and_all_entries_accept_malformed_nbt() {
    assert_eq!(FIXES.len(), 94);
    assert_eq!(FIXES.iter().map(DataFix::name).collect::<Vec<_>>(), SOURCES);
    let options = FixOptions {
        field: Some("placeholder"),
        valid_choices: Some(&[]),
        records: Some(|records| records),
        component: Some(Some),
        ..FixOptions::default()
    };
    for (name, fix) in SOURCES.iter().zip(FIXES) {
        assert!(std::ptr::eq(Registry::get(name).unwrap(), fix));
        for &node in fix.nodes() {
            for mut input in [
                D::compound([]),
                D::String("malformed".into()),
                D::Long(i64::MIN),
                D::List(vec![D::Float(f32::NAN)]),
                D::compound([
                    ("id", D::Int(4)),
                    (
                        "Level",
                        D::compound([
                            (
                                "Sections",
                                D::List(vec![D::compound([
                                    ("Y", D::Int(i32::MAX)),
                                    ("Blocks", D::ByteArray(vec![2])),
                                    ("Data", D::String("invalid".into())),
                                ])]),
                            ),
                            (
                                "TileTicks",
                                D::List(vec![D::compound([("y", D::Int(i32::MAX))])]),
                            ),
                        ]),
                    ),
                ]),
            ] {
                assert_eq!(fix.apply_to(node, &mut input, &options), Ok(()), "{name}");
            }
        }
    }
    assert!(matches!(
        Registry::apply("unknown", Node::Chunk, &mut D::compound([]), &options),
        Err(FixError::UnknownFix(_))
    ));
    assert!(matches!(
        Registry::apply("BoatSplitFix", Node::Player, &mut D::compound([]), &options),
        Err(FixError::WrongNode { .. })
    ));
}

#[test]
fn uuid_words_and_block_entity_conversion_match_canvas() {
    let most = 4_294_967_298;
    let least = -4_294_967_293;
    assert_eq!(uuid_words(most, least), [1, 2, -1, 3]);
    assert_eq!(uuid_from_words(&[1, 2, -1, 3]), Some((most, least)));
    assert_eq!(uuid_from_words(&[1, 2, 3]), None);
    let conduit = D::compound([
        ("id", "minecraft:conduit".into()),
        (
            "target_uuid",
            D::compound([("M", D::Long(most)), ("L", D::Long(least))]),
        ),
    ]);
    assert_eq!(
        fix("BlockEntityUUIDFix", conduit),
        D::compound([
            ("id", "minecraft:conduit".into()),
            ("Target", D::IntArray(vec![1, 2, -1, 3])),
        ])
    );
    let mut skull = D::compound([
        ("id", "minecraft:skull".into()),
        (
            "Owner",
            D::compound([
                ("Id", "f84c6a79-0a4e-45e0-9851-a46b80e904d8".into()),
                ("Name", "Alex".into()),
            ]),
        ),
    ]);
    skull = fix("BlockEntityUUIDFix", skull);
    assert_eq!(
        skull.get("SkullOwner").unwrap().get("Id"),
        Some(&D::IntArray(
            [0xf84c6a79u32, 0x0a4e45e0, 0x9851a46b, 0x80e904d8]
                .map(|v| v as i32)
                .to_vec()
        ))
    );
    let mut value = D::compound([("OwnerMost", D::Long(most)), ("OwnerLeast", D::Long(0))]);
    let old = value.clone();
    let options = FixOptions {
        field: Some("Owner"),
        new_field: Some("owner"),
        uuid_source: Some(UuidSource::MostLeast),
        ..FixOptions::default()
    };
    Registry::apply("AbstractUUIDFix", Node::Entity, &mut value, &options).unwrap();
    assert_eq!(value, old);
}

#[test]
fn structure_state_exact_lookup_and_fallback() {
    let state = D::compound([
        ("Name", "minecraft:stone".into()),
        (
            "Properties",
            D::compound([("variant", "smooth_granite".into())]),
        ),
    ]);
    assert_eq!(
        fix("BlockStateStructureTemplateFix", state.clone()),
        D::compound([("Name", "minecraft:polished_granite".into())])
    );
    assert_eq!(
        legacy_block_state(18),
        D::compound([("Name", "minecraft:polished_granite".into())])
    );
    assert_eq!(
        legacy_block_state(31),
        D::compound([("Name", "minecraft:stone".into())])
    );
    assert_eq!(
        legacy_block_state(i32::MIN),
        D::compound([("Name", "minecraft:air".into())])
    );
    let mut unknown = state;
    unknown.set("other", D::Byte(1));
    assert_eq!(
        fix("BlockStateStructureTemplateFix", unknown.clone()),
        unknown
    );
    assert_eq!(
        fix("BlockNameFlatteningFix", "lit_pumpkin".into()),
        D::from("minecraft:jack_o_lantern")
    );
}

#[test]
fn every_legacy_state_matches_canvas_digest() {
    // FNV-1a of all 4096 Canvas states, in numeric ID order, with sorted property names.
    let mut hash = 0xcbf29ce484222325u64;
    let mut add = |fragment: &str| {
        for byte in fragment.bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    };
    for id in 0..4096 {
        let state = legacy_block_state(id);
        add(state.string("Name"));
        add("|");
        if let Some(properties) = state.get("Properties").and_then(D::as_map) {
            for (i, (key, value)) in properties.iter().enumerate() {
                if i > 0 {
                    add(";");
                }
                add(key);
                add("=");
                add(value.as_str().unwrap());
            }
        }
        add("\n");
    }
    assert_eq!(hash, CANVAS_STATE_DIGEST);
}

#[test]
fn legacy_palette_preserves_order_and_repairs_block_entities() {
    let mut storage = vec![0; 4096];
    for (index, block) in [(0, 54), (1, 2), (17, 25), (256, 78), (257, 140u8 as i8)] {
        storage[index] = block;
    }
    let chunk = D::compound([(
        "Level",
        D::compound([
            (
                "Sections",
                D::List(vec![D::compound([
                    ("Y", D::Byte(0)),
                    ("Blocks", D::ByteArray(storage)),
                ])]),
            ),
            (
                "TileEntities",
                D::List(vec![
                    D::compound([
                        ("id", "minecraft:noteblock".into()),
                        ("x", D::Int(1)),
                        ("y", D::Int(0)),
                        ("z", D::Int(1)),
                        ("note", D::Int(30)),
                    ]),
                    D::compound([
                        ("id", "minecraft:flower_pot".into()),
                        ("x", D::Int(1)),
                        ("y", D::Int(1)),
                        ("z", D::Int(0)),
                        ("Item", "minecraft:cactus".into()),
                    ]),
                ]),
            ),
        ]),
    )]);
    let output = fix("ChunkPalettedStorageFix", chunk);
    let level = output.get("Level").unwrap();
    assert_eq!(level.get("TileEntities"), None);
    let section = &level.list("Sections")[0];
    assert_eq!(section.get("Blocks"), None);
    let palette = section.list("Palette");
    assert_eq!(
        palette
            .iter()
            .map(|state| state.string("Name"))
            .collect::<Vec<_>>(),
        [
            "minecraft:air",
            "minecraft:chest",
            "minecraft:grass_block",
            "minecraft:air",
            "minecraft:note_block",
            "minecraft:snow",
            "minecraft:potted_cactus",
            "minecraft:note_block",
            "minecraft:potted_cactus",
        ]
    );
    assert_eq!(
        palette[7].get("Properties"),
        Some(&D::compound([
            ("note", "24".into()),
            ("powered", "false".into())
        ]))
    );
    let mut words = vec![0x3333_3333_3333_3333; 256];
    words[0] = 0x3333_3333_3333_3321;
    words[1] = 0x3333_3333_3333_3373;
    words[16] = 0x3333_3333_3333_3385;
    assert_eq!(section.get("BlockStates"), Some(&D::LongArray(words)));
    assert_eq!(
        level.get("UpgradeData"),
        Some(&D::compound([
            ("Sides", D::Byte(-128)),
            ("Indices", D::compound([("0", D::IntArray(vec![17]))])),
        ]))
    );
}

#[test]
fn proto_tick_positions_and_liquids_match_canvas() {
    let container = D::compound([(
        "palette",
        D::List(vec![D::compound([
            ("Name", "minecraft:water".into()),
            ("Properties", D::compound([("level", D::Int(1))])),
        ])]),
    )]);
    let sections = D::List(vec![D::compound([
        ("Y", D::Byte(-4)),
        (
            "biomes",
            D::compound([("palette", D::List(vec!["minecraft:plains".into()]))]),
        ),
        ("block_states", container),
    ])]);
    let chunk = D::compound([(
        "Level",
        D::compound([
            ("xPos", D::Int(-1)),
            ("zPos", D::Int(2)),
            ("yPos", D::Int(0)),
            ("Sections", sections),
            (
                "ToBeTicked",
                D::List(vec![D::List(vec![D::Short(0), D::Short(801)])]),
            ),
            (
                "LiquidsToBeTicked",
                D::List(vec![D::List(vec![D::Short(801)])]),
            ),
        ]),
    )]);
    let output = fix("ChunkProtoTickListFix", chunk);
    let level = output.get("Level").unwrap();
    let tick = |id: &str| {
        D::List(vec![D::compound([
            ("i", id.into()),
            ("x", D::Int(-15)),
            ("y", D::Int(-62)),
            ("z", D::Int(35)),
            ("t", D::Int(0)),
            ("p", D::Int(0)),
        ])])
    };
    assert_eq!(level.get("yPos"), Some(&D::Byte(-4)));
    assert_eq!(level.get("TileTicks"), Some(&tick("minecraft:water")));
    assert_eq!(
        level.get("fluid_ticks"),
        Some(&tick("minecraft:flowing_water"))
    );
    assert_eq!(level.get("ToBeTicked"), None);
    assert_eq!(level.get("LiquidsToBeTicked"), None);
}

#[test]
fn sign_cleanup_and_banner_component_preserve_text() {
    let text = D::compound([("messages", D::List(vec![r#"{"text":"a"}"#.into()]))]);
    let mut filtered = text.clone();
    filtered.set("filtered_messages", D::List(vec![r#"{"text":""}"#.into()]));
    let sign = D::compound([
        ("id", "minecraft:sign".into()),
        ("Text1", "junk".into()),
        ("front_text", filtered),
    ]);
    assert_eq!(
        fix("DropInvalidSignDataFix", sign),
        D::compound([("id", "minecraft:sign".into()), ("front_text", text)])
    );
    let sign = D::compound([
        ("id", "minecraft:hanging_sign".into()),
        ("Text1", r#"{"text":"Front"}"#.into()),
        ("FilteredText2", r#"{"text":"Filtered"}"#.into()),
        ("Color", "yellow".into()),
    ]);
    let sign = fix("BlockEntitySignDoubleSidedEditableTextFix", sign);
    assert_eq!(
        sign.get("front_text").unwrap().list("filtered_messages")[0],
        r#"{"text":"Front"}"#.into()
    );
    let sign = fix("DropInvalidSignDataFix", sign);
    assert_eq!(sign.get("_filtered_correct"), None);
    assert_eq!(
        sign.get("front_text")
            .unwrap()
            .list("filtered_messages")
            .len(),
        4
    );
    let name = r#"{"extra":[],"translate":"block.minecraft.ominous_banner"}"#;
    let banner = fix(
        "BannerEntityCustomNameToOverrideComponentFix",
        D::compound([
            ("id", "minecraft:banner".into()),
            ("CustomName", name.into()),
        ]),
    );
    assert_eq!(banner.get("CustomName"), None);
    assert_eq!(
        banner.get("components").unwrap().get("minecraft:item_name"),
        Some(&name.into())
    );
}

#[test]
fn equipment_entity_ids_and_fish_match_canvas() {
    let hand = D::compound([("id", D::Int(276)), ("Count", D::Byte(1))]);
    let boots = D::compound([("id", D::Int(301)), ("Count", D::Byte(1))]);
    let entity = D::compound([
        ("id", "Zombie".into()),
        ("Equipment", D::List(vec![hand.clone(), boots.clone()])),
        ("DropChances", D::List(vec![D::Float(1.0), D::Float(0.25)])),
    ]);
    let empty = D::compound([]);
    let entity = fix("EntityEquipmentToArmorAndHandFix", entity);
    assert_eq!(
        entity,
        D::compound([
            ("id", "Zombie".into()),
            ("HandItems", D::List(vec![hand, empty.clone()])),
            (
                "ArmorItems",
                D::List(vec![boots, empty.clone(), empty.clone(), empty])
            ),
            (
                "HandDropChances",
                D::List(vec![D::Float(1.0), D::Float(0.0)])
            ),
            (
                "ArmorDropChances",
                D::List(vec![
                    D::Float(0.25),
                    D::Float(0.0),
                    D::Float(0.0),
                    D::Float(0.0)
                ])
            ),
        ])
    );
    assert_eq!(
        fix("EntityIdFix", id("PigZombie")),
        id("minecraft:zombie_pigman")
    );
    assert_eq!(
        fix("EntityCodSalmonFix", id("minecraft:cod_mob")),
        id("minecraft:cod")
    );
    assert_eq!(
        apply(
            "EntityCodSalmonFix",
            Node::ItemName,
            "minecraft:salmon_mob_spawn_egg".into()
        ),
        "minecraft:salmon_spawn_egg".into()
    );
}

#[test]
fn attribute_modifier_id_folds_named_modifiers() {
    let modifier = |amount| {
        D::compound([
            ("Name", "Random spawn bonus".into()),
            ("Operation", D::Int(0)),
            ("Amount", D::Double(amount)),
        ])
    };
    let mut entity = id("minecraft:zombie");
    entity.set(
        "Attributes",
        D::List(vec![D::compound([
            ("Name", "minecraft:generic.movement_speed".into()),
            ("Base", D::Double(0.3)),
            ("Modifiers", D::List(vec![modifier(0.1), modifier(0.5)])),
        ])]),
    );
    assert_eq!(
        fix("AttributeModifierIdFix", entity),
        D::compound([
            ("id", "minecraft:zombie".into()),
            (
                "attributes",
                D::List(vec![D::compound([
                    ("id", "minecraft:generic.movement_speed".into()),
                    ("base", D::Double(0.3)),
                    (
                        "modifiers",
                        D::List(vec![D::compound([
                            ("id", "minecraft:random_spawn_bonus".into()),
                            ("amount", D::Double(0.6)),
                            ("operation", "add_value".into()),
                        ])])
                    ),
                ])])
            ),
        ])
    );
}

const CANVAS_STATE_DIGEST: u64 = 0x02d1c5b1b698e940;

#[test]
fn registered_parameterized_fixes_transform_their_schema_nodes() {
    let mut poi = D::compound([(
        "Sections",
        D::compound([(
            "0",
            D::compound([(
                "Records",
                D::List(vec![
                    D::compound([("type", "minecraft:nitwit".into())]),
                    D::compound([("type", "minecraft:bee_hive".into())]),
                ]),
            )]),
        )]),
    )]);
    let options = FixOptions {
        records: Some(|mut records| {
            records.retain(|record| record.string("type") != "minecraft:nitwit");
            for record in &mut records {
                record.set("type", "minecraft:beehive".into());
            }
            records
        }),
        ..FixOptions::default()
    };
    Registry::apply("AbstractPoiSectionFix", Node::PoiChunk, &mut poi, &options).unwrap();
    assert_eq!(
        poi.get("Sections")
            .unwrap()
            .get("0")
            .unwrap()
            .list("Records"),
        &[D::compound([("type", "minecraft:beehive".into())])]
    );

    let mut components = D::compound([(
        "minecraft:custom_data",
        D::compound([("legacy", D::Int(7))]),
    )]);
    let options = FixOptions {
        field: Some("minecraft:custom_data"),
        new_field: Some("example:custom_data"),
        component: Some(|mut tag| {
            tag.rename("legacy", "value");
            Some(tag)
        }),
        ..FixOptions::default()
    };
    Registry::apply(
        "DataComponentRemainderFix",
        Node::Components,
        &mut components,
        &options,
    )
    .unwrap();
    assert_eq!(
        components,
        D::compound([("example:custom_data", D::compound([("value", D::Int(7))]))])
    );

    let mut player = D::compound([("locator_bar_icon", D::compound([("color", "green".into())]))]);
    Registry::apply(
        "AddFieldFix",
        Node::Player,
        &mut player,
        &FixOptions::default(),
    )
    .unwrap();
    assert_eq!(
        player,
        D::compound([
            ("color", "green".into()),
            ("style", "minecraft:default".into())
        ])
    );
    let mut choice = id("minecraft:strider");
    let options = FixOptions {
        valid_choices: Some(&["minecraft:pig"]),
        ..FixOptions::default()
    };
    assert_eq!(
        Registry::apply("AddNewChoices", Node::Entity, &mut choice, &options),
        Err(FixError::UnknownChoice("minecraft:strider".into()))
    );
    assert_eq!(choice, id("minecraft:strider"));
}

#[test]
fn advancement_biome_and_block_entity_renames_and_positions() {
    let advancement = D::compound([("done", true.into())]);
    let old = D::compound([("minecraft:recipes/decorations/slime", advancement.clone())]);
    assert_eq!(
        fix("AdvancementsFix", old),
        D::compound([("minecraft:recipes/decorations/slime_block", advancement)])
    );
    assert_eq!(
        fix("BiomeFix", "minecraft:extreme_hills".into()),
        "minecraft:mountains".into()
    );
    assert_eq!(
        fix("CavesAndCliffsRenames", "minecraft:mountains".into()),
        "minecraft:windswept_hills".into()
    );
    assert_eq!(
        fix("BlockEntityIdFix", id("Cauldron")),
        id("minecraft:brewing_stand")
    );
    let bee = D::compound([
        ("id", "minecraft:bee".into()),
        (
            "HivePos",
            D::compound([("X", D::Int(-6)), ("Y", D::Short(64)), ("Z", D::Int(11))]),
        ),
    ]);
    assert_eq!(
        fix("BlockPosFormatAndRenamesFix", bee),
        D::compound([
            ("id", "minecraft:bee".into()),
            ("hive_pos", D::IntArray(vec![-6, 64, 11])),
        ])
    );
}

#[test]
fn model_data_locks_and_potion_duration_transform_nbt_types() {
    let model = D::compound([("minecraft:custom_model_data", D::Int(42))]);
    assert_eq!(
        fix("CustomModelDataExpandFix", model),
        D::compound([(
            "minecraft:custom_model_data",
            D::compound([("floats", D::List(vec![D::Float(42.0)]))])
        ),])
    );
    let chest = D::compound([("id", "minecraft:chest".into()), ("Lock", "a\"b\\c".into())]);
    assert_eq!(
        fix("ContainerBlockEntityLockPredicateFix", chest),
        D::compound([
            ("id", "minecraft:chest".into()),
            (
                "lock",
                D::compound([(
                    "components",
                    D::compound([("minecraft:custom_name", r#""a\"b\\c""#.into())])
                )])
            ),
        ])
    );
    let item = D::compound([
        ("id", "minecraft:potion".into()),
        (
            "tag",
            D::compound([(
                "CustomPotionEffects",
                D::List(vec![D::compound([
                    ("Duration", D::Int(60)),
                    (
                        "FactorCalculationData",
                        D::compound([("effect_changed_timestamp", D::Int(71))]),
                    ),
                ])]),
            )]),
        ),
    ]);
    let output = apply("EffectDurationFix", Node::ItemStack, item);
    assert_eq!(
        output.get("tag").unwrap().list("CustomPotionEffects")[0].get("FactorCalculationData"),
        Some(&D::compound([("ticks_active", D::Int(11))]))
    );
}

#[test]
fn chunk_height_and_biomes_add_sections_and_retarget_generation() {
    let bedrock = D::compound([("Name", "minecraft:bedrock".into())]);
    let mut biomes = vec![1; 1024];
    biomes[0] = 2;
    let chunk = D::compound([
        (
            "__context",
            D::compound([
                ("dimension", "minecraft:overworld".into()),
                ("generator", "minecraft:noise".into()),
            ]),
        ),
        (
            "Level",
            D::compound([
                ("Status", "full".into()),
                ("Biomes", D::IntArray(biomes)),
                (
                    "Sections",
                    D::List(vec![D::compound([
                        ("Y", D::Byte(0)),
                        ("Palette", D::List(vec![bedrock.clone()])),
                        ("BlockStates", D::LongArray(vec![0; 256])),
                    ])]),
                ),
                (
                    "Heightmaps",
                    D::compound([("WORLD_SURFACE", D::LongArray(vec![1 | (500 << 18)]))]),
                ),
                (
                    "CarvingMasks",
                    D::compound([("AIR", D::ByteArray(vec![3, 2]))]),
                ),
                (
                    "UpgradeData",
                    D::compound([("Indices", D::compound([("0", D::IntArray(vec![21]))]))]),
                ),
            ]),
        ),
    ]);
    let result = fix("ChunkHeightAndBiomeFix", chunk);
    let level = result.get("Level").unwrap();
    assert_eq!(level.list("Sections").len(), 24);
    assert_eq!(
        level.list("Sections")[0].get("block_states"),
        Some(&D::compound([("palette", D::List(vec![bedrock]))]))
    );
    let section = &level.list("Sections")[1];
    assert_eq!(section.get("Y"), Some(&D::Int(-4)));
    assert_eq!(
        section.get("biomes").unwrap().list("palette"),
        &["minecraft:desert".into(), "minecraft:plains".into()]
    );
    assert_eq!(
        level.get("Heightmaps").unwrap().get("WORLD_SURFACE"),
        Some(&D::LongArray(vec![65 | (511 << 18)]))
    );
    let mut mask = vec![0; 24 * 64];
    mask[4 * 64] = 515;
    assert_eq!(
        level.get("CarvingMasks").unwrap().get("AIR"),
        Some(&D::LongArray(mask))
    );
    assert_eq!(
        level
            .get("UpgradeData")
            .unwrap()
            .get("Indices")
            .unwrap()
            .get("4"),
        Some(&D::IntArray(vec![21]))
    );
    assert_eq!(
        level.get("below_zero_retrogen"),
        Some(&D::compound([
            ("target_status", "heightmaps".into()),
            ("missing_bedrock", D::LongArray(vec![])),
        ]))
    );
    assert_eq!(level.get("Status"), Some(&"empty".into()));
    assert_eq!(level.get("isLightOn"), Some(&false.into()));
}

#[test]
fn block_storage_alignment_preserves_values_across_a_word_boundary() {
    let values = vec![(1i64 << 60), 1];
    let chunk = D::compound([(
        "Level",
        D::compound([(
            "Sections",
            D::List(vec![D::compound([
                ("Palette", D::List(vec![D::compound([]); 17])),
                ("BlockStates", D::LongArray(values)),
            ])]),
        )]),
    )]);
    let output = fix("BitStorageAlignFix", chunk);
    let words = output.get("Level").unwrap().list("Sections")[0]
        .get("BlockStates")
        .unwrap();
    let D::LongArray(words) = words else {
        panic!("expected long array")
    };
    assert_eq!(words.len(), 342);
    assert_eq!(words[0], 0);
    assert_eq!(words[1], 17);
}

#[test]
fn hotbar_and_entity_direction_update_only_targeted_entries() {
    let valid = D::compound([("id", "minecraft:stone".into()), ("Count", D::Byte(2))]);
    let empty_item = D::compound([("id", "minecraft:stone".into()), ("Count", D::Byte(0))]);
    let hotbar = D::compound([("0", D::List(vec![valid.clone(), empty_item]))]);
    assert_eq!(
        fix("EmptyItemInHotbarFix", hotbar),
        D::compound([("0", D::List(vec![valid, D::compound([])]))])
    );
    let legacy_frame = D::compound([
        ("id", "ItemFrame".into()),
        ("Direction", D::Byte(1)),
        ("TileX", D::Int(8)),
        ("ItemRotation", D::Byte(3)),
    ]);
    assert_eq!(
        fix("EntityPaintingItemFrameDirectionFix", legacy_frame),
        D::compound([
            ("id", "ItemFrame".into()),
            ("Facing", D::Byte(1)),
            ("ItemRotation", D::Byte(6)),
            ("TileX", D::Int(7)),
            ("TileY", D::Int(0)),
            ("TileZ", D::Int(0)),
        ])
    );
    let boat = D::compound([
        ("id", "minecraft:chest_boat".into()),
        ("Type", "bamboo".into()),
    ]);
    assert_eq!(fix("BoatSplitFix", boat), id("minecraft:bamboo_chest_raft"));
    let falling = D::compound([
        ("id", "minecraft:falling_block".into()),
        ("Tile", D::Byte(1)),
        ("Data", D::Byte(2)),
    ]);
    assert_eq!(
        fix("EntityBlockStateFix", falling),
        D::compound([
            ("id", "minecraft:falling_block".into()),
            (
                "BlockState",
                D::compound([("Name", "minecraft:polished_granite".into())])
            ),
        ])
    );
}
