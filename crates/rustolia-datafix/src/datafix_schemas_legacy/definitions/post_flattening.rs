use super::{
    Registrations, TypeTemplate::*, add_choices, chunk, chunk_sections, chunk_structures,
    inventory, list_of, nameable_inventory, optional_fields, rename_choices,
    villager_inventory_and_trades,
};

pub(super) fn v1466(schema: &mut Registrations) {
    schema.block_entities.insert("DUMMY", Remainder);
    schema.register(
        "chunk",
        false,
        chunk([chunk_sections(), chunk_structures()]),
    );
}

pub(super) fn v1470(schema: &mut Registrations) {
    add_choices(
        &mut schema.entities,
        &[
            "minecraft:cod_mob",
            "minecraft:dolphin",
            "minecraft:drowned",
            "minecraft:phantom",
            "minecraft:puffer_fish",
            "minecraft:salmon_mob",
            "minecraft:tropical_fish",
            "minecraft:turtle",
        ],
        Remainder,
    );
    schema.entities.insert(
        "minecraft:trident",
        optional_fields([
            ("inBlockState", Ref("block_state")),
            ("Trident", Ref("item_stack")),
        ]),
    );
}

pub(super) fn v1481(schema: &mut Registrations) {
    schema.block_entities.insert("minecraft:conduit", Remainder);
}

pub(super) fn v1483(schema: &mut Registrations) {
    rename_choices(
        &mut schema.entities,
        &[("minecraft:puffer_fish", "minecraft:pufferfish")],
    );
}

pub(super) fn v1486(schema: &mut Registrations) {
    rename_choices(
        &mut schema.entities,
        &[
            ("minecraft:cod_mob", "minecraft:cod"),
            ("minecraft:salmon_mob", "minecraft:salmon"),
        ],
    );
}

pub(super) fn v1488(schema: &mut Registrations) {
    schema.block_entities.insert(
        "minecraft:command_block",
        optional_fields([
            ("CustomName", Ref("text_component")),
            ("LastOutput", Ref("text_component")),
        ]),
    );
}

pub(super) fn v1510(schema: &mut Registrations) {
    rename_choices(
        &mut schema.entities,
        &[
            (
                "minecraft:commandblock_minecart",
                "minecraft:command_block_minecart",
            ),
            ("minecraft:ender_crystal", "minecraft:end_crystal"),
            ("minecraft:snowman", "minecraft:snow_golem"),
            ("minecraft:evocation_illager", "minecraft:evoker"),
            ("minecraft:evocation_fangs", "minecraft:evoker_fangs"),
            ("minecraft:illusion_illager", "minecraft:illusioner"),
            ("minecraft:vindication_illager", "minecraft:vindicator"),
            ("minecraft:villager_golem", "minecraft:iron_golem"),
            ("minecraft:xp_orb", "minecraft:experience_orb"),
            ("minecraft:xp_bottle", "minecraft:experience_bottle"),
            ("minecraft:eye_of_ender_signal", "minecraft:eye_of_ender"),
            ("minecraft:fireworks_rocket", "minecraft:firework_rocket"),
        ],
    );
}

pub(super) fn v1800(schema: &mut Registrations) {
    schema.entities.insert("minecraft:panda", Remainder);
    schema.entities.insert(
        "minecraft:pillager",
        optional_fields([("Inventory", list_of("item_stack"))]),
    );
}

pub(super) fn v1801(schema: &mut Registrations) {
    schema.entities.insert("minecraft:illager_beast", Remainder);
}

pub(super) fn v1904(schema: &mut Registrations) {
    schema.entities.insert("minecraft:cat", Remainder);
}

pub(super) fn v1906(schema: &mut Registrations) {
    add_choices(
        &mut schema.block_entities,
        &[
            "minecraft:barrel",
            "minecraft:blast_furnace",
            "minecraft:smoker",
        ],
        nameable_inventory(),
    );
    schema.block_entities.insert("minecraft:bell", Remainder);
    schema.block_entities.insert(
        "minecraft:lectern",
        optional_fields([("Book", Ref("item_stack"))]),
    );
}

pub(super) fn v1909(schema: &mut Registrations) {
    schema.block_entities.insert(
        "minecraft:jigsaw",
        optional_fields([("final_state", Ref("flat_block_state"))]),
    );
}

pub(super) fn v1920(schema: &mut Registrations) {
    schema
        .block_entities
        .insert("minecraft:campfire", inventory());
}

pub(super) fn v1928(schema: &mut Registrations) {
    schema.entities.remove("minecraft:illager_beast");
    schema.entities.insert("minecraft:ravager", Remainder);
}

pub(super) fn v1929(schema: &mut Registrations) {
    schema.entities.insert(
        "minecraft:trader_llama",
        optional_fields([
            ("Items", list_of("item_stack")),
            ("SaddleItem", Ref("item_stack")),
            ("DecorItem", Ref("item_stack")),
        ]),
    );
    schema.entities.insert(
        "minecraft:wandering_trader",
        villager_inventory_and_trades(),
    );
}

pub(super) fn v1931(schema: &mut Registrations) {
    schema.entities.insert("minecraft:fox", Remainder);
}

pub(super) fn v2100(schema: &mut Registrations) {
    add_choices(
        &mut schema.entities,
        &["minecraft:bee", "minecraft:bee_stinger"],
        Remainder,
    );
    schema.block_entities.insert(
        "minecraft:beehive",
        optional_fields([(
            "Bees",
            List(Box::new(optional_fields([(
                "EntityData",
                Ref("entity_tree"),
            )]))),
        )]),
    );
}
