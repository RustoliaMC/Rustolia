//! Effective registrations inherited by V2500, captured at V2218.

use super::*;

pub(super) fn baseline() -> Changes {
    Changes {
        entities: BTreeMap::from([
            (
                "minecraft:area_effect_cloud",
                Some(optional_fields(vec![("Particle", Ref("particle"))])),
            ),
            ("minecraft:armor_stand", Some(Remainder)),
            (
                "minecraft:arrow",
                Some(optional_fields(vec![("inBlockState", Ref("block_state"))])),
            ),
            ("minecraft:bat", Some(Remainder)),
            ("minecraft:bee", Some(Remainder)),
            ("minecraft:bee_stinger", Some(Remainder)),
            ("minecraft:blaze", Some(Remainder)),
            ("minecraft:boat", Some(Remainder)),
            ("minecraft:cat", Some(Remainder)),
            ("minecraft:cave_spider", Some(Remainder)),
            (
                "minecraft:chest_minecart",
                Some(optional_fields(vec![
                    ("DisplayState", Ref("block_state")),
                    ("Items", list(Ref("item_stack"))),
                ])),
            ),
            ("minecraft:chicken", Some(Remainder)),
            ("minecraft:cod", Some(Remainder)),
            (
                "minecraft:command_block_minecart",
                Some(optional_fields(vec![
                    ("DisplayState", Ref("block_state")),
                    ("LastOutput", Ref("text_component")),
                ])),
            ),
            ("minecraft:cow", Some(Remainder)),
            ("minecraft:creeper", Some(Remainder)),
            ("minecraft:dolphin", Some(Remainder)),
            (
                "minecraft:donkey",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("SaddleItem", Ref("item_stack")),
                ])),
            ),
            ("minecraft:dragon_fireball", Some(Remainder)),
            ("minecraft:drowned", Some(Remainder)),
            ("minecraft:egg", Some(Remainder)),
            ("minecraft:elder_guardian", Some(Remainder)),
            ("minecraft:end_crystal", Some(Remainder)),
            ("minecraft:ender_dragon", Some(Remainder)),
            ("minecraft:ender_pearl", Some(Remainder)),
            (
                "minecraft:enderman",
                Some(optional_fields(vec![(
                    "carriedBlockState",
                    Ref("block_state"),
                )])),
            ),
            ("minecraft:endermite", Some(Remainder)),
            ("minecraft:evoker", Some(Remainder)),
            ("minecraft:evoker_fangs", Some(Remainder)),
            ("minecraft:experience_bottle", Some(Remainder)),
            ("minecraft:experience_orb", Some(Remainder)),
            ("minecraft:eye_of_ender", Some(Remainder)),
            (
                "minecraft:falling_block",
                Some(optional_fields(vec![
                    ("BlockState", Ref("block_state")),
                    ("TileEntityData", Ref("block_entity")),
                ])),
            ),
            ("minecraft:fireball", Some(Remainder)),
            (
                "minecraft:firework_rocket",
                Some(optional_fields(vec![("FireworksItem", Ref("item_stack"))])),
            ),
            ("minecraft:fox", Some(Remainder)),
            (
                "minecraft:furnace_minecart",
                Some(optional_fields(vec![("DisplayState", Ref("block_state"))])),
            ),
            ("minecraft:ghast", Some(Remainder)),
            ("minecraft:giant", Some(Remainder)),
            ("minecraft:guardian", Some(Remainder)),
            (
                "minecraft:hopper_minecart",
                Some(optional_fields(vec![
                    ("DisplayState", Ref("block_state")),
                    ("Items", list(Ref("item_stack"))),
                ])),
            ),
            (
                "minecraft:horse",
                Some(optional_fields(vec![
                    ("ArmorItem", Ref("item_stack")),
                    ("SaddleItem", Ref("item_stack")),
                ])),
            ),
            ("minecraft:husk", Some(Remainder)),
            ("minecraft:illusioner", Some(Remainder)),
            ("minecraft:iron_golem", Some(Remainder)),
            (
                "minecraft:item",
                Some(optional_fields(vec![("Item", Ref("item_stack"))])),
            ),
            (
                "minecraft:item_frame",
                Some(optional_fields(vec![("Item", Ref("item_stack"))])),
            ),
            ("minecraft:leash_knot", Some(Remainder)),
            (
                "minecraft:llama",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("SaddleItem", Ref("item_stack")),
                    ("DecorItem", Ref("item_stack")),
                ])),
            ),
            ("minecraft:llama_spit", Some(Remainder)),
            ("minecraft:magma_cube", Some(Remainder)),
            (
                "minecraft:minecart",
                Some(optional_fields(vec![("DisplayState", Ref("block_state"))])),
            ),
            ("minecraft:mooshroom", Some(Remainder)),
            (
                "minecraft:mule",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("SaddleItem", Ref("item_stack")),
                ])),
            ),
            ("minecraft:ocelot", Some(Remainder)),
            ("minecraft:painting", Some(Remainder)),
            ("minecraft:panda", Some(Remainder)),
            ("minecraft:parrot", Some(Remainder)),
            ("minecraft:phantom", Some(Remainder)),
            ("minecraft:pig", Some(Remainder)),
            (
                "minecraft:pillager",
                Some(optional_fields(vec![(
                    "Inventory",
                    list(Ref("item_stack")),
                )])),
            ),
            ("minecraft:polar_bear", Some(Remainder)),
            (
                "minecraft:potion",
                Some(optional_fields(vec![("Potion", Ref("item_stack"))])),
            ),
            ("minecraft:pufferfish", Some(Remainder)),
            ("minecraft:rabbit", Some(Remainder)),
            ("minecraft:ravager", Some(Remainder)),
            ("minecraft:salmon", Some(Remainder)),
            ("minecraft:sheep", Some(Remainder)),
            ("minecraft:shulker", Some(Remainder)),
            ("minecraft:shulker_bullet", Some(Remainder)),
            ("minecraft:silverfish", Some(Remainder)),
            ("minecraft:skeleton", Some(Remainder)),
            (
                "minecraft:skeleton_horse",
                Some(optional_fields(vec![("SaddleItem", Ref("item_stack"))])),
            ),
            ("minecraft:slime", Some(Remainder)),
            ("minecraft:small_fireball", Some(Remainder)),
            ("minecraft:snow_golem", Some(Remainder)),
            ("minecraft:snowball", Some(Remainder)),
            (
                "minecraft:spawner_minecart",
                Some(Fields {
                    optional: true,
                    fields: vec![("DisplayState", Ref("block_state"))],
                    tail: Some(Box::new(Ref("untagged_spawner"))),
                }),
            ),
            (
                "minecraft:spectral_arrow",
                Some(optional_fields(vec![("inBlockState", Ref("block_state"))])),
            ),
            ("minecraft:spider", Some(Remainder)),
            ("minecraft:squid", Some(Remainder)),
            ("minecraft:stray", Some(Remainder)),
            ("minecraft:tnt", Some(Remainder)),
            (
                "minecraft:tnt_minecart",
                Some(optional_fields(vec![("DisplayState", Ref("block_state"))])),
            ),
            (
                "minecraft:trader_llama",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("SaddleItem", Ref("item_stack")),
                    ("DecorItem", Ref("item_stack")),
                ])),
            ),
            (
                "minecraft:trident",
                Some(optional_fields(vec![
                    ("inBlockState", Ref("block_state")),
                    ("Trident", Ref("item_stack")),
                ])),
            ),
            ("minecraft:tropical_fish", Some(Remainder)),
            ("minecraft:turtle", Some(Remainder)),
            ("minecraft:vex", Some(Remainder)),
            (
                "minecraft:villager",
                Some(optional_fields(vec![
                    ("Inventory", list(Ref("item_stack"))),
                    (
                        "Offers",
                        optional_fields(vec![("Recipes", list(Ref("villager_trade")))]),
                    ),
                ])),
            ),
            ("minecraft:vindicator", Some(Remainder)),
            (
                "minecraft:wandering_trader",
                Some(optional_fields(vec![
                    ("Inventory", list(Ref("item_stack"))),
                    (
                        "Offers",
                        optional_fields(vec![("Recipes", list(Ref("villager_trade")))]),
                    ),
                ])),
            ),
            ("minecraft:witch", Some(Remainder)),
            ("minecraft:wither", Some(Remainder)),
            ("minecraft:wither_skeleton", Some(Remainder)),
            ("minecraft:wither_skull", Some(Remainder)),
            ("minecraft:wolf", Some(Remainder)),
            ("minecraft:zombie", Some(Remainder)),
            (
                "minecraft:zombie_horse",
                Some(optional_fields(vec![("SaddleItem", Ref("item_stack"))])),
            ),
            ("minecraft:zombie_pigman", Some(Remainder)),
            (
                "minecraft:zombie_villager",
                Some(optional_fields(vec![(
                    "Offers",
                    optional_fields(vec![("Recipes", list(Ref("villager_trade")))]),
                )])),
            ),
        ]),
        block_entities: BTreeMap::from([
            ("DUMMY", Some(Remainder)),
            (
                "minecraft:banner",
                Some(optional_fields(vec![("CustomName", Ref("text_component"))])),
            ),
            (
                "minecraft:barrel",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:beacon",
                Some(optional_fields(vec![("CustomName", Ref("text_component"))])),
            ),
            ("minecraft:bed", Some(Remainder)),
            (
                "minecraft:beehive",
                Some(optional_fields(vec![(
                    "Bees",
                    list(optional_fields(vec![("EntityData", Ref("entity_tree"))])),
                )])),
            ),
            ("minecraft:bell", Some(Remainder)),
            (
                "minecraft:blast_furnace",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:brewing_stand",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:campfire",
                Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
            ),
            (
                "minecraft:chest",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:command_block",
                Some(optional_fields(vec![
                    ("CustomName", Ref("text_component")),
                    ("LastOutput", Ref("text_component")),
                ])),
            ),
            ("minecraft:comparator", Some(Remainder)),
            ("minecraft:conduit", Some(Remainder)),
            ("minecraft:daylight_detector", Some(Remainder)),
            (
                "minecraft:dispenser",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:dropper",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:enchanting_table",
                Some(optional_fields(vec![("CustomName", Ref("text_component"))])),
            ),
            ("minecraft:end_gateway", Some(Remainder)),
            ("minecraft:end_portal", Some(Remainder)),
            ("minecraft:ender_chest", Some(Remainder)),
            (
                "minecraft:furnace",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:hopper",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:jigsaw",
                Some(optional_fields(vec![(
                    "final_state",
                    Ref("flat_block_state"),
                )])),
            ),
            (
                "minecraft:jukebox",
                Some(optional_fields(vec![("RecordItem", Ref("item_stack"))])),
            ),
            (
                "minecraft:lectern",
                Some(optional_fields(vec![("Book", Ref("item_stack"))])),
            ),
            ("minecraft:mob_spawner", Some(Ref("untagged_spawner"))),
            (
                "minecraft:piston",
                Some(optional_fields(vec![("blockState", Ref("block_state"))])),
            ),
            (
                "minecraft:shulker_box",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:sign",
                Some(optional_fields(vec![
                    ("Text1", Ref("text_component")),
                    ("Text2", Ref("text_component")),
                    ("Text3", Ref("text_component")),
                    ("Text4", Ref("text_component")),
                    ("FilteredText1", Ref("text_component")),
                    ("FilteredText2", Ref("text_component")),
                    ("FilteredText3", Ref("text_component")),
                    ("FilteredText4", Ref("text_component")),
                ])),
            ),
            (
                "minecraft:skull",
                Some(optional_fields(vec![(
                    "custom_name",
                    Ref("text_component"),
                )])),
            ),
            (
                "minecraft:smoker",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
            ("minecraft:structure_block", Some(Remainder)),
            (
                "minecraft:trapped_chest",
                Some(optional_fields(vec![
                    ("Items", list(Ref("item_stack"))),
                    ("CustomName", Ref("text_component")),
                ])),
            ),
        ]),
        types: BTreeMap::from([
            (
                "advancements",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![
                        (
                            "minecraft:adventure/adventuring_time",
                            optional_fields(vec![(
                                "criteria",
                                compound_list(Ref("biome"), String),
                            )]),
                        ),
                        (
                            "minecraft:adventure/kill_a_mob",
                            optional_fields(vec![(
                                "criteria",
                                compound_list(Ref("entity_name"), String),
                            )]),
                        ),
                        (
                            "minecraft:adventure/kill_all_mobs",
                            optional_fields(vec![(
                                "criteria",
                                compound_list(Ref("entity_name"), String),
                            )]),
                        ),
                        (
                            "minecraft:husbandry/bred_all_animals",
                            optional_fields(vec![(
                                "criteria",
                                compound_list(Ref("entity_name"), String),
                            )]),
                        ),
                    ]),
                },
            ),
            (
                "biome",
                TypeRegistration {
                    recursive: false,
                    template: NamespacedString,
                },
            ),
            (
                "block_entity",
                TypeRegistration {
                    recursive: true,
                    template: Fields {
                        optional: true,
                        fields: vec![("components", Ref("data_components"))],
                        tail: Some(Box::new(RegistryChoice {
                            tag: "id",
                            key: Box::new(NamespacedString),
                            registry: ChoiceRegistry::BlockEntity,
                        })),
                    },
                },
            ),
            (
                "block_name",
                TypeRegistration {
                    recursive: false,
                    template: NamespacedString,
                },
            ),
            (
                "block_state",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "chunk",
                TypeRegistration {
                    recursive: false,
                    template: fields(vec![(
                        "Level",
                        optional_fields(vec![
                            ("Entities", list(Ref("entity_tree"))),
                            ("TileEntities", list(either(Ref("block_entity"), Remainder))),
                            ("TileTicks", list(fields(vec![("i", Ref("block_name"))]))),
                            (
                                "Sections",
                                list(optional_fields(vec![("Palette", list(Ref("block_state")))])),
                            ),
                            (
                                "Structures",
                                optional_fields(vec![(
                                    "Starts",
                                    compound_list(String, Ref("structure_feature")),
                                )]),
                            ),
                        ]),
                    )]),
                },
            ),
            (
                "data_components",
                TypeRegistration {
                    recursive: true,
                    template: Remainder,
                },
            ),
            (
                "debug_profile",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "entity",
                TypeRegistration {
                    recursive: true,
                    template: And(vec![
                        Ref("entity_equipment"),
                        Fields {
                            optional: true,
                            fields: vec![("CustomName", Ref("text_component"))],
                            tail: Some(Box::new(RegistryChoice {
                                tag: "id",
                                key: Box::new(NamespacedString),
                                registry: ChoiceRegistry::Entity,
                            })),
                        },
                    ]),
                },
            ),
            (
                "entity_chunk",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![("Entities", list(Ref("entity_tree")))]),
                },
            ),
            (
                "entity_equipment",
                TypeRegistration {
                    recursive: true,
                    template: And(vec![
                        Optional(Box::new(Field(
                            "ArmorItems",
                            Box::new(list(Ref("item_stack"))),
                        ))),
                        Optional(Box::new(Field(
                            "HandItems",
                            Box::new(list(Ref("item_stack"))),
                        ))),
                        Optional(Box::new(Field(
                            "body_armor_item",
                            Box::new(Ref("item_stack")),
                        ))),
                        Optional(Box::new(Field("saddle", Box::new(Ref("item_stack"))))),
                    ]),
                },
            ),
            (
                "entity_name",
                TypeRegistration {
                    recursive: false,
                    template: NamespacedString,
                },
            ),
            (
                "entity_tree",
                TypeRegistration {
                    recursive: true,
                    template: Fields {
                        optional: true,
                        fields: vec![("Passengers", list(Ref("entity_tree")))],
                        tail: Some(Box::new(Ref("entity"))),
                    },
                },
            ),
            (
                "flat_block_state",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "hotbar",
                TypeRegistration {
                    recursive: false,
                    template: compound_list(String, list(Ref("item_stack"))),
                },
            ),
            (
                "item_name",
                TypeRegistration {
                    recursive: false,
                    template: NamespacedString,
                },
            ),
            (
                "item_stack",
                TypeRegistration {
                    recursive: true,
                    template: Hook {
                        template: Box::new(optional_fields(vec![
                            ("id", Ref("item_name")),
                            (
                                "tag",
                                optional_fields(vec![
                                    ("EntityTag", Ref("entity_tree")),
                                    ("BlockEntityTag", Ref("block_entity")),
                                    ("CanDestroy", list(Ref("block_name"))),
                                    ("CanPlaceOn", list(Ref("block_name"))),
                                    ("Items", list(Ref("item_stack"))),
                                    ("ChargedProjectiles", list(Ref("item_stack"))),
                                    ("pages", list(Ref("text_component"))),
                                    (
                                        "filtered_pages",
                                        compound_list(String, Ref("text_component")),
                                    ),
                                    (
                                        "display",
                                        optional_fields(vec![
                                            ("Name", Ref("text_component")),
                                            ("Lore", list(Ref("text_component"))),
                                        ]),
                                    ),
                                ]),
                            ),
                        ])),
                        before_read: SchemaHook::AddLegacyItemNames,
                        after_write: SchemaHook::Identity,
                    },
                },
            ),
            (
                "level",
                TypeRegistration {
                    recursive: false,
                    template: Fields {
                        optional: true,
                        fields: vec![(
                            "CustomBossEvents",
                            compound_list(
                                String,
                                optional_fields(vec![("Name", Ref("text_component"))]),
                            ),
                        )],
                        tail: Some(Box::new(Ref("lightweight_level"))),
                    },
                },
            ),
            (
                "lightweight_level",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "objective",
                TypeRegistration {
                    recursive: false,
                    template: Hook {
                        template: Box::new(optional_fields(vec![
                            (
                                "CriteriaType",
                                TaggedChoice {
                                    tag: "type",
                                    key: Box::new(String),
                                    choices: BTreeMap::from([
                                        ("_special", optional_fields(vec![("id", String)])),
                                        (
                                            "minecraft:broken",
                                            optional_fields(vec![("id", Ref("item_name"))]),
                                        ),
                                        (
                                            "minecraft:crafted",
                                            optional_fields(vec![("id", Ref("item_name"))]),
                                        ),
                                        (
                                            "minecraft:custom",
                                            optional_fields(vec![("id", NamespacedString)]),
                                        ),
                                        (
                                            "minecraft:dropped",
                                            optional_fields(vec![("id", Ref("item_name"))]),
                                        ),
                                        (
                                            "minecraft:killed",
                                            optional_fields(vec![("id", Ref("entity_name"))]),
                                        ),
                                        (
                                            "minecraft:killed_by",
                                            optional_fields(vec![("id", Ref("entity_name"))]),
                                        ),
                                        (
                                            "minecraft:mined",
                                            optional_fields(vec![("id", Ref("block_name"))]),
                                        ),
                                        (
                                            "minecraft:picked_up",
                                            optional_fields(vec![("id", Ref("item_name"))]),
                                        ),
                                        (
                                            "minecraft:used",
                                            optional_fields(vec![("id", Ref("item_name"))]),
                                        ),
                                    ]),
                                },
                            ),
                            ("DisplayName", Ref("text_component")),
                        ])),
                        before_read: SchemaHook::UnpackObjectiveId,
                        after_write: SchemaHook::RepackObjectiveId,
                    },
                },
            ),
            (
                "options",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "particle",
                TypeRegistration {
                    recursive: true,
                    template: String,
                },
            ),
            (
                "player",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![
                        (
                            "RootVehicle",
                            optional_fields(vec![("Entity", Ref("entity_tree"))]),
                        ),
                        ("ender_pearls", list(Ref("entity_tree"))),
                        ("Inventory", list(Ref("item_stack"))),
                        ("EnderItems", list(Ref("item_stack"))),
                        ("ShoulderEntityLeft", Ref("entity_tree")),
                        ("ShoulderEntityRight", Ref("entity_tree")),
                        (
                            "recipeBook",
                            optional_fields(vec![
                                ("recipes", list(Ref("recipe"))),
                                ("toBeDisplayed", list(Ref("recipe"))),
                            ]),
                        ),
                    ]),
                },
            ),
            (
                "poi_chunk",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "recipe",
                TypeRegistration {
                    recursive: false,
                    template: NamespacedString,
                },
            ),
            (
                "saved_data/command_storage",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/custom_boss_events",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![(
                        "data",
                        compound_list(
                            String,
                            optional_fields(vec![("Name", Ref("text_component"))]),
                        ),
                    )]),
                },
            ),
            (
                "saved_data/ender_dragon_fight",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/game_rules",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/idcounts",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/map_data",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![(
                        "data",
                        optional_fields(vec![(
                            "banners",
                            list(optional_fields(vec![("Name", Ref("text_component"))])),
                        )]),
                    )]),
                },
            ),
            (
                "saved_data/raids",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/random_sequences",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/scheduled_events",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/scoreboard",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![(
                        "data",
                        optional_fields(vec![
                            ("Objectives", list(Ref("objective"))),
                            ("Teams", list(Ref("team"))),
                            (
                                "PlayerScores",
                                list(optional_fields(vec![("display", Ref("text_component"))])),
                            ),
                        ]),
                    )]),
                },
            ),
            (
                "saved_data/stopwatches",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/structure_feature_indices",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![(
                        "data",
                        optional_fields(vec![(
                            "Features",
                            compound_list(String, Ref("structure_feature")),
                        )]),
                    )]),
                },
            ),
            (
                "saved_data/tickets",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/wandering_trader",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/weather",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/world_border",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/world_clocks",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "saved_data/world_gen_settings",
                TypeRegistration {
                    recursive: false,
                    template: fields(vec![("data", Ref("world_gen_settings"))]),
                },
            ),
            (
                "stats",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![(
                        "stats",
                        optional_fields(vec![
                            ("minecraft:mined", compound_list(Ref("block_name"), Int)),
                            ("minecraft:crafted", compound_list(Ref("item_name"), Int)),
                            ("minecraft:used", compound_list(Ref("item_name"), Int)),
                            ("minecraft:broken", compound_list(Ref("item_name"), Int)),
                            ("minecraft:picked_up", compound_list(Ref("item_name"), Int)),
                            ("minecraft:dropped", compound_list(Ref("item_name"), Int)),
                            ("minecraft:killed", compound_list(Ref("entity_name"), Int)),
                            (
                                "minecraft:killed_by",
                                compound_list(Ref("entity_name"), Int),
                            ),
                            ("minecraft:custom", compound_list(NamespacedString, Int)),
                        ]),
                    )]),
                },
            ),
            (
                "structure",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![
                        (
                            "entities",
                            list(optional_fields(vec![("nbt", Ref("entity_tree"))])),
                        ),
                        (
                            "blocks",
                            list(optional_fields(vec![("nbt", Ref("block_entity"))])),
                        ),
                        ("palette", list(Ref("block_state"))),
                        ("palettes", list(list(Ref("block_state")))),
                    ]),
                },
            ),
            (
                "structure_feature",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
            (
                "team",
                TypeRegistration {
                    recursive: false,
                    template: optional_fields(vec![
                        ("MemberNamePrefix", Ref("text_component")),
                        ("MemberNameSuffix", Ref("text_component")),
                        ("DisplayName", Ref("text_component")),
                    ]),
                },
            ),
            (
                "text_component",
                TypeRegistration {
                    recursive: true,
                    template: String,
                },
            ),
            (
                "untagged_spawner",
                TypeRegistration {
                    recursive: true,
                    template: optional_fields(vec![
                        (
                            "SpawnPotentials",
                            list(fields(vec![("Entity", Ref("entity_tree"))])),
                        ),
                        ("SpawnData", Ref("entity_tree")),
                    ]),
                },
            ),
            (
                "villager_trade",
                TypeRegistration {
                    recursive: true,
                    template: optional_fields(vec![
                        ("buy", Ref("item_stack")),
                        ("buyB", Ref("item_stack")),
                        ("sell", Ref("item_stack")),
                    ]),
                },
            ),
            (
                "world_gen_settings",
                TypeRegistration {
                    recursive: false,
                    template: Remainder,
                },
            ),
        ]),
    }
}
