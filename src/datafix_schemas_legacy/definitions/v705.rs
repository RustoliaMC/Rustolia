use super::{
    ChoiceRegistry, Registrations, SchemaHook, TypeTemplate::*, add_choices, item_stack, list_of,
    optional_fields, optional_with_tail, villager_inventory_and_trades,
};

pub(super) fn v705(schema: &mut Registrations) {
    schema.entities.clear();
    schema.entities.insert(
        "minecraft:area_effect_cloud",
        optional_fields([("Particle", Ref("particle"))]),
    );
    add_choices(
        &mut schema.entities,
        &[
            "minecraft:armor_stand",
            "minecraft:bat",
            "minecraft:blaze",
            "minecraft:boat",
            "minecraft:cave_spider",
            "minecraft:chicken",
            "minecraft:cow",
            "minecraft:creeper",
            "minecraft:dragon_fireball",
            "minecraft:elder_guardian",
            "minecraft:ender_crystal",
            "minecraft:ender_dragon",
            "minecraft:endermite",
            "minecraft:evocation_fangs",
            "minecraft:evocation_illager",
            "minecraft:eye_of_ender_signal",
            "minecraft:ghast",
            "minecraft:giant",
            "minecraft:guardian",
            "minecraft:husk",
            "minecraft:illusion_illager",
            "minecraft:leash_knot",
            "minecraft:llama_spit",
            "minecraft:magma_cube",
            "minecraft:mooshroom",
            "minecraft:ocelot",
            "minecraft:painting",
            "minecraft:parrot",
            "minecraft:pig",
            "minecraft:polar_bear",
            "minecraft:rabbit",
            "minecraft:sheep",
            "minecraft:shulker",
            "minecraft:shulker_bullet",
            "minecraft:silverfish",
            "minecraft:skeleton",
            "minecraft:slime",
            "minecraft:snowman",
            "minecraft:spider",
            "minecraft:squid",
            "minecraft:stray",
            "minecraft:tnt",
            "minecraft:vex",
            "minecraft:villager_golem",
            "minecraft:vindication_illager",
            "minecraft:witch",
            "minecraft:wither",
            "minecraft:wither_skeleton",
            "minecraft:wolf",
            "minecraft:xp_orb",
            "minecraft:zombie",
            "minecraft:zombie_pigman",
        ],
        Remainder,
    );
    add_choices(
        &mut schema.entities,
        &[
            "minecraft:arrow",
            "minecraft:egg",
            "minecraft:ender_pearl",
            "minecraft:fireball",
            "minecraft:small_fireball",
            "minecraft:snowball",
            "minecraft:spectral_arrow",
            "minecraft:wither_skull",
            "minecraft:xp_bottle",
        ],
        optional_fields([("inTile", Ref("block_name"))]),
    );
    add_choices(
        &mut schema.entities,
        &["minecraft:chest_minecart", "minecraft:hopper_minecart"],
        optional_fields([
            ("DisplayTile", Ref("block_name")),
            ("Items", list_of("item_stack")),
        ]),
    );
    schema.entities.insert(
        "minecraft:commandblock_minecart",
        optional_fields([
            ("DisplayTile", Ref("block_name")),
            ("LastOutput", Ref("text_component")),
        ]),
    );
    add_choices(
        &mut schema.entities,
        &["minecraft:donkey", "minecraft:mule"],
        optional_fields([
            ("Items", list_of("item_stack")),
            ("SaddleItem", Ref("item_stack")),
        ]),
    );
    schema.entities.insert(
        "minecraft:enderman",
        optional_fields([("carried", Ref("block_name"))]),
    );
    schema.entities.insert(
        "minecraft:falling_block",
        optional_fields([
            ("Block", Ref("block_name")),
            ("TileEntityData", Ref("block_entity")),
        ]),
    );
    schema.entities.insert(
        "minecraft:fireworks_rocket",
        optional_fields([("FireworksItem", Ref("item_stack"))]),
    );
    add_choices(
        &mut schema.entities,
        &[
            "minecraft:furnace_minecart",
            "minecraft:minecart",
            "minecraft:tnt_minecart",
        ],
        optional_fields([("DisplayTile", Ref("block_name"))]),
    );
    schema.entities.insert(
        "minecraft:horse",
        optional_fields([
            ("ArmorItem", Ref("item_stack")),
            ("SaddleItem", Ref("item_stack")),
        ]),
    );
    add_choices(
        &mut schema.entities,
        &["minecraft:item", "minecraft:item_frame"],
        optional_fields([("Item", Ref("item_stack"))]),
    );
    schema.entities.insert(
        "minecraft:llama",
        optional_fields([
            ("Items", list_of("item_stack")),
            ("SaddleItem", Ref("item_stack")),
            ("DecorItem", Ref("item_stack")),
        ]),
    );
    schema.entities.insert(
        "minecraft:potion",
        optional_fields([("Potion", Ref("item_stack")), ("inTile", Ref("block_name"))]),
    );
    add_choices(
        &mut schema.entities,
        &["minecraft:skeleton_horse", "minecraft:zombie_horse"],
        optional_fields([("SaddleItem", Ref("item_stack"))]),
    );
    schema.entities.insert(
        "minecraft:spawner_minecart",
        optional_with_tail(
            [("DisplayTile", Ref("block_name"))],
            Ref("untagged_spawner"),
        ),
    );
    schema
        .entities
        .insert("minecraft:villager", villager_inventory_and_trades());
    schema.entities.insert(
        "minecraft:zombie_villager",
        optional_fields([(
            "Offers",
            optional_fields([("Recipes", list_of("villager_trade"))]),
        )]),
    );
    schema.register(
        "entity",
        true,
        And(vec![
            Ref("entity_equipment"),
            optional_with_tail(
                [("CustomName", String)],
                RegistryChoice {
                    tag: "id",
                    key: Box::new(NamespacedString),
                    registry: ChoiceRegistry::Entity,
                },
            ),
        ]),
    );
    schema.register(
        "item_stack",
        true,
        item_stack(Ref("item_name"), SchemaHook::AddItemNamesV705),
    );
}
