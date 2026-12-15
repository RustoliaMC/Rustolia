use super::schema::Registrations;
use super::{
    ChoiceKeyPolicy, ChoiceRegistry, SchemaDefinition, SchemaHook, SchemaVersion, TypeTemplate,
};
use std::collections::BTreeMap;

mod schedule;
pub use schedule::LEGACY_SCHEMAS;

mod post_flattening;
mod pre_flattening;
mod v1460;
mod v705;
mod v99;

use TypeTemplate::*;

pub(super) fn registrar(version: SchemaVersion) -> Option<fn(&mut Registrations)> {
    Some(match (version.major, version.minor) {
        (99, 0) => v99::v99,
        (100, 0) => pre_flattening::v100,
        (102, 0) => pre_flattening::v102,
        (106, 0) => pre_flattening::v106,
        (107, 0) => pre_flattening::v107,
        (135, 0) => pre_flattening::v135,
        (143, 0) => pre_flattening::v143,
        (501, 0) => pre_flattening::v501,
        (700, 0) => pre_flattening::v700,
        (701, 0) => pre_flattening::v701,
        (702, 0) => pre_flattening::v702,
        (703, 0) => pre_flattening::v703,
        (704, 0) => pre_flattening::v704,
        (705, 0) => v705::v705,
        (808, 0) => pre_flattening::v808,
        (1022, 0) => pre_flattening::v1022,
        (1125, 0) => pre_flattening::v1125,
        (1451, 0) => pre_flattening::v1451,
        (1451, 1) => pre_flattening::v1451_1,
        (1451, 2) => pre_flattening::v1451_2,
        (1451, 3) => pre_flattening::v1451_3,
        (1451, 4) => pre_flattening::v1451_4,
        (1451, 5) => pre_flattening::v1451_5,
        (1451, 6) => pre_flattening::v1451_6,
        (1458, 0) => pre_flattening::v1458,
        (1460, 0) => v1460::v1460,
        (1466, 0) => post_flattening::v1466,
        (1470, 0) => post_flattening::v1470,
        (1481, 0) => post_flattening::v1481,
        (1483, 0) => post_flattening::v1483,
        (1486, 0) => post_flattening::v1486,
        (1488, 0) => post_flattening::v1488,
        (1510, 0) => post_flattening::v1510,
        (1800, 0) => post_flattening::v1800,
        (1801, 0) => post_flattening::v1801,
        (1904, 0) => post_flattening::v1904,
        (1906, 0) => post_flattening::v1906,
        (1909, 0) => post_flattening::v1909,
        (1920, 0) => post_flattening::v1920,
        (1928, 0) => post_flattening::v1928,
        (1929, 0) => post_flattening::v1929,
        (1931, 0) => post_flattening::v1931,
        (2100, 0) => post_flattening::v2100,
        _ => return None,
    })
}

