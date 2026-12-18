//! Regression fixtures captured from the Canvas JVM rewrites.
use super::{D, DataFix, Target, find};

#[test]
fn numeric() {
    let mut actual = D::compound([("id", D::Short(276)), ("Count", D::Byte(1))]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("id", D::string("minecraft:diamond_sword")),
    ]);
    find("ItemIdFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn unknown() {
    let mut actual = D::compound([("id", D::Int(9999)), ("Count", D::Byte(1))]);
    let expected = D::compound([("Count", D::Byte(1)), ("id", D::string("minecraft:air"))]);
    find("ItemIdFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn egg() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:spawn_egg")),
        ("Count", D::Byte(1)),
        ("Damage", D::Short(346)),
        (
            "tag",
            D::compound([(
                "EntityTag",
                D::compound([("id", D::string("Cow")), ("Health", D::Short(4))]),
            )]),
        ),
    ]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("Damage", D::Short(0)),
        ("id", D::string("minecraft:spawn_egg")),
        (
            "tag",
            D::compound([(
                "EntityTag",
                D::compound([("Health", D::Short(4)), ("id", D::string("Pig"))]),
            )]),
        ),
    ]);
    find("ItemSpawnEggFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn egg_missing() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:spawn_egg")),
        ("Count", D::Byte(1)),
        ("Damage", D::Short(383)),
    ]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("Damage", D::Short(0)),
        ("id", D::string("minecraft:spawn_egg")),
    ]);
    find("ItemSpawnEggFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn water() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:tipped_arrow")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([("Potion", D::Int(34)), ("extra", D::Int(1))]),
        ),
    ]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("id", D::string("minecraft:tipped_arrow")),
        (
            "tag",
            D::compound([
                ("Potion", D::string("minecraft:water")),
                ("extra", D::Int(1)),
            ]),
        ),
    ]);
    find("ItemWaterPotionFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn components() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:diamond_sword")),
        ("Count", D::Byte(3)),
        ("slot", D::Byte(10)),
        (
            "tag",
            D::compound([
                ("Damage", D::Int(7)),
                ("RepairCost", D::Int(0)),
                (
                    "Enchantments",
                    D::List(vec![D::compound([
                        ("id", D::string("minecraft:sharpness")),
                        ("lvl", D::Short(256)),
                    ])]),
                ),
                ("HideFlags", D::Int(87)),
                ("Unbreakable", D::Byte(1)),
                (
                    "display",
                    D::compound([
                        ("Name", D::string("{\"text\":\"Edge\"}")),
                        (
                            "Lore",
                            D::List(vec![D::string("\"fine\""), D::string("bad")]),
                        ),
                        ("extra", D::Int(7)),
                    ]),
                ),
                (
                    "CanPlaceOn",
                    D::List(vec![D::string(
                        "#minecraft:fences[waterlogged=false]{foo:1}",
                    )]),
                ),
                (
                    "AttributeModifiers",
                    D::List(vec![D::compound([
                        (
                            "AttributeName",
                            D::string("minecraft:generic.attack_damage"),
                        ),
                        ("Operation", D::Int(2)),
                        ("Amount", D::double(4.0)),
                    ])]),
                ),
                ("CustomThing", D::Int(1)),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([
                (
                    "minecraft:attribute_modifiers",
                    D::compound([
                        (
                            "modifiers",
                            D::List(vec![D::compound([
                                ("amount", D::double(4.0)),
                                ("name", D::string("")),
                                ("operation", D::string("add_multiplied_total")),
                                ("type", D::string("minecraft:generic.attack_damage")),
                            ])]),
                        ),
                        ("show_in_tooltip", D::Byte(0)),
                    ]),
                ),
                (
                    "minecraft:can_place_on",
                    D::compound([
                        (
                            "predicates",
                            D::List(vec![D::compound([
                                ("blocks", D::string("#minecraft:fences")),
                                ("nbt", D::string("{foo:1}")),
                                ("state", D::compound([("waterlogged", D::string("false"))])),
                            ])]),
                        ),
                        ("show_in_tooltip", D::Byte(0)),
                    ]),
                ),
                (
                    "minecraft:custom_data",
                    D::compound([
                        ("CustomThing", D::Int(1)),
                        ("display", D::compound([("extra", D::Int(7))])),
                    ]),
                ),
                ("minecraft:custom_name", D::string("{\"text\":\"Edge\"}")),
                ("minecraft:damage", D::Int(7)),
                (
                    "minecraft:dyed_color",
                    D::compound([("rgb", D::Int(10511680)), ("show_in_tooltip", D::Byte(0))]),
                ),
                (
                    "minecraft:enchantments",
                    D::compound([
                        (
                            "levels",
                            D::compound([("minecraft:sharpness", D::Int(255))]),
                        ),
                        ("show_in_tooltip", D::Byte(0)),
                    ]),
                ),
                ("minecraft:lore", D::List(vec![D::string("\"fine\"")])),
                (
                    "minecraft:unbreakable",
                    D::compound([("show_in_tooltip", D::Byte(0))]),
                ),
            ]),
        ),
        ("count", D::Int(3)),
        ("id", D::string("minecraft:diamond_sword")),
        ("slot", D::Byte(10)),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn written() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:written_book")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([
                ("title", D::string("Title")),
                ("filtered_title", D::string("Filtered")),
                ("pages", D::List(vec![D::string("one"), D::string("two")])),
                ("filtered_pages", D::compound([("1", D::string("TWO"))])),
                ("generation", D::Int(1)),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([(
                "minecraft:written_book_content",
                D::compound([
                    ("generation", D::Int(1)),
                    (
                        "pages",
                        D::List(vec![
                            D::compound([("raw", D::string("one"))]),
                            D::compound([
                                ("filtered", D::string("TWO")),
                                ("raw", D::string("two")),
                            ]),
                        ]),
                    ),
                    (
                        "title",
                        D::compound([
                            ("filtered", D::string("Filtered")),
                            ("raw", D::string("Title")),
                        ]),
                    ),
                ]),
            )]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:written_book")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn container() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:chest")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([(
                "BlockEntityTag",
                D::compound([
                    ("id", D::string("minecraft:chest")),
                    (
                        "Items",
                        D::List(vec![D::compound([
                            ("Slot", D::Byte(-1)),
                            ("id", D::string("minecraft:stone")),
                            ("Count", D::Byte(4)),
                        ])]),
                    ),
                    ("LootTable", D::string("minecraft:chests/simple_dungeon")),
                    ("LootTableSeed", D::Long(7)),
                    ("Lock", D::string("key")),
                ]),
            )]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([
                (
                    "minecraft:container",
                    D::List(vec![D::compound([
                        (
                            "item",
                            D::compound([
                                ("count", D::Int(4)),
                                ("id", D::string("minecraft:stone")),
                            ]),
                        ),
                        ("slot", D::Int(255)),
                    ])]),
                ),
                (
                    "minecraft:container_loot",
                    D::compound([
                        ("loot_table", D::string("minecraft:chests/simple_dungeon")),
                        ("seed", D::Long(7)),
                    ]),
                ),
                ("minecraft:lock", D::string("key")),
            ]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:chest")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn flat() {
    let mut actual = D::compound([
        ("generatorName", D::string("FLAT")),
        (
            "generatorOptions",
            D::string(
                "3;minecraft:bedrock,3*minecraft:dirt:1,minecraft:wool:14;4;Village(size=2);abc;def",
            ),
        ),
    ]);
    let expected = D::compound([
        ("generatorName", D::string("FLAT")),
        (
            "generatorOptions",
            D::string(
                "minecraft:bedrock,3*minecraft:coarse_dirt,minecraft:red_wool;4;Village(size=2);abc;def",
            ),
        ),
    ]);
    find("LevelFlatGeneratorInfoFix")
        .unwrap()
        .apply(Target::Level, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn legacy() {
    let mut actual = D::compound([
        ("RandomSeed", D::Long(123)),
        ("generatorName", D::string("flat")),
        (
            "generatorOptions",
            D::compound([(
                "layers",
                D::List(vec![D::compound([
                    ("block", D::string("minecraft:stone")),
                    ("height", D::Int(1)),
                ])]),
            )]),
        ),
        (
            "WorldGenSettings",
            D::compound([("RandomSeed", D::Long(1)), ("keep", D::Int(7))]),
        ),
        ("other", D::Int(10)),
    ]);
    let expected = D::compound([
        (
            "WorldGenSettings",
            D::compound([
                ("RandomSeed", D::Long(123)),
                ("generatorName", D::string("flat")),
                (
                    "generatorOptions",
                    D::compound([(
                        "layers",
                        D::List(vec![D::compound([
                            ("block", D::string("minecraft:stone")),
                            ("height", D::Int(1)),
                        ])]),
                    )]),
                ),
                ("keep", D::Int(7)),
            ]),
        ),
        ("other", D::Int(10)),
    ]);
    find("LevelLegacyWorldGenSettingsFix")
        .unwrap()
        .apply(Target::Level, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn stew() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:suspicious_stew")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([(
                "Effects",
                D::List(vec![D::compound([
                    ("EffectId", D::Byte(5)),
                    ("EffectDuration", D::Int(10)),
                ])]),
            )]),
        ),
    ]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("id", D::string("minecraft:suspicious_stew")),
        (
            "tag",
            D::compound([(
                "effects",
                D::List(vec![D::compound([
                    ("duration", D::Int(10)),
                    ("id", D::string("minecraft:strength")),
                ])]),
            )]),
        ),
    ]);
    find("MobEffectIdFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn named() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:painting")),
        ("Motive", D::string("SkullAndRoses")),
        ("Custom", D::Int(1)),
    ]);
    let expected = D::compound([
        ("Custom", D::Int(1)),
        ("Motive", D::string("minecraft:skull_and_roses")),
        ("id", D::string("minecraft:painting")),
    ]);
    find("EntityPaintingMotiveFix")
        .unwrap()
        .apply(Target::Entity, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn named_other() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:armor_stand")),
        ("Motive", D::string("SkullAndRoses")),
    ]);
    let expected = D::compound([
        ("Motive", D::string("SkullAndRoses")),
        ("id", D::string("minecraft:armor_stand")),
    ]);
    find("EntityPaintingMotiveFix")
        .unwrap()
        .apply(Target::Entity, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn dims() {
    let mut actual = D::compound([("seed", D::Long(17)), ("dimensions", D::compound([]))]);
    let expected = D::compound([
        (
            "dimensions",
            D::compound([
                (
                    "minecraft:overworld",
                    D::compound([
                        (
                            "generator",
                            D::compound([
                                (
                                    "biome_source",
                                    D::compound([
                                        ("large_biomes", D::Byte(0)),
                                        ("seed", D::Long(17)),
                                        ("type", D::string("minecraft:vanilla_layered")),
                                    ]),
                                ),
                                ("seed", D::Long(17)),
                                ("settings", D::string("minecraft:overworld")),
                                ("type", D::string("minecraft:noise")),
                            ]),
                        ),
                        ("type", D::string("minecraft:overworld")),
                    ]),
                ),
                (
                    "minecraft:the_end",
                    D::compound([
                        (
                            "generator",
                            D::compound([
                                (
                                    "biome_source",
                                    D::compound([
                                        ("seed", D::Long(17)),
                                        ("type", D::string("minecraft:the_end")),
                                    ]),
                                ),
                                ("seed", D::Long(17)),
                                ("settings", D::string("minecraft:end")),
                                ("type", D::string("minecraft:noise")),
                            ]),
                        ),
                        ("type", D::string("minecraft:the_end")),
                    ]),
                ),
                (
                    "minecraft:the_nether",
                    D::compound([
                        (
                            "generator",
                            D::compound([
                                (
                                    "biome_source",
                                    D::compound([
                                        ("preset", D::string("minecraft:nether")),
                                        ("seed", D::Long(17)),
                                        ("type", D::string("minecraft:multi_noise")),
                                    ]),
                                ),
                                ("seed", D::Long(17)),
                                ("settings", D::string("minecraft:nether")),
                                ("type", D::string("minecraft:noise")),
                            ]),
                        ),
                        ("type", D::string("minecraft:the_nether")),
                    ]),
                ),
            ]),
        ),
        ("seed", D::Long(17)),
    ]);
    find("MissingDimensionFix")
        .unwrap()
        .apply(Target::WorldGenSettings, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn potion_field() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:potion")),
        (
            "Potion",
            D::compound([
                ("id", D::string("minecraft:splash_potion")),
                ("Count", D::Byte(1)),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "Item",
            D::compound([
                ("Count", D::Byte(1)),
                ("id", D::string("minecraft:splash_potion")),
            ]),
        ),
        (
            "Potion",
            D::compound([
                ("Count", D::Byte(1)),
                ("id", D::string("minecraft:splash_potion")),
            ]),
        ),
        ("id", D::string("minecraft:potion")),
    ]);
    find("NamedEntityConvertUncheckedFix")
        .unwrap()
        .apply(Target::Entity, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn hover_item() {
    let mut actual = D::compound([
        ("text", D::string("Thing")),
        (
            "hoverEvent",
            D::compound([
                ("action", D::string("show_item")),
                ("value", D::string("{id:stone}")),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "hoverEvent",
            D::compound([
                ("action", D::string("show_text")),
                (
                    "contents",
                    D::compound([(
                        "text",
                        D::string(
                            "Legacy hoverEvent: {\"action\":\"show_item\",\"value\":\"{id:stone}\"}",
                        ),
                    )]),
                ),
            ]),
        ),
        ("text", D::string("Thing")),
    ]);
    find("LegacyHoverEventFix")
        .unwrap()
        .apply(Target::TextComponent, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn hover_text() {
    let mut actual = D::compound([
        ("text", D::string("Thing")),
        (
            "hoverEvent",
            D::compound([
                ("action", D::string("show_text")),
                ("value", D::compound([("text", D::string("hi"))])),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "hoverEvent",
            D::compound([
                ("action", D::string("show_text")),
                ("contents", D::compound([("text", D::string("hi"))])),
            ]),
        ),
        ("text", D::string("Thing")),
    ]);
    find("LegacyHoverEventFix")
        .unwrap()
        .apply(Target::TextComponent, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn chest_no_id() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:chest")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([(
                "BlockEntityTag",
                D::compound([(
                    "Items",
                    D::List(vec![D::compound([
                        ("Slot", D::Byte(0)),
                        ("id", D::string("minecraft:stone")),
                        ("Count", D::Byte(1)),
                    ])]),
                )]),
            )]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([(
                "minecraft:container",
                D::List(vec![D::compound([
                    (
                        "item",
                        D::compound([("count", D::Int(1)), ("id", D::string("minecraft:stone"))]),
                    ),
                    ("slot", D::Int(0)),
                ])]),
            )]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:chest")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn items_unknown() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:stone")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([
                (
                    "Items",
                    D::List(vec![D::compound([
                        ("id", D::string("minecraft:stone")),
                        ("Count", D::Byte(1)),
                    ])]),
                ),
                (
                    "Custom",
                    D::compound([("id", D::string("minecraft:stone")), ("Count", D::Byte(1))]),
                ),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([(
                "minecraft:custom_data",
                D::compound([
                    (
                        "Custom",
                        D::compound([("Count", D::Byte(1)), ("id", D::string("minecraft:stone"))]),
                    ),
                    (
                        "Items",
                        D::List(vec![D::compound([
                            ("count", D::Int(1)),
                            ("id", D::string("minecraft:stone")),
                        ])]),
                    ),
                ]),
            )]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:stone")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn bundle_plain() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:bundle")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([("Items", D::List(vec![D::string("minecraft:stone")]))]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([(
                "minecraft:bundle_contents",
                D::List(vec![D::compound([
                    ("count", D::Int(1)),
                    ("id", D::string("minecraft:stone")),
                ])]),
            )]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:bundle")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn plain() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:chest")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([(
                "display",
                D::compound([
                    ("Name", D::string("")),
                    (
                        "Lore",
                        D::List(vec![
                            D::string(""),
                            D::string("null garbage"),
                            D::string("true false"),
                            D::string("null"),
                        ]),
                    ),
                ]),
            )]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([
                ("minecraft:custom_name", D::string("")),
                (
                    "minecraft:lore",
                    D::List(vec![
                        D::string(""),
                        D::string("null garbage"),
                        D::string("null"),
                    ]),
                ),
            ]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:chest")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn alias() {
    let mut actual = D::compound([
        ("id", D::string("stone")),
        ("Count", D::Byte(1)),
        ("components", D::compound([("other", D::Int(1))])),
        ("count", D::Int(9)),
        (
            "tag",
            D::compound([
                ("Damage", D::Byte(0)),
                (
                    "BlockStateTag",
                    D::compound([
                        ("lit", D::Byte(2)),
                        ("snowy", D::Int(1)),
                        ("layers", D::double(2.0)),
                    ]),
                ),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([
                (
                    "minecraft:block_state",
                    D::compound([
                        ("layers", D::string("2.0")),
                        ("lit", D::string("true")),
                        ("snowy", D::string("true")),
                    ]),
                ),
                ("minecraft:damage", D::Byte(0)),
            ]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:stone")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn uuid_chunk() {
    let mut actual = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            ("id", D::string("minecraft:wolf")),
            ("UUIDMost", D::Long(4294967297)),
            ("UUIDLeast", D::Long(-2)),
            (
                "OwnerUUID",
                D::string("00000000-0000-0001-0000-000000000002"),
            ),
            ("LoveCauseMost", D::Long(4)),
            ("LoveCauseLeast", D::Long(5)),
            (
                "Leash",
                D::compound([("UUIDMost", D::Long(1)), ("UUIDLeast", D::Long(2))]),
            ),
            (
                "Attributes",
                D::List(vec![D::compound([(
                    "Modifiers",
                    D::List(vec![
                        D::compound([("UUIDMost", D::Long(3)), ("UUIDLeast", D::Long(4))]),
                        D::compound([("UUIDMost", D::Long(0)), ("UUIDLeast", D::Long(1))]),
                    ]),
                )])]),
            ),
        ])]),
    )]);
    let expected = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            (
                "Attributes",
                D::List(vec![D::compound([(
                    "Modifiers",
                    D::List(vec![
                        D::compound([("UUID", D::IntArray(vec![0, 3, 0, 4]))]),
                        D::compound([("UUIDLeast", D::Long(1)), ("UUIDMost", D::Long(0))]),
                    ]),
                )])]),
            ),
            (
                "Leash",
                D::compound([("UUID", D::IntArray(vec![0, 1, 0, 2]))]),
            ),
            ("LoveCause", D::IntArray(vec![0, 4, 0, 5])),
            ("Owner", D::IntArray(vec![0, 1, 0, 2])),
            ("UUID", D::IntArray(vec![1, 1, -1, -2])),
            ("id", D::string("minecraft:wolf")),
        ])]),
    )]);
    if let Some(D::List(entities)) = actual.get_mut("Entities") {
        for entity in entities {
            find("EntityUUIDFix").unwrap().apply(Target::Entity, entity);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn effects_chunk() {
    let mut actual = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            ("id", D::string("minecraft:arrow")),
            (
                "ActiveEffects",
                D::List(vec![D::compound([
                    ("Id", D::Byte(33)),
                    ("Duration", D::Int(50)),
                    (
                        "HiddenEffect",
                        D::compound([("Id", D::Byte(1)), ("ShowParticles", D::Byte(0))]),
                    ),
                ])]),
            ),
            (
                "CustomPotionEffects",
                D::List(vec![D::compound([
                    ("Id", D::Byte(100)),
                    ("Amplifier", D::Byte(2)),
                ])]),
            ),
        ])]),
    )]);
    let expected = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            (
                "active_effects",
                D::List(vec![D::compound([
                    ("duration", D::Int(50)),
                    (
                        "hidden_effect",
                        D::compound([
                            ("id", D::string("minecraft:speed")),
                            ("show_particles", D::Byte(0)),
                        ]),
                    ),
                    ("id", D::string("minecraft:darkness")),
                ])]),
            ),
            (
                "custom_potion_effects",
                D::List(vec![D::compound([("amplifier", D::Byte(2))])]),
            ),
            ("id", D::string("minecraft:arrow")),
        ])]),
    )]);
    if let Some(D::List(entities)) = actual.get_mut("Entities") {
        for entity in entities {
            find("MobEffectIdFix")
                .unwrap()
                .apply(Target::Entity, entity);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn particle_field_tree_chunk() {
    let mut actual = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            ("id", D::string("minecraft:area_effect_cloud")),
            (
                "Particle",
                D::compound([("type", D::string("minecraft:smoke"))]),
            ),
        ])]),
    )]);
    let expected = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            (
                "Particle",
                D::compound([("type", D::string("minecraft:smoke"))]),
            ),
            (
                "custom_particle",
                D::compound([("type", D::string("minecraft:smoke"))]),
            ),
            ("id", D::string("minecraft:area_effect_cloud")),
        ])]),
    )]);
    if let Some(D::List(entities)) = actual.get_mut("Entities") {
        for entity in entities {
            find("NamedEntityConvertUncheckedFix")
                .unwrap()
                .apply(Target::Entity, entity);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn block_names() {
    let mut actual = D::compound([
        ("id", D::string("chest")),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([
                (
                    "BlockEntityTag",
                    D::compound([
                        ("id", D::string("minecraft:shulker_box")),
                        ("Unknown", D::Int(1)),
                    ]),
                ),
                (
                    "CanDestroy",
                    D::List(vec![
                        D::string("stone"),
                        D::string("grass_block"),
                        D::string("stone[a=b]"),
                    ]),
                ),
            ]),
        ),
    ]);
    let expected = D::compound([
        (
            "components",
            D::compound([
                (
                    "minecraft:block_entity_data",
                    D::compound([("Unknown", D::Int(1)), ("id", D::string("minecraft:chest"))]),
                ),
                (
                    "minecraft:can_break",
                    D::compound([(
                        "predicates",
                        D::List(vec![
                            D::compound([("blocks", D::string("minecraft:stone"))]),
                            D::compound([("blocks", D::string("minecraft:grass_block"))]),
                            D::compound([
                                ("blocks", D::string("minecraft:stone")),
                                ("state", D::compound([("a", D::string("b"))])),
                            ]),
                        ]),
                    )]),
                ),
            ]),
        ),
        ("count", D::Int(1)),
        ("id", D::string("minecraft:chest")),
    ]);
    find("ItemStackComponentizationFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn projectile() {
    let mut actual = D::compound([(
        "Entities",
        D::List(vec![
            D::compound([
                ("id", D::string("minecraft:egg")),
                ("owner", D::compound([("M", D::Long(3)), ("L", D::Long(4))])),
            ]),
            D::compound([
                ("id", D::string("minecraft:trident")),
                ("OwnerUUIDMost", D::Long(8)),
                ("OwnerUUIDLeast", D::Long(0)),
            ]),
        ]),
    )]);
    let expected = D::compound([(
        "Entities",
        D::List(vec![
            D::compound([
                ("OwnerUUID", D::IntArray(vec![0, 3, 0, 4])),
                ("id", D::string("minecraft:egg")),
            ]),
            D::compound([("id", D::string("minecraft:trident"))]),
        ]),
    )]);
    if let Some(D::List(entities)) = actual.get_mut("Entities") {
        for entity in entities {
            find("EntityProjectileOwnerFix")
                .unwrap()
                .apply(Target::Entity, entity);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn food() {
    let mut actual = D::compound([(
        "minecraft:food",
        D::compound([
            ("nutrition", D::Int(4)),
            ("eat_seconds", D::float(1.2)),
            (
                "effects",
                D::List(vec![D::compound([
                    (
                        "effect",
                        D::compound([("id", D::string("minecraft:weakness"))]),
                    ),
                    ("probability", D::float(0.5)),
                ])]),
            ),
            (
                "using_converts_to",
                D::compound([("id", D::string("minecraft:bowl")), ("count", D::Int(1))]),
            ),
        ]),
    )]);
    let expected = D::compound([
        (
            "minecraft:consumable",
            D::compound([
                ("consume_seconds", D::float(1.2)),
                (
                    "on_consume_effects",
                    D::List(vec![D::compound([
                        (
                            "effects",
                            D::List(vec![D::compound([("id", D::string("minecraft:weakness"))])]),
                        ),
                        ("probability", D::float(0.5)),
                        ("type", D::string("minecraft:apply_effects")),
                    ])]),
                ),
            ]),
        ),
        ("minecraft:food", D::compound([("nutrition", D::Int(4))])),
        (
            "minecraft:use_remainder",
            D::compound([("count", D::Int(1)), ("id", D::string("minecraft:bowl"))]),
        ),
    ]);
    find("FoodToConsumableFix")
        .unwrap()
        .apply(Target::DataComponents, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn ticket() {
    let mut actual = D::compound([(
        "data",
        D::compound([("Forced", D::LongArray(vec![42, -5]))]),
    )]);
    let expected = D::compound([(
        "data",
        D::compound([(
            "tickets",
            D::List(vec![
                D::compound([
                    ("chunk_pos", D::Long(42)),
                    ("level", D::Int(31)),
                    ("ticks_left", D::Long(0)),
                    ("type", D::string("minecraft:forced")),
                ]),
                D::compound([
                    ("chunk_pos", D::Long(-5)),
                    ("level", D::Int(31)),
                    ("ticks_left", D::Long(0)),
                    ("type", D::string("minecraft:forced")),
                ]),
            ]),
        )]),
    )]);
    find("ForcedChunkToTicketFix")
        .unwrap()
        .apply(Target::Tickets, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn heightmap() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "Heightmaps",
            D::compound([
                ("SOLID", D::LongArray(vec![1])),
                ("RAIN", D::LongArray(vec![2])),
                ("LIGHT", D::LongArray(vec![3])),
                ("LIQUID", D::LongArray(vec![4])),
            ]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([(
            "Heightmaps",
            D::compound([
                ("LIGHT_BLOCKING", D::LongArray(vec![3])),
                ("MOTION_BLOCKING", D::LongArray(vec![2])),
                ("MOTION_BLOCKING_NO_LEAVES", D::LongArray(vec![2])),
                ("OCEAN_FLOOR", D::LongArray(vec![1])),
                ("OCEAN_FLOOR_WG", D::LongArray(vec![1])),
                ("WORLD_SURFACE_WG", D::LongArray(vec![4])),
            ]),
        )]),
    )]);
    find("HeightmapRenamingFix")
        .unwrap()
        .apply(Target::Chunk, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn jigsaw_state() {
    let mut actual = D::compound([
        ("Name", D::string("jigsaw")),
        ("Properties", D::compound([("facing", D::string("down"))])),
    ]);
    let expected = D::compound([
        ("Name", D::string("jigsaw")),
        (
            "Properties",
            D::compound([("orientation", D::string("down_south"))]),
        ),
    ]);
    find("LegacyJigsawRotationFix")
        .unwrap()
        .apply(Target::BlockState, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn flat_options() {
    let mut actual = D::compound([
        ("generatorName", D::string("flat")),
        (
            "generatorOptions",
            D::string(
                "minecraft:bedrock,3*minecraft:coarse_dirt;4;Village(size=3 distance=9),Lake",
            ),
        ),
    ]);
    let expected = D::compound([
        ("generatorName", D::string("flat")),
        (
            "generatorOptions",
            D::compound([
                ("biome", D::string("minecraft:forest")),
                (
                    "layers",
                    D::List(vec![
                        D::compound([
                            ("block", D::string("minecraft:bedrock")),
                            ("height", D::Int(1)),
                        ]),
                        D::compound([
                            ("block", D::string("minecraft:coarse_dirt")),
                            ("height", D::Int(3)),
                        ]),
                    ]),
                ),
                (
                    "structures",
                    D::compound([
                        ("lake", D::compound([])),
                        (
                            "village",
                            D::compound([("distance", D::string("9")), ("size", D::string("3"))]),
                        ),
                    ]),
                ),
            ]),
        ),
    ]);
    find("LevelDataGeneratorOptionsFix")
        .unwrap()
        .apply(Target::Level, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn buffet_options() {
    let mut actual = D::compound([
        ("generatorName", D::string("buffet")),
        (
            "generatorOptions",
            D::string("{chunk_generator:{type:noise,options:{n:3,large:31232123,yes:true}}}"),
        ),
    ]);
    let expected = D::compound([
        ("generatorName", D::string("buffet")),
        (
            "generatorOptions",
            D::compound([(
                "chunk_generator",
                D::compound([
                    (
                        "options",
                        D::compound([
                            ("large", D::Int(31232123)),
                            ("n", D::Byte(3)),
                            ("yes", D::Byte(1)),
                        ]),
                    ),
                    ("type", D::string("noise")),
                ]),
            )]),
        ),
    ]);
    find("LevelDataGeneratorOptionsFix")
        .unwrap()
        .apply(Target::Level, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn map_banner() {
    let mut actual = D::compound([(
        "data",
        D::compound([(
            "banners",
            D::List(vec![D::compound([
                (
                    "Pos",
                    D::compound([("X", D::Int(5)), ("Y", D::Int(-12)), ("Z", D::Int(8))]),
                ),
                ("Color", D::string("white")),
            ])]),
        )]),
    )]);
    let expected = D::compound([(
        "data",
        D::compound([(
            "banners",
            D::List(vec![D::compound([
                ("Color", D::string("white")),
                ("Pos", D::IntArray(vec![5, -12, 8])),
            ])]),
        )]),
    )]);
    find("MapBannerBlockPosFormatFix")
        .unwrap()
        .apply(Target::MapData, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn terrain() {
    let mut actual = D::compound([
        ("Status", D::string("noise")),
        (
            "below_zero_retrogen",
            D::compound([("target_status", D::string("carvers"))]),
        ),
        ("Heightmaps", D::compound([])),
        ("blending_data", D::compound([])),
        (
            "sections",
            D::List(vec![
                D::compound([
                    ("Y", D::Byte(-1)),
                    (
                        "block_states",
                        D::compound([(
                            "palette",
                            D::List(vec![D::compound([("Name", D::string("minecraft:air"))])]),
                        )]),
                    ),
                ]),
                D::compound([
                    ("Y", D::Byte(0)),
                    (
                        "block_states",
                        D::compound([(
                            "palette",
                            D::List(vec![D::compound([("Name", D::string("minecraft:stone"))])]),
                        )]),
                    ),
                ]),
            ]),
        ),
    ]);
    let expected = D::compound([
        ("Status", D::string("minecraft:biomes")),
        (
            "below_zero_retrogen",
            D::compound([("target_status", D::string("minecraft:terrain"))]),
        ),
        (
            "sections",
            D::List(vec![
                D::compound([("Y", D::Byte(-1))]),
                D::compound([
                    ("Y", D::Byte(0)),
                    (
                        "block_states",
                        D::compound([(
                            "palette",
                            D::List(vec![D::compound([("Name", D::string("minecraft:stone"))])]),
                        )]),
                    ),
                ]),
            ]),
        ),
    ]);
    find("MergeTerrainChunkStatusFix")
        .unwrap()
        .apply(Target::Chunk, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn spawner() {
    let mut actual = D::compound([
        ("EntityId", D::string("")),
        ("SpawnData", D::compound([("Health", D::Int(10))])),
        (
            "SpawnPotentials",
            D::List(vec![D::compound([
                ("Type", D::string("Cow")),
                ("Properties", D::compound([("Custom", D::Int(2))])),
                ("Weight", D::Int(1)),
            ])]),
        ),
    ]);
    let expected = D::compound([
        (
            "SpawnData",
            D::compound([("Health", D::Int(10)), ("id", D::string("Pig"))]),
        ),
        (
            "SpawnPotentials",
            D::List(vec![D::compound([
                (
                    "Entity",
                    D::compound([("Custom", D::Int(2)), ("id", D::string("Cow"))]),
                ),
                ("Weight", D::Int(1)),
            ])]),
        ),
        ("id", D::string("MobSpawner")),
    ]);
    find("MobSpawnerEntityIdentifiersFix")
        .unwrap()
        .apply(Target::Spawner, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn village() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "Structures",
            D::compound([
                (
                    "Starts",
                    D::compound([
                        ("Village", D::compound([("id", D::string("Village"))])),
                        (
                            "New_Village",
                            D::compound([("id", D::string("New_Village"))]),
                        ),
                    ]),
                ),
                (
                    "References",
                    D::compound([
                        ("Village", D::LongArray(vec![1])),
                        ("New_Village", D::LongArray(vec![2])),
                        ("Other", D::LongArray(vec![3])),
                    ]),
                ),
            ]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([(
            "Structures",
            D::compound([
                (
                    "References",
                    D::compound([("Other", D::LongArray(vec![3]))]),
                ),
                (
                    "Starts",
                    D::compound([("Village", D::compound([("id", D::string("New_Village"))]))]),
                ),
            ]),
        )]),
    )]);
    find("NewVillageFix")
        .unwrap()
        .apply(Target::Chunk, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn objective() {
    let mut actual = D::compound([
        ("CriteriaName", D::string("health")),
        ("Name", D::string("hp")),
    ]);
    let expected = D::compound([
        ("CriteriaName", D::string("health")),
        ("Name", D::string("hp")),
        ("RenderType", D::string("hearts")),
    ]);
    find("ObjectiveRenderTypeFix")
        .unwrap()
        .apply(Target::Objective, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn banner() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:banner")),
        ("Damage", D::Short(0)),
        ("Count", D::Byte(1)),
        (
            "tag",
            D::compound([("BlockEntityTag", D::compound([("Base", D::Int(14))]))]),
        ),
    ]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("Damage", D::Short(14)),
        ("id", D::string("minecraft:banner")),
        (
            "tag",
            D::compound([(
                "BlockEntityTag",
                D::compound([("Base", D::Int(14)), ("id", D::string("minecraft:banner"))]),
            )]),
        ),
    ]);
    find("ItemBannerColorFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn flatten_damaged() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:diamond_sword")),
        ("Count", D::Byte(1)),
        ("Damage", D::Short(42)),
    ]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("id", D::string("minecraft:diamond_sword")),
        ("tag", D::compound([("Damage", D::Int(42))])),
    ]);
    find("ItemStackTheFlatteningFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn splash() {
    let mut actual = D::compound([
        ("id", D::string("minecraft:potion")),
        ("Count", D::Byte(1)),
        ("Damage", D::Short(16386)),
        ("tag", D::compound([("Unknown", D::Int(12))])),
    ]);
    let expected = D::compound([
        ("Count", D::Byte(1)),
        ("Damage", D::Short(0)),
        ("id", D::string("minecraft:splash_potion")),
        (
            "tag",
            D::compound([
                ("Potion", D::string("minecraft:swiftness")),
                ("Unknown", D::Int(12)),
            ]),
        ),
    ]);
    find("ItemPotionFix")
        .unwrap()
        .apply(Target::ItemStack, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn riding_wrapped() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "Entities",
            D::List(vec![D::compound([
                ("id", D::string("Pig")),
                (
                    "Riding",
                    D::compound([
                        ("id", D::string("Cow")),
                        (
                            "Riding",
                            D::compound([("id", D::string("MinecartRideable"))]),
                        ),
                    ]),
                ),
            ])]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([(
            "Entities",
            D::List(vec![D::compound([
                (
                    "Passengers",
                    D::List(vec![D::compound([
                        (
                            "Passengers",
                            D::List(vec![D::compound([
                                (
                                    "Riding",
                                    D::compound([
                                        (
                                            "Riding",
                                            D::compound([("id", D::string("MinecartRideable"))]),
                                        ),
                                        ("id", D::string("Cow")),
                                    ]),
                                ),
                                ("id", D::string("Pig")),
                            ])]),
                        ),
                        (
                            "Riding",
                            D::compound([("id", D::string("MinecartRideable"))]),
                        ),
                        ("id", D::string("Cow")),
                    ])]),
                ),
                ("id", D::string("MinecartRideable")),
            ])]),
        )]),
    )]);
    if let Some(D::List(values)) = actual.get_mut("Level").and_then(|l| l.get_mut("Entities")) {
        for value in values {
            find("EntityRidingToPassengersFix")
                .unwrap()
                .apply(Target::EntityTree, value);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn chances_wrapped() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "Entities",
            D::List(vec![D::compound([
                ("id", D::string("Pig")),
                (
                    "HandDropChances",
                    D::List(vec![D::float(0.0), D::float(0.0)]),
                ),
                (
                    "ArmorDropChances",
                    D::List(vec![
                        D::float(0.0),
                        D::float(0.0),
                        D::float(1.0),
                        D::float(0.0),
                    ]),
                ),
            ])]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([(
            "Entities",
            D::List(vec![D::compound([
                (
                    "ArmorDropChances",
                    D::List(vec![
                        D::float(0.0),
                        D::float(0.0),
                        D::float(1.0),
                        D::float(0.0),
                    ]),
                ),
                ("id", D::string("Pig")),
            ])]),
        )]),
    )]);
    if let Some(D::List(values)) = actual.get_mut("Level").and_then(|l| l.get_mut("Entities")) {
        for value in values {
            find("EntityRedundantChanceTagsFix")
                .unwrap()
                .apply(Target::Entity, value);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn zombie_wrapped() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "Entities",
            D::List(vec![D::compound([
                ("id", D::string("Zombie")),
                ("ZombieType", D::Int(5)),
            ])]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([(
            "Entities",
            D::List(vec![D::compound([
                ("Profession", D::Int(4)),
                ("id", D::string("ZombieVillager")),
            ])]),
        )]),
    )]);
    if let Some(D::List(values)) = actual.get_mut("Level").and_then(|l| l.get_mut("Entities")) {
        for value in values {
            find("EntityZombieSplitFix")
                .unwrap()
                .apply(Target::Entity, value);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn equipment_wrapped() {
    let mut actual = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            ("id", D::string("minecraft:armor_stand")),
            (
                "ArmorItems",
                D::List(vec![
                    D::compound([
                        ("id", D::string("minecraft:iron_boots")),
                        ("count", D::Int(1)),
                    ]),
                    D::compound([]),
                    D::compound([]),
                    D::compound([]),
                ]),
            ),
            (
                "HandItems",
                D::List(vec![
                    D::compound([]),
                    D::compound([("id", D::string("minecraft:shield")), ("count", D::Int(1))]),
                ]),
            ),
            (
                "saddle",
                D::compound([("id", D::string("minecraft:saddle")), ("count", D::Int(1))]),
            ),
        ])]),
    )]);
    let expected = D::compound([(
        "Entities",
        D::List(vec![D::compound([
            (
                "ArmorItems",
                D::List(vec![
                    D::compound([
                        ("count", D::Int(1)),
                        ("id", D::string("minecraft:iron_boots")),
                    ]),
                    D::compound([]),
                    D::compound([]),
                    D::compound([]),
                ]),
            ),
            (
                "HandItems",
                D::List(vec![
                    D::compound([]),
                    D::compound([("count", D::Int(1)), ("id", D::string("minecraft:shield"))]),
                ]),
            ),
            (
                "equipment",
                D::compound([
                    (
                        "feet",
                        D::compound([
                            ("count", D::Int(1)),
                            ("id", D::string("minecraft:iron_boots")),
                        ]),
                    ),
                    (
                        "offhand",
                        D::compound([("count", D::Int(1)), ("id", D::string("minecraft:shield"))]),
                    ),
                    (
                        "saddle",
                        D::compound([("count", D::Int(1)), ("id", D::string("minecraft:saddle"))]),
                    ),
                ]),
            ),
            ("id", D::string("minecraft:armor_stand")),
            (
                "saddle",
                D::compound([("count", D::Int(1)), ("id", D::string("minecraft:saddle"))]),
            ),
        ])]),
    )]);
    if let Some(D::List(entities)) = actual.get_mut("Entities") {
        for entity in entities {
            find("EquipmentFormatFix")
                .unwrap()
                .apply(Target::Equipment, entity);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn furnace_wrapped() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "TileEntities",
            D::List(vec![D::compound([
                ("id", D::string("minecraft:furnace")),
                ("RecipesUsedSize", D::Int(2)),
                ("RecipeLocation0", D::string("foo")),
                ("RecipeAmount0", D::Int(2)),
                ("RecipeLocation1", D::string("bar")),
                ("RecipeAmount1", D::Int(0)),
            ])]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([(
            "TileEntities",
            D::List(vec![D::compound([
                ("RecipesUsed", D::compound([("minecraft:foo", D::Int(2))])),
                ("id", D::string("minecraft:furnace")),
            ])]),
        )]),
    )]);
    if let Some(D::List(values)) = actual
        .get_mut("Level")
        .and_then(|l| l.get_mut("TileEntities"))
    {
        for value in values {
            find("FurnaceRecipeFix")
                .unwrap()
                .apply(Target::BlockEntity, value);
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn jigsaw_wrapped() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "TileEntities",
            D::List(vec![D::compound([
                ("id", D::string("minecraft:jigsaw")),
                ("attachement_type", D::string("test:foo")),
                ("target_pool", D::string("test:bar")),
            ])]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([(
            "TileEntities",
            D::List(vec![D::compound([
                ("id", D::string("minecraft:jigsaw")),
                ("name", D::string("test:foo")),
                ("pool", D::string("test:bar")),
                ("target", D::string("test:foo")),
            ])]),
        )]),
    )]);
    if let Some(D::List(values)) = actual
        .get_mut("Level")
        .and_then(|l| l.get_mut("TileEntities"))
    {
        for value in values {
            find("JigsawPropertiesFix")
                .unwrap()
                .apply(Target::BlockEntity, value);
        }
    }
    assert_eq!(actual, expected);
}

fn packed(length: usize, words: &[(usize, i64)]) -> D {
    let mut raw = vec![0; length];
    for &(index, word) in words {
        raw[index] = word;
    }
    D::LongArray(raw)
}

#[test]
fn leaves_cross() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "Sections",
            D::List(vec![
                D::compound([
                    ("Y", D::Byte(0)),
                    (
                        "Palette",
                        D::List(vec![
                            D::compound([
                                ("Name", D::string("minecraft:air")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:oak_log")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:oak_leaves")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused0")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused1")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused2")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused3")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused4")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused5")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused6")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused7")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused8")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused9")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused10")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused11")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:unused12")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                        ]),
                    ),
                    ("BlockStates", packed(256, &[(240, 33)])),
                ]),
                D::compound([
                    ("Y", D::Byte(1)),
                    (
                        "Palette",
                        D::List(vec![
                            D::compound([
                                ("Name", D::string("minecraft:air")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:birch_leaves")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:oak_leaves")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                        ]),
                    ),
                    ("BlockStates", packed(256, &[(0, 555819297)])),
                ]),
            ]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([
            (
                "Sections",
                D::List(vec![
                    D::compound([
                        ("BlockStates", packed(320, &[(300, 513)])),
                        (
                            "Palette",
                            D::List(vec![
                                D::compound([
                                    ("Name", D::string("minecraft:air")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:oak_log")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:oak_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("7")),
                                            ("persistent", D::string("true")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused0")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused1")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused2")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused3")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused4")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused5")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused6")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused7")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused8")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused9")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused10")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused11")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:unused12")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("true"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:oak_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("1")),
                                            ("persistent", D::string("true")),
                                        ]),
                                    ),
                                ]),
                            ]),
                        ),
                        ("Y", D::Byte(0)),
                    ]),
                    D::compound([
                        ("BlockStates", packed(256, &[(0, 562521411)])),
                        (
                            "Palette",
                            D::List(vec![
                                D::compound([
                                    ("Name", D::string("minecraft:air")),
                                    (
                                        "Properties",
                                        D::compound([("decayable", D::string("false"))]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:birch_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("7")),
                                            ("persistent", D::string("false")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:oak_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("7")),
                                            ("persistent", D::string("true")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:birch_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("1")),
                                            ("persistent", D::string("false")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:oak_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("2")),
                                            ("persistent", D::string("true")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:birch_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("3")),
                                            ("persistent", D::string("false")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:oak_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("4")),
                                            ("persistent", D::string("true")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:birch_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("5")),
                                            ("persistent", D::string("false")),
                                        ]),
                                    ),
                                ]),
                                D::compound([
                                    ("Name", D::string("minecraft:oak_leaves")),
                                    (
                                        "Properties",
                                        D::compound([
                                            ("distance", D::string("6")),
                                            ("persistent", D::string("true")),
                                        ]),
                                    ),
                                ]),
                            ]),
                        ),
                        ("Y", D::Byte(1)),
                    ]),
                ]),
            ),
            ("UpgradeData", D::compound([("Sides", D::Byte(-127))])),
        ]),
    )]);
    find("LeavesFix").unwrap().apply(Target::Chunk, &mut actual);
    assert_eq!(actual, expected);
}

