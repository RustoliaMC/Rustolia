//! Registry changes declared by the modern Canvas schema classes.

use super::{Changes, ChoiceRegistry, SchemaHook, SchemaVersion, TypeRegistration, TypeTemplate};
use TypeTemplate::*;
use std::collections::BTreeMap;

mod baseline;

fn list(element: TypeTemplate) -> TypeTemplate {
    List(Box::new(element))
}

fn either(left: TypeTemplate, right: TypeTemplate) -> TypeTemplate {
    Or(Box::new(left), Box::new(right))
}

fn compound_list(key: TypeTemplate, value: TypeTemplate) -> TypeTemplate {
    CompoundList(Box::new(key), Box::new(value))
}

fn fields(fields: Vec<(&'static str, TypeTemplate)>) -> TypeTemplate {
    Fields {
        optional: false,
        fields,
        tail: None,
    }
}

fn optional_fields(fields: Vec<(&'static str, TypeTemplate)>) -> TypeTemplate {
    Fields {
        optional: true,
        fields,
        tail: None,
    }
}

pub(super) fn changes() -> BTreeMap<SchemaVersion, Changes> {
    BTreeMap::from([
        (SchemaVersion::new(2218, 0), baseline::baseline()),
        (
            SchemaVersion::new(2501, 0),
            Changes {
                block_entities: BTreeMap::from([
                    (
                        "minecraft:blast_furnace",
                        Some(optional_fields(vec![
                            ("Items", list(Ref("item_stack"))),
                            ("CustomName", Ref("text_component")),
                            ("RecipesUsed", compound_list(Ref("recipe"), Int)),
                        ])),
                    ),
                    (
                        "minecraft:furnace",
                        Some(optional_fields(vec![
                            ("Items", list(Ref("item_stack"))),
                            ("CustomName", Ref("text_component")),
                            ("RecipesUsed", compound_list(Ref("recipe"), Int)),
                        ])),
                    ),
                    (
                        "minecraft:smoker",
                        Some(optional_fields(vec![
                            ("Items", list(Ref("item_stack"))),
                            ("CustomName", Ref("text_component")),
                            ("RecipesUsed", compound_list(Ref("recipe"), Int)),
                        ])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2502, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:hoglin", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2505, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:piglin",
                    Some(optional_fields(vec![(
                        "Inventory",
                        list(Ref("item_stack")),
                    )])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2509, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:zombie_pigman", None),
                    ("minecraft:zombified_piglin", Some(Remainder)),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2511, 1),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:potion",
                    Some(optional_fields(vec![("Item", Ref("item_stack"))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2519, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:strider", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2522, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:zoglin", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2551, 0),
            Changes {
                types: BTreeMap::from([(
                    "world_gen_settings",
                    TypeRegistration {
                        recursive: false,
                        template: fields(vec![(
                            "dimensions",
                            compound_list(
                                NamespacedString,
                                fields(vec![(
                                    "generator",
                                    TaggedChoice {
                                        tag: "type",
                                        key: Box::new(String),
                                        choices: BTreeMap::from([
                                            ("minecraft:debug", Remainder),
                                            (
                                                "minecraft:flat",
                                                optional_fields(vec![(
                                                    "settings",
                                                    optional_fields(vec![
                                                        ("biome", Ref("biome")),
                                                        (
                                                            "layers",
                                                            list(optional_fields(vec![(
                                                                "block",
                                                                Ref("block_name"),
                                                            )])),
                                                        ),
                                                    ]),
                                                )]),
                                            ),
                                            (
                                                "minecraft:noise",
                                                optional_fields(vec![
                                                    (
                                                        "biome_source",
                                                        TaggedChoice {
                                                            tag: "type",
                                                            key: Box::new(String),
                                                            choices: BTreeMap::from([
                                                                (
                                                                    "minecraft:checkerboard",
                                                                    fields(vec![(
                                                                        "biomes",
                                                                        list(Ref("biome")),
                                                                    )]),
                                                                ),
                                                                (
                                                                    "minecraft:fixed",
                                                                    fields(vec![(
                                                                        "biome",
                                                                        Ref("biome"),
                                                                    )]),
                                                                ),
                                                                (
                                                                    "minecraft:multi_noise",
                                                                    list(fields(vec![(
                                                                        "biome",
                                                                        Ref("biome"),
                                                                    )])),
                                                                ),
                                                                ("minecraft:the_end", Remainder),
                                                                (
                                                                    "minecraft:vanilla_layered",
                                                                    Remainder,
                                                                ),
                                                            ]),
                                                        },
                                                    ),
                                                    (
                                                        "settings",
                                                        either(
                                                            String,
                                                            optional_fields(vec![
                                                                (
                                                                    "default_block",
                                                                    Ref("block_name"),
                                                                ),
                                                                (
                                                                    "default_fluid",
                                                                    Ref("block_name"),
                                                                ),
                                                            ]),
                                                        ),
                                                    ),
                                                ]),
                                            ),
                                        ]),
                                    },
                                )]),
                            ),
                        )]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2568, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:piglin_brute", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2571, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:goat", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2684, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:sculk_sensor",
                    Some(optional_fields(vec![(
                        "listener",
                        optional_fields(vec![(
                            "event",
                            optional_fields(vec![("game_event", Ref("game_event_name"))]),
                        )]),
                    )])),
                )]),
                types: BTreeMap::from([(
                    "game_event_name",
                    TypeRegistration {
                        recursive: false,
                        template: NamespacedString,
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2686, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:axolotl", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2688, 0),
            Changes {
                entities: BTreeMap::from([
                    (
                        "minecraft:glow_item_frame",
                        Some(optional_fields(vec![("Item", Ref("item_stack"))])),
                    ),
                    ("minecraft:glow_squid", Some(Remainder)),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2704, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:goat", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2707, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:marker", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2831, 0),
            Changes {
                types: BTreeMap::from([(
                    "untagged_spawner",
                    TypeRegistration {
                        recursive: true,
                        template: optional_fields(vec![
                            (
                                "SpawnPotentials",
                                list(fields(vec![(
                                    "data",
                                    fields(vec![("entity", Ref("entity_tree"))]),
                                )])),
                            ),
                            ("SpawnData", fields(vec![("entity", Ref("entity_tree"))])),
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2832, 0),
            Changes {
                types: BTreeMap::from([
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
                                        list(optional_fields(vec![
                                            (
                                                "biomes",
                                                optional_fields(vec![(
                                                    "palette",
                                                    list(Ref("biome")),
                                                )]),
                                            ),
                                            (
                                                "block_states",
                                                optional_fields(vec![(
                                                    "palette",
                                                    list(Ref("block_state")),
                                                )]),
                                            ),
                                        ])),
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
                        "multi_noise_biome_source_parameter_list",
                        TypeRegistration {
                            recursive: false,
                            template: NamespacedString,
                        },
                    ),
                    (
                        "world_gen_settings",
                        TypeRegistration {
                            recursive: false,
                            template: fields(vec![(
                                "dimensions",
                                compound_list(
                                    NamespacedString,
                                    fields(vec![(
                                        "generator",
                                        TaggedChoice {
                                            tag: "type",
                                            key: Box::new(String),
                                            choices: BTreeMap::from([
                                                ("minecraft:debug", Remainder),
                                                (
                                                    "minecraft:flat",
                                                    optional_fields(vec![(
                                                        "settings",
                                                        optional_fields(vec![
                                                            ("biome", Ref("biome")),
                                                            (
                                                                "layers",
                                                                list(optional_fields(vec![(
                                                                    "block",
                                                                    Ref("block_name"),
                                                                )])),
                                                            ),
                                                        ]),
                                                    )]),
                                                ),
                                                (
                                                    "minecraft:noise",
                                                    optional_fields(vec![
                                                        (
                                                            "biome_source",
                                                            TaggedChoice {
                                                                tag: "type",
                                                                key: Box::new(String),
                                                                choices: BTreeMap::from([
                                                                    (
                                                                        "minecraft:checkerboard",
                                                                        fields(vec![(
                                                                            "biomes",
                                                                            list(Ref("biome")),
                                                                        )]),
                                                                    ),
                                                                    (
                                                                        "minecraft:fixed",
                                                                        fields(vec![(
                                                                            "biome",
                                                                            Ref("biome"),
                                                                        )]),
                                                                    ),
                                                                    (
                                                                        "minecraft:multi_noise",
                                                                        either(
                                                                            fields(vec![(
                                                                                "preset",
                                                                                Ref(
                                                                                    "multi_noise_biome_source_parameter_list",
                                                                                ),
                                                                            )]),
                                                                            list(fields(vec![(
                                                                                "biome",
                                                                                Ref("biome"),
                                                                            )])),
                                                                        ),
                                                                    ),
                                                                    (
                                                                        "minecraft:the_end",
                                                                        Remainder,
                                                                    ),
                                                                ]),
                                                            },
                                                        ),
                                                        (
                                                            "settings",
                                                            either(
                                                                String,
                                                                optional_fields(vec![
                                                                    (
                                                                        "default_block",
                                                                        Ref("block_name"),
                                                                    ),
                                                                    (
                                                                        "default_fluid",
                                                                        Ref("block_name"),
                                                                    ),
                                                                ]),
                                                            ),
                                                        ),
                                                    ]),
                                                ),
                                            ]),
                                        },
                                    )]),
                                ),
                            )]),
                        },
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(2842, 0),
            Changes {
                types: BTreeMap::from([(
                    "chunk",
                    TypeRegistration {
                        recursive: false,
                        template: optional_fields(vec![
                            ("entities", list(Ref("entity_tree"))),
                            (
                                "block_entities",
                                list(either(Ref("block_entity"), Remainder)),
                            ),
                            ("block_ticks", list(fields(vec![("i", Ref("block_name"))]))),
                            (
                                "sections",
                                list(optional_fields(vec![
                                    (
                                        "biomes",
                                        optional_fields(vec![("palette", list(Ref("biome")))]),
                                    ),
                                    (
                                        "block_states",
                                        optional_fields(vec![(
                                            "palette",
                                            list(Ref("block_state")),
                                        )]),
                                    ),
                                ])),
                            ),
                            (
                                "structures",
                                optional_fields(vec![(
                                    "starts",
                                    compound_list(String, Ref("structure_feature")),
                                )]),
                            ),
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3076, 0),
            Changes {
                block_entities: BTreeMap::from([("minecraft:sculk_catalyst", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3078, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:frog", Some(Remainder)),
                    ("minecraft:tadpole", Some(Remainder)),
                ]),
                block_entities: BTreeMap::from([(
                    "minecraft:sculk_shrieker",
                    Some(optional_fields(vec![(
                        "listener",
                        optional_fields(vec![(
                            "event",
                            optional_fields(vec![("game_event", Ref("game_event_name"))]),
                        )]),
                    )])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3081, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:warden",
                    Some(optional_fields(vec![(
                        "listener",
                        optional_fields(vec![(
                            "event",
                            optional_fields(vec![("game_event", Ref("game_event_name"))]),
                        )]),
                    )])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3082, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:chest_boat",
                    Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3083, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:allay",
                    Some(optional_fields(vec![
                        ("Inventory", list(Ref("item_stack"))),
                        (
                            "listener",
                            optional_fields(vec![(
                                "event",
                                optional_fields(vec![("game_event", Ref("game_event_name"))]),
                            )]),
                        ),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3202, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:hanging_sign",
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
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3203, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:camel", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3204, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:chiseled_bookshelf",
                    Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3325, 0),
            Changes {
                entities: BTreeMap::from([
                    (
                        "minecraft:block_display",
                        Some(optional_fields(vec![("block_state", Ref("block_state"))])),
                    ),
                    (
                        "minecraft:item_display",
                        Some(optional_fields(vec![("item", Ref("item_stack"))])),
                    ),
                    (
                        "minecraft:text_display",
                        Some(optional_fields(vec![("text", Ref("text_component"))])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3326, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:sniffer", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3327, 0),
            Changes {
                block_entities: BTreeMap::from([
                    (
                        "minecraft:decorated_pot",
                        Some(optional_fields(vec![
                            ("shards", list(Ref("item_name"))),
                            ("item", Ref("item_stack")),
                        ])),
                    ),
                    (
                        "minecraft:suspicious_sand",
                        Some(optional_fields(vec![("item", Ref("item_stack"))])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3328, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:interaction", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3438, 0),
            Changes {
                block_entities: BTreeMap::from([
                    (
                        "minecraft:brushable_block",
                        Some(optional_fields(vec![("item", Ref("item_stack"))])),
                    ),
                    ("minecraft:calibrated_sculk_sensor", Some(Remainder)),
                    ("minecraft:suspicious_sand", None),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3439, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:sign",
                    Some(optional_fields(vec![
                        (
                            "front_text",
                            optional_fields(vec![
                                ("messages", list(Ref("text_component"))),
                                ("filtered_messages", list(Ref("text_component"))),
                            ]),
                        ),
                        (
                            "back_text",
                            optional_fields(vec![
                                ("messages", list(Ref("text_component"))),
                                ("filtered_messages", list(Ref("text_component"))),
                            ]),
                        ),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3439, 1),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:hanging_sign",
                    Some(optional_fields(vec![
                        (
                            "front_text",
                            optional_fields(vec![
                                ("messages", list(Ref("text_component"))),
                                ("filtered_messages", list(Ref("text_component"))),
                            ]),
                        ),
                        (
                            "back_text",
                            optional_fields(vec![
                                ("messages", list(Ref("text_component"))),
                                ("filtered_messages", list(Ref("text_component"))),
                            ]),
                        ),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3448, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:decorated_pot",
                    Some(optional_fields(vec![
                        ("sherds", list(Ref("item_name"))),
                        ("item", Ref("item_stack")),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3682, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:crafter",
                    Some(optional_fields(vec![
                        ("Items", list(Ref("item_stack"))),
                        ("CustomName", Ref("text_component")),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3683, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:tnt",
                    Some(optional_fields(vec![("block_state", Ref("block_state"))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3685, 0),
            Changes {
                entities: BTreeMap::from([
                    (
                        "minecraft:arrow",
                        Some(optional_fields(vec![
                            ("inBlockState", Ref("block_state")),
                            ("item", Ref("item_stack")),
                        ])),
                    ),
                    (
                        "minecraft:spectral_arrow",
                        Some(optional_fields(vec![
                            ("inBlockState", Ref("block_state")),
                            ("item", Ref("item_stack")),
                        ])),
                    ),
                    (
                        "minecraft:trident",
                        Some(optional_fields(vec![
                            ("inBlockState", Ref("block_state")),
                            ("item", Ref("item_stack")),
                        ])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3689, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:breeze", Some(Remainder)),
                    ("minecraft:breeze_wind_charge", Some(Remainder)),
                    ("minecraft:wind_charge", Some(Remainder)),
                ]),
                block_entities: BTreeMap::from([(
                    "minecraft:trial_spawner",
                    Some(optional_fields(vec![
                        (
                            "spawn_potentials",
                            list(fields(vec![(
                                "data",
                                fields(vec![("entity", Ref("entity_tree"))]),
                            )])),
                        ),
                        ("spawn_data", fields(vec![("entity", Ref("entity_tree"))])),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3799, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:armadillo", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3807, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:vault",
                    Some(optional_fields(vec![
                        (
                            "config",
                            optional_fields(vec![("key_item", Ref("item_stack"))]),
                        ),
                        (
                            "server_data",
                            optional_fields(vec![("items_to_eject", list(Ref("item_stack")))]),
                        ),
                        (
                            "shared_data",
                            optional_fields(vec![("display_item", Ref("item_stack"))]),
                        ),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3808, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:horse",
                    Some(optional_fields(vec![("SaddleItem", Ref("item_stack"))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3808, 1),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:llama",
                    Some(optional_fields(vec![
                        ("Items", list(Ref("item_stack"))),
                        ("SaddleItem", Ref("item_stack")),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3808, 2),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:trader_llama",
                    Some(optional_fields(vec![
                        ("Items", list(Ref("item_stack"))),
                        ("SaddleItem", Ref("item_stack")),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3813, 0),
            Changes {
                types: BTreeMap::from([(
                    "saved_data/map_data",
                    TypeRegistration {
                        recursive: false,
                        template: optional_fields(vec![(
                            "data",
                            optional_fields(vec![(
                                "banners",
                                list(optional_fields(vec![("name", Ref("text_component"))])),
                            )]),
                        )]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3816, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:bogged", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3818, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:beehive",
                    Some(optional_fields(vec![(
                        "bees",
                        list(optional_fields(vec![("entity_data", Ref("entity_tree"))])),
                    )])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3818, 3),
            Changes {
                types: BTreeMap::from([(
                    "data_components",
                    TypeRegistration {
                        recursive: true,
                        template: optional_fields(vec![
                            (
                                "minecraft:bees",
                                list(optional_fields(vec![("entity_data", Ref("entity_tree"))])),
                            ),
                            ("minecraft:block_entity_data", Ref("block_entity")),
                            ("minecraft:bundle_contents", list(Ref("item_stack"))),
                            (
                                "minecraft:can_break",
                                optional_fields(vec![(
                                    "predicates",
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                )]),
                            ),
                            (
                                "minecraft:can_place_on",
                                optional_fields(vec![(
                                    "predicates",
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                )]),
                            ),
                            ("minecraft:charged_projectiles", list(Ref("item_stack"))),
                            (
                                "minecraft:container",
                                list(optional_fields(vec![("item", Ref("item_stack"))])),
                            ),
                            ("minecraft:entity_data", Ref("entity_tree")),
                            ("minecraft:pot_decorations", list(Ref("item_name"))),
                            (
                                "minecraft:food",
                                optional_fields(vec![("using_converts_to", Ref("item_stack"))]),
                            ),
                            ("minecraft:custom_name", Ref("text_component")),
                            ("minecraft:item_name", Ref("text_component")),
                            ("minecraft:lore", list(Ref("text_component"))),
                            (
                                "minecraft:written_book_content",
                                optional_fields(vec![(
                                    "pages",
                                    list(either(
                                        optional_fields(vec![
                                            ("raw", Ref("text_component")),
                                            ("filtered", Ref("text_component")),
                                        ]),
                                        Ref("text_component"),
                                    )),
                                )]),
                            ),
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3818, 4),
            Changes {
                types: BTreeMap::from([(
                    "particle",
                    TypeRegistration {
                        recursive: true,
                        template: optional_fields(vec![
                            ("item", Ref("item_stack")),
                            ("block_state", Ref("block_state")),
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3818, 5),
            Changes {
                types: BTreeMap::from([(
                    "item_stack",
                    TypeRegistration {
                        recursive: true,
                        template: Hook {
                            template: Box::new(optional_fields(vec![
                                ("id", Ref("item_name")),
                                ("components", Ref("data_components")),
                            ])),
                            before_read: SchemaHook::UnpackPlainItemId,
                            after_write: SchemaHook::Identity,
                        },
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3825, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:ominous_item_spawner",
                    Some(optional_fields(vec![("item", Ref("item_stack"))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(3938, 0),
            Changes {
                entities: BTreeMap::from([
                    (
                        "minecraft:arrow",
                        Some(optional_fields(vec![
                            ("inBlockState", Ref("block_state")),
                            ("item", Ref("item_stack")),
                            ("weapon", Ref("item_stack")),
                        ])),
                    ),
                    (
                        "minecraft:spectral_arrow",
                        Some(optional_fields(vec![
                            ("inBlockState", Ref("block_state")),
                            ("item", Ref("item_stack")),
                            ("weapon", Ref("item_stack")),
                        ])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4059, 0),
            Changes {
                types: BTreeMap::from([(
                    "data_components",
                    TypeRegistration {
                        recursive: true,
                        template: optional_fields(vec![
                            (
                                "minecraft:bees",
                                list(optional_fields(vec![("entity_data", Ref("entity_tree"))])),
                            ),
                            ("minecraft:block_entity_data", Ref("block_entity")),
                            ("minecraft:bundle_contents", list(Ref("item_stack"))),
                            (
                                "minecraft:can_break",
                                optional_fields(vec![(
                                    "predicates",
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                )]),
                            ),
                            (
                                "minecraft:can_place_on",
                                optional_fields(vec![(
                                    "predicates",
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                )]),
                            ),
                            ("minecraft:charged_projectiles", list(Ref("item_stack"))),
                            (
                                "minecraft:container",
                                list(optional_fields(vec![("item", Ref("item_stack"))])),
                            ),
                            ("minecraft:entity_data", Ref("entity_tree")),
                            ("minecraft:pot_decorations", list(Ref("item_name"))),
                            ("minecraft:custom_name", Ref("text_component")),
                            ("minecraft:item_name", Ref("text_component")),
                            ("minecraft:lore", list(Ref("text_component"))),
                            (
                                "minecraft:written_book_content",
                                optional_fields(vec![(
                                    "pages",
                                    list(either(
                                        optional_fields(vec![
                                            ("raw", Ref("text_component")),
                                            ("filtered", Ref("text_component")),
                                        ]),
                                        Ref("text_component"),
                                    )),
                                )]),
                            ),
                            ("minecraft:use_remainder", Ref("item_stack")),
                            (
                                "minecraft:equippable",
                                optional_fields(vec![(
                                    "allowed_entities",
                                    either(Ref("entity_name"), list(Ref("entity_name"))),
                                )]),
                            ),
                            ("minecraft:sulfur_cube_content", Ref("item_stack")),
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4067, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:acacia_boat", Some(Remainder)),
                    (
                        "minecraft:acacia_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    (
                        "minecraft:bamboo_chest_raft",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:bamboo_raft", Some(Remainder)),
                    ("minecraft:birch_boat", Some(Remainder)),
                    (
                        "minecraft:birch_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:boat", None),
                    ("minecraft:cherry_boat", Some(Remainder)),
                    (
                        "minecraft:cherry_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:chest_boat", None),
                    ("minecraft:dark_oak_boat", Some(Remainder)),
                    (
                        "minecraft:dark_oak_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:jungle_boat", Some(Remainder)),
                    (
                        "minecraft:jungle_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:mangrove_boat", Some(Remainder)),
                    (
                        "minecraft:mangrove_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:oak_boat", Some(Remainder)),
                    (
                        "minecraft:oak_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:spruce_boat", Some(Remainder)),
                    (
                        "minecraft:spruce_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4070, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:pale_oak_boat", Some(Remainder)),
                    (
                        "minecraft:pale_oak_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4071, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:creaking", Some(Remainder)),
                    ("minecraft:creaking_transient", Some(Remainder)),
                ]),
                block_entities: BTreeMap::from([("minecraft:creaking_heart", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4290, 0),
            Changes {
                types: BTreeMap::from([(
                    "text_component",
                    TypeRegistration {
                        recursive: true,
                        template: either(
                            either(String, list(Ref("text_component"))),
                            optional_fields(vec![
                                ("extra", list(Ref("text_component"))),
                                ("separator", Ref("text_component")),
                                (
                                    "hoverEvent",
                                    TaggedChoice {
                                        tag: "action",
                                        key: Box::new(String),
                                        choices: BTreeMap::from([
                                            (
                                                "show_entity",
                                                optional_fields(vec![
                                                    ("type", Ref("entity_name")),
                                                    ("name", Ref("text_component")),
                                                ]),
                                            ),
                                            (
                                                "show_item",
                                                optional_fields(vec![(
                                                    "contents",
                                                    either(Ref("item_stack"), Ref("item_name")),
                                                )]),
                                            ),
                                            (
                                                "show_text",
                                                optional_fields(vec![(
                                                    "contents",
                                                    Ref("text_component"),
                                                )]),
                                            ),
                                        ]),
                                    },
                                ),
                            ]),
                        ),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4292, 0),
            Changes {
                types: BTreeMap::from([(
                    "text_component",
                    TypeRegistration {
                        recursive: true,
                        template: either(
                            either(String, list(Ref("text_component"))),
                            optional_fields(vec![
                                ("extra", list(Ref("text_component"))),
                                ("separator", Ref("text_component")),
                                (
                                    "hover_event",
                                    TaggedChoice {
                                        tag: "action",
                                        key: Box::new(String),
                                        choices: BTreeMap::from([
                                            (
                                                "show_entity",
                                                optional_fields(vec![
                                                    ("id", Ref("entity_name")),
                                                    ("name", Ref("text_component")),
                                                ]),
                                            ),
                                            ("show_item", Ref("item_stack")),
                                            (
                                                "show_text",
                                                optional_fields(vec![(
                                                    "value",
                                                    Ref("text_component"),
                                                )]),
                                            ),
                                        ]),
                                    },
                                ),
                            ]),
                        ),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4300, 0),
            Changes {
                entities: BTreeMap::from([
                    (
                        "minecraft:donkey",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:horse", Some(Remainder)),
                    (
                        "minecraft:llama",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    (
                        "minecraft:mule",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:skeleton_horse", Some(Remainder)),
                    (
                        "minecraft:trader_llama",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                    ("minecraft:zombie_horse", Some(Remainder)),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4301, 0),
            Changes {
                types: BTreeMap::from([(
                    "entity_equipment",
                    TypeRegistration {
                        recursive: true,
                        template: Optional(Box::new(Field(
                            "equipment",
                            Box::new(optional_fields(vec![
                                ("mainhand", Ref("item_stack")),
                                ("offhand", Ref("item_stack")),
                                ("feet", Ref("item_stack")),
                                ("legs", Ref("item_stack")),
                                ("chest", Ref("item_stack")),
                                ("head", Ref("item_stack")),
                                ("body", Ref("item_stack")),
                                ("saddle", Ref("item_stack")),
                            ])),
                        ))),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4302, 0),
            Changes {
                block_entities: BTreeMap::from([
                    ("minecraft:test_block", Some(Remainder)),
                    (
                        "minecraft:test_instance_block",
                        Some(optional_fields(vec![
                            (
                                "data",
                                optional_fields(vec![("error_message", Ref("text_component"))]),
                            ),
                            (
                                "errors",
                                list(optional_fields(vec![("text", Ref("text_component"))])),
                            ),
                        ])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4306, 0),
            Changes {
                entities: BTreeMap::from([
                    (
                        "minecraft:lingering_potion",
                        Some(optional_fields(vec![("Item", Ref("item_stack"))])),
                    ),
                    ("minecraft:potion", None),
                    (
                        "minecraft:splash_potion",
                        Some(optional_fields(vec![("Item", Ref("item_stack"))])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4307, 0),
            Changes {
                types: BTreeMap::from([(
                    "data_components",
                    TypeRegistration {
                        recursive: true,
                        template: optional_fields(vec![
                            (
                                "minecraft:bees",
                                list(optional_fields(vec![("entity_data", Ref("entity_tree"))])),
                            ),
                            ("minecraft:block_entity_data", Ref("block_entity")),
                            ("minecraft:bundle_contents", list(Ref("item_stack"))),
                            (
                                "minecraft:can_break",
                                either(
                                    optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )]),
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                ),
                            ),
                            (
                                "minecraft:can_place_on",
                                either(
                                    optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )]),
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                ),
                            ),
                            ("minecraft:charged_projectiles", list(Ref("item_stack"))),
                            (
                                "minecraft:container",
                                list(optional_fields(vec![("item", Ref("item_stack"))])),
                            ),
                            ("minecraft:entity_data", Ref("entity_tree")),
                            ("minecraft:pot_decorations", list(Ref("item_name"))),
                            ("minecraft:custom_name", Ref("text_component")),
                            ("minecraft:item_name", Ref("text_component")),
                            ("minecraft:lore", list(Ref("text_component"))),
                            (
                                "minecraft:written_book_content",
                                optional_fields(vec![(
                                    "pages",
                                    list(either(
                                        optional_fields(vec![
                                            ("raw", Ref("text_component")),
                                            ("filtered", Ref("text_component")),
                                        ]),
                                        Ref("text_component"),
                                    )),
                                )]),
                            ),
                            ("minecraft:use_remainder", Ref("item_stack")),
                            (
                                "minecraft:equippable",
                                optional_fields(vec![(
                                    "allowed_entities",
                                    either(Ref("entity_name"), list(Ref("entity_name"))),
                                )]),
                            ),
                            ("minecraft:sulfur_cube_content", Ref("item_stack")),
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4312, 0),
            Changes {
                types: BTreeMap::from([(
                    "player",
                    TypeRegistration {
                        recursive: false,
                        template: And(vec![
                            Ref("entity_equipment"),
                            optional_fields(vec![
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
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4420, 0),
            Changes {
                entities: BTreeMap::from([(
                    "minecraft:area_effect_cloud",
                    Some(optional_fields(vec![("custom_particle", Ref("particle"))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4421, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:happy_ghast", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4531, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:copper_golem", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4532, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:copper_golem_statue",
                    Some(Remainder),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4533, 0),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:shelf",
                    Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4543, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:mannequin", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4648, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:nautilus", Some(Remainder)),
                    ("minecraft:zombie_nautilus", Some(Remainder)),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4656, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:camel_husk", Some(Remainder)),
                    ("minecraft:parched", Some(Remainder)),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4771, 0),
            Changes {
                types: BTreeMap::from([(
                    "level",
                    TypeRegistration {
                        recursive: false,
                        template: Ref("lightweight_level"),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4881, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:sulfur_cube", Some(Remainder))]),
                block_entities: BTreeMap::from([("minecraft:potent_sulfur", Some(Remainder))]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4885, 0),
            Changes {
                block_entities: BTreeMap::from([("minecraft:bed", None)]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4996, 0),
            Changes {
                types: BTreeMap::from([(
                    "data_components",
                    TypeRegistration {
                        recursive: true,
                        template: optional_fields(vec![
                            (
                                "minecraft:bees",
                                list(optional_fields(vec![("entity_data", Ref("entity_tree"))])),
                            ),
                            ("minecraft:block_entity_data", Ref("block_entity")),
                            ("minecraft:bundle_contents", list(Ref("item_stack"))),
                            (
                                "minecraft:can_break",
                                optional_fields(vec![(
                                    "predicates",
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                )]),
                            ),
                            (
                                "minecraft:can_place_on",
                                optional_fields(vec![(
                                    "predicates",
                                    list(optional_fields(vec![(
                                        "blocks",
                                        either(Ref("block_name"), list(Ref("block_name"))),
                                    )])),
                                )]),
                            ),
                            ("minecraft:charged_projectiles", list(Ref("item_stack"))),
                            (
                                "minecraft:container",
                                list(optional_fields(vec![("item", Ref("item_stack"))])),
                            ),
                            ("minecraft:entity_data", Ref("entity_tree")),
                            (
                                "minecraft:pot_decorations",
                                optional_fields(vec![
                                    ("back", Ref("item_stack")),
                                    ("left", Ref("item_stack")),
                                    ("right", Ref("item_stack")),
                                    ("front", Ref("item_stack")),
                                ]),
                            ),
                            ("minecraft:custom_name", Ref("text_component")),
                            ("minecraft:item_name", Ref("text_component")),
                            ("minecraft:lore", list(Ref("text_component"))),
                            (
                                "minecraft:written_book_content",
                                optional_fields(vec![(
                                    "pages",
                                    list(either(
                                        optional_fields(vec![
                                            ("raw", Ref("text_component")),
                                            ("filtered", Ref("text_component")),
                                        ]),
                                        Ref("text_component"),
                                    )),
                                )]),
                            ),
                            ("minecraft:use_remainder", Ref("item_stack")),
                            (
                                "minecraft:equippable",
                                optional_fields(vec![(
                                    "allowed_entities",
                                    either(Ref("entity_name"), list(Ref("entity_name"))),
                                )]),
                            ),
                            ("minecraft:sulfur_cube_content", Ref("item_stack")),
                        ]),
                    },
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4996, 1),
            Changes {
                block_entities: BTreeMap::from([(
                    "minecraft:decorated_pot",
                    Some(optional_fields(vec![
                        (
                            "sherds",
                            optional_fields(vec![
                                ("back", Ref("item_stack")),
                                ("left", Ref("item_stack")),
                                ("right", Ref("item_stack")),
                                ("front", Ref("item_stack")),
                            ]),
                        ),
                        ("item", Ref("item_stack")),
                    ])),
                )]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(4997, 0),
            Changes {
                entities: BTreeMap::from([
                    ("minecraft:poplar_boat", Some(Remainder)),
                    (
                        "minecraft:poplar_chest_boat",
                        Some(optional_fields(vec![("Items", list(Ref("item_stack")))])),
                    ),
                ]),
                ..Changes::default()
            },
        ),
        (
            SchemaVersion::new(5000, 0),
            Changes {
                entities: BTreeMap::from([("minecraft:cushion", Some(Remainder))]),
                ..Changes::default()
            },
        ),
    ])
}