fn add_choices(
    registry: &mut BTreeMap<&'static str, TypeTemplate>,
    ids: &[&'static str],
    template: TypeTemplate,
) {
    registry.extend(ids.iter().map(|&id| (id, template.clone())));
}

fn rename_choices(
    registry: &mut BTreeMap<&'static str, TypeTemplate>,
    renames: &[(&'static str, &'static str)],
) {
    for &(previous, next) in renames {
        if let Some(template) = registry.remove(previous) {
            registry.insert(next, template);
        }
    }
}

fn list_of(reference: &'static str) -> TypeTemplate {
    List(Box::new(Ref(reference)))
}

fn required(name: &'static str, template: TypeTemplate) -> TypeTemplate {
    Fields {
        optional: false,
        fields: vec![(name, template)],
        tail: None,
    }
}

fn optional_fields<const N: usize>(fields: [(&'static str, TypeTemplate); N]) -> TypeTemplate {
    Fields {
        optional: true,
        fields: Vec::from(fields),
        tail: None,
    }
}

fn optional_with_tail<const N: usize>(
    fields: [(&'static str, TypeTemplate); N],
    tail: TypeTemplate,
) -> TypeTemplate {
    Fields {
        optional: true,
        fields: Vec::from(fields),
        tail: Some(Box::new(tail)),
    }
}

fn chunk<const N: usize>(extra_fields: [(&'static str, TypeTemplate); N]) -> TypeTemplate {
    let mut fields = vec![
        ("Entities", list_of("entity_tree")),
        (
            "TileEntities",
            List(Box::new(Or(
                Box::new(Ref("block_entity")),
                Box::new(Remainder),
            ))),
        ),
        (
            "TileTicks",
            List(Box::new(required("i", Ref("block_name")))),
        ),
    ];
    fields.extend(extra_fields);
    required(
        "Level",
        Fields {
            optional: true,
            fields,
            tail: None,
        },
    )
}

fn chunk_sections() -> (&'static str, TypeTemplate) {
    (
        "Sections",
        List(Box::new(optional_fields([(
            "Palette",
            list_of("block_state"),
        )]))),
    )
}

fn chunk_structures() -> (&'static str, TypeTemplate) {
    (
        "Structures",
        optional_fields([(
            "Starts",
            CompoundList(Box::new(String), Box::new(Ref("structure_feature"))),
        )]),
    )
}

fn item_stack(id: TypeTemplate, before_read: SchemaHook) -> TypeTemplate {
    Hook {
        template: Box::new(optional_fields([("id", id), ("tag", item_stack_tag())])),
        before_read,
        after_write: SchemaHook::Identity,
    }
}

fn item_stack_tag() -> TypeTemplate {
    optional_fields([
        ("EntityTag", Ref("entity_tree")),
        ("BlockEntityTag", Ref("block_entity")),
        ("CanDestroy", list_of("block_name")),
        ("CanPlaceOn", list_of("block_name")),
        ("Items", list_of("item_stack")),
        ("ChargedProjectiles", list_of("item_stack")),
        ("pages", list_of("text_component")),
        (
            "filtered_pages",
            CompoundList(Box::new(String), Box::new(Ref("text_component"))),
        ),
        (
            "display",
            optional_fields([
                ("Name", Ref("text_component")),
                ("Lore", list_of("text_component")),
            ]),
        ),
    ])
}

fn sign() -> TypeTemplate {
    optional_fields([
        ("Text1", Ref("text_component")),
        ("Text2", Ref("text_component")),
        ("Text3", Ref("text_component")),
        ("Text4", Ref("text_component")),
        ("FilteredText1", Ref("text_component")),
        ("FilteredText2", Ref("text_component")),
        ("FilteredText3", Ref("text_component")),
        ("FilteredText4", Ref("text_component")),
    ])
}

fn inventory() -> TypeTemplate {
    optional_fields([("Items", list_of("item_stack"))])
}

fn nameable_inventory() -> TypeTemplate {
    optional_fields([
        ("Items", list_of("item_stack")),
        ("CustomName", Ref("text_component")),
    ])
}

fn villager_inventory_and_trades() -> TypeTemplate {
    optional_fields([
        ("Inventory", list_of("item_stack")),
        (
            "Offers",
            optional_fields([("Recipes", list_of("villager_trade"))]),
        ),
    ])
}

fn advancements() -> TypeTemplate {
    optional_fields([
        (
            "minecraft:adventure/adventuring_time",
            optional_fields([(
                "criteria",
                CompoundList(Box::new(Ref("biome")), Box::new(String)),
            )]),
        ),
        (
            "minecraft:adventure/kill_a_mob",
            optional_fields([(
                "criteria",
                CompoundList(Box::new(Ref("entity_name")), Box::new(String)),
            )]),
        ),
        (
            "minecraft:adventure/kill_all_mobs",
            optional_fields([(
                "criteria",
                CompoundList(Box::new(Ref("entity_name")), Box::new(String)),
            )]),
        ),
        (
            "minecraft:husbandry/bred_all_animals",
            optional_fields([(
                "criteria",
                CompoundList(Box::new(Ref("entity_name")), Box::new(String)),
            )]),
        ),
    ])
}

fn entity_equipment() -> TypeTemplate {
    And(vec![
        Optional(Box::new(Field(
            "ArmorItems",
            Box::new(list_of("item_stack")),
        ))),
        Optional(Box::new(Field(
            "HandItems",
            Box::new(list_of("item_stack")),
        ))),
        Optional(Box::new(Field(
            "body_armor_item",
            Box::new(Ref("item_stack")),
        ))),
        Optional(Box::new(Field("saddle", Box::new(Ref("item_stack"))))),
    ])
}

fn statistics() -> TypeTemplate {
    optional_fields([(
        "stats",
        optional_fields([
            (
                "minecraft:mined",
                CompoundList(Box::new(Ref("block_name")), Box::new(Int)),
            ),
            (
                "minecraft:crafted",
                CompoundList(Box::new(Ref("item_name")), Box::new(Int)),
            ),
            (
                "minecraft:used",
                CompoundList(Box::new(Ref("item_name")), Box::new(Int)),
            ),
            (
                "minecraft:broken",
                CompoundList(Box::new(Ref("item_name")), Box::new(Int)),
            ),
            (
                "minecraft:picked_up",
                CompoundList(Box::new(Ref("item_name")), Box::new(Int)),
            ),
            (
                "minecraft:dropped",
                CompoundList(Box::new(Ref("item_name")), Box::new(Int)),
            ),
            (
                "minecraft:killed",
                CompoundList(Box::new(Ref("entity_name")), Box::new(Int)),
            ),
            (
                "minecraft:killed_by",
                CompoundList(Box::new(Ref("entity_name")), Box::new(Int)),
            ),
            (
                "minecraft:custom",
                CompoundList(Box::new(NamespacedString), Box::new(Int)),
            ),
        ]),
    )])
}

fn objective() -> TypeTemplate {
    Hook {
        template: Box::new(optional_fields([
            (
                "CriteriaType",
                TaggedChoice {
                    tag: "type",
                    key: Box::new(String),
                    choices: BTreeMap::from([
                        ("_special", optional_fields([("id", String)])),
                        (
                            "minecraft:broken",
                            optional_fields([("id", Ref("item_name"))]),
                        ),
                        (
                            "minecraft:crafted",
                            optional_fields([("id", Ref("item_name"))]),
                        ),
                        (
                            "minecraft:custom",
                            optional_fields([("id", NamespacedString)]),
                        ),
                        (
                            "minecraft:dropped",
                            optional_fields([("id", Ref("item_name"))]),
                        ),
                        (
                            "minecraft:killed",
                            optional_fields([("id", Ref("entity_name"))]),
                        ),
                        (
                            "minecraft:killed_by",
                            optional_fields([("id", Ref("entity_name"))]),
                        ),
                        (
                            "minecraft:mined",
                            optional_fields([("id", Ref("block_name"))]),
                        ),
                        (
                            "minecraft:picked_up",
                            optional_fields([("id", Ref("item_name"))]),
                        ),
                        (
                            "minecraft:used",
                            optional_fields([("id", Ref("item_name"))]),
                        ),
                    ]),
                },
            ),
            ("DisplayName", Ref("text_component")),
        ])),
        before_read: SchemaHook::UnpackObjectiveId,
        after_write: SchemaHook::RepackObjectiveId,
    }
}

fn passenger_tree() -> TypeTemplate {
    optional_with_tail([("Passengers", list_of("entity_tree"))], Ref("entity"))
}

fn spawner() -> TypeTemplate {
    optional_fields([
        (
            "SpawnPotentials",
            List(Box::new(required("Entity", Ref("entity_tree")))),
        ),
        ("SpawnData", Ref("entity_tree")),
    ])
}

fn player_with_recipe_book() -> TypeTemplate {
    optional_fields([
        (
            "RootVehicle",
            optional_fields([("Entity", Ref("entity_tree"))]),
        ),
        ("ender_pearls", list_of("entity_tree")),
        ("Inventory", list_of("item_stack")),
        ("EnderItems", list_of("item_stack")),
        ("ShoulderEntityLeft", Ref("entity_tree")),
        ("ShoulderEntityRight", Ref("entity_tree")),
        (
            "recipeBook",
            optional_fields([
                ("recipes", list_of("recipe")),
                ("toBeDisplayed", list_of("recipe")),
            ]),
        ),
    ])
}

fn block_entity_choice(key: TypeTemplate) -> TypeTemplate {
    optional_with_tail(
        [("components", Ref("data_components"))],
        RegistryChoice {
            tag: "id",
            key: Box::new(key),
            registry: ChoiceRegistry::BlockEntity,
        },
    )
}

fn register_root_types(schema: &mut Registrations) {
    schema.register_many(
        &[
            "block_state",
            "debug_profile",
            "flat_block_state",
            "lightweight_level",
            "options",
            "poi_chunk",
            "saved_data/command_storage",
            "saved_data/ender_dragon_fight",
            "saved_data/game_rules",
            "saved_data/idcounts",
            "saved_data/raids",
            "saved_data/random_sequences",
            "saved_data/scheduled_events",
            "saved_data/stopwatches",
            "saved_data/tickets",
            "saved_data/wandering_trader",
            "saved_data/weather",
            "saved_data/world_border",
            "saved_data/world_clocks",
            "structure_feature",
            "world_gen_settings",
        ],
        false,
        Remainder,
    );
    schema.register("data_components", true, Remainder);
    schema.register(
        "entity_chunk",
        false,
        optional_fields([("Entities", list_of("entity_tree"))]),
    );
    schema.register_many(&["entity_name", "item_name"], false, NamespacedString);
    schema.register(
        "level",
        false,
        optional_with_tail(
            [(
                "CustomBossEvents",
                CompoundList(
                    Box::new(String),
                    Box::new(optional_fields([("Name", Ref("text_component"))])),
                ),
            )],
            Ref("lightweight_level"),
        ),
    );
    schema.register_many(&["particle", "text_component"], true, String);
    schema.register(
        "saved_data/custom_boss_events",
        false,
        optional_fields([(
            "data",
            CompoundList(
                Box::new(String),
                Box::new(optional_fields([("Name", Ref("text_component"))])),
            ),
        )]),
    );
    schema.register(
        "saved_data/map_data",
        false,
        optional_fields([(
            "data",
            optional_fields([(
                "banners",
                List(Box::new(optional_fields([("Name", Ref("text_component"))]))),
            )]),
        )]),
    );
    schema.register(
        "saved_data/scoreboard",
        false,
        optional_fields([(
            "data",
            optional_fields([
                ("Objectives", list_of("objective")),
                ("Teams", list_of("team")),
                (
                    "PlayerScores",
                    List(Box::new(optional_fields([(
                        "display",
                        Ref("text_component"),
                    )]))),
                ),
            ]),
        )]),
    );
    schema.register(
        "saved_data/structure_feature_indices",
        false,
        optional_fields([(
            "data",
            optional_fields([(
                "Features",
                CompoundList(Box::new(String), Box::new(Ref("structure_feature"))),
            )]),
        )]),
    );
    schema.register(
        "saved_data/world_gen_settings",
        false,
        required("data", Ref("world_gen_settings")),
    );
    schema.register(
        "structure",
        false,
        optional_fields([
            (
                "entities",
                List(Box::new(optional_fields([("nbt", Ref("entity_tree"))]))),
            ),
            (
                "blocks",
                List(Box::new(optional_fields([("nbt", Ref("block_entity"))]))),
            ),
            ("palette", list_of("block_state")),
            ("palettes", List(Box::new(list_of("block_state")))),
        ]),
    );
    schema.register(
        "team",
        false,
        optional_fields([
            ("MemberNamePrefix", Ref("text_component")),
            ("MemberNameSuffix", Ref("text_component")),
            ("DisplayName", Ref("text_component")),
        ]),
    );
    schema.register(
        "villager_trade",
        true,
        optional_fields([
            ("buy", Ref("item_stack")),
            ("buyB", Ref("item_stack")),
            ("sell", Ref("item_stack")),
        ]),
    );
}