#[test]
fn leaves_order() {
    let mut actual = D::compound([(
        "Level",
        D::compound([(
            "Sections",
            D::List(vec![D::compound([
                ("Y", D::Byte(0)),
                (
                    "Palette",
                    D::List(vec![
                        D::compound([
                            ("Name", D::string("minecraft:air")),
                            (
                                "Properties",
                                D::compound([("decayable", D::string("false"))]),
                            ),
                        ]),
                        D::compound([
                            ("Name", D::string("minecraft:oak_log")),
                            (
                                "Properties",
                                D::compound([("decayable", D::string("true"))]),
                            ),
                        ]),
                        D::compound([
                            ("Name", D::string("minecraft:oak_leaves")),
                            (
                                "Properties",
                                D::compound([("decayable", D::string("false"))]),
                            ),
                        ]),
                        D::compound([
                            ("Name", D::string("minecraft:birch_leaves")),
                            (
                                "Properties",
                                D::compound([("decayable", D::string("true"))]),
                            ),
                        ]),
                        D::compound([
                            ("Name", D::string("minecraft:spruce_leaves")),
                            (
                                "Properties",
                                D::compound([("decayable", D::string("false"))]),
                            ),
                        ]),
                        D::compound([
                            ("Name", D::string("minecraft:jungle_leaves")),
                            (
                                "Properties",
                                D::compound([("decayable", D::string("true"))]),
                            ),
                        ]),
                    ]),
                ),
                (
                    "BlockStates",
                    packed(
                        256,
                        &[(0, 1441151880758559253), (1, 3), (15, 2305843009213694001)],
                    ),
                ),
            ])]),
        )]),
    )]);
    let expected = D::compound([(
        "Level",
        D::compound([
            (
                "Sections",
                D::List(vec![D::compound([
                    (
                        "BlockStates",
                        packed(
                            256,
                            &[(0, 1585267068834416920), (1, 10), (15, 2305843009213694065)],
                        ),
                    ),
                    (
                        "Palette",
                        D::List(vec![
                            D::compound([
                                ("Name", D::string("minecraft:air")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("false"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:oak_log")),
                                (
                                    "Properties",
                                    D::compound([("decayable", D::string("true"))]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:oak_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("7")),
                                        ("persistent", D::string("true")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:birch_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("7")),
                                        ("persistent", D::string("false")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:spruce_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("7")),
                                        ("persistent", D::string("true")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:jungle_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("7")),
                                        ("persistent", D::string("false")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:spruce_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("1")),
                                        ("persistent", D::string("true")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:birch_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("1")),
                                        ("persistent", D::string("false")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:jungle_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("1")),
                                        ("persistent", D::string("false")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:oak_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("1")),
                                        ("persistent", D::string("true")),
                                    ]),
                                ),
                            ]),
                            D::compound([
                                ("Name", D::string("minecraft:birch_leaves")),
                                (
                                    "Properties",
                                    D::compound([
                                        ("distance", D::string("2")),
                                        ("persistent", D::string("false")),
                                    ]),
                                ),
                            ]),
                        ]),
                    ),
                    ("Y", D::Byte(0)),
                ])]),
            ),
            ("UpgradeData", D::compound([("Sides", D::Byte(-39))])),
        ]),
    )]);
    find("LeavesFix").unwrap().apply(Target::Chunk, &mut actual);
    assert_eq!(actual, expected);
}
