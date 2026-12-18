use super::{
    ChoiceRegistry, Registrations, SchemaHook, TypeTemplate::*, add_choices, advancements,
    block_entity_choice, chunk, chunk_sections, entity_equipment, item_stack, list_of,
    nameable_inventory, objective, optional_fields, optional_with_tail, passenger_tree,
    player_with_recipe_book, register_root_types, sign, spawner, statistics,
    villager_inventory_and_trades,
};

pub(super) fn v1460(schema: &mut Registrations) {
    // Canvas rebuilds all three registries at the Flattening boundary.
    *schema = Registrations::default();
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
            "minecraft:egg",
            "minecraft:elder_guardian",
            "minecraft:ender_crystal",
            "minecraft:ender_dragon",
            "minecraft:ender_pearl",
            "minecraft:endermite",
            "minecraft:evocation_fangs",
            "minecraft:evocation_illager",
            "minecraft:eye_of_ender_signal",
            "minecraft:fireball",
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
            "minecraft:small_fireball",
            "minecraft:snowball",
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
            "minecraft:wither_skull",
            "minecraft:wolf",
            "minecraft:xp_bottle",
            "minecraft:xp_orb",
            "minecraft:zombie",
            "minecraft:zombie_pigman",
        ],
        Remainder,
    );
    add_choices(
        &mut schema.entities,
        &["minecraft:arrow", "minecraft:spectral_arrow"],
        optional_fields([("inBlockState", Ref("block_state"))]),
    );
    add_choices(
        &mut schema.entities,
        &["minecraft:chest_minecart", "minecraft:hopper_minecart"],
        optional_fields([
            ("DisplayState", Ref("block_state")),
            ("Items", list_of("item_stack")),
        ]),
    );
    schema.entities.insert(
        "minecraft:commandblock_minecart",
        optional_fields([
            ("DisplayState", Ref("block_state")),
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
        optional_fields([("carriedBlockState", Ref("block_state"))]),
    );
    schema.entities.insert(
        "minecraft:falling_block",
        optional_fields([
            ("BlockState", Ref("block_state")),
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
        optional_fields([("DisplayState", Ref("block_state"))]),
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
        optional_fields([("Potion", Ref("item_stack"))]),
    );
    add_choices(
        &mut schema.entities,
        &["minecraft:skeleton_horse", "minecraft:zombie_horse"],
        optional_fields([("SaddleItem", Ref("item_stack"))]),
    );
    schema.entities.insert(
        "minecraft:spawner_minecart",
        optional_with_tail(
            [("DisplayState", Ref("block_state"))],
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
    add_choices(
        &mut schema.block_entities,
        &[
            "minecraft:banner",
            "minecraft:beacon",
            "minecraft:enchanting_table",
        ],
        optional_fields([("CustomName", Ref("text_component"))]),
    );
    add_choices(
        &mut schema.block_entities,
        &[
            "minecraft:bed",
            "minecraft:comparator",
            "minecraft:daylight_detector",
            "minecraft:end_gateway",
            "minecraft:end_portal",
            "minecraft:ender_chest",
            "minecraft:structure_block",
        ],
        Remainder,
    );
    add_choices(
        &mut schema.block_entities,
        &[
            "minecraft:brewing_stand",
            "minecraft:chest",
            "minecraft:dispenser",
            "minecraft:dropper",
            "minecraft:furnace",
            "minecraft:hopper",
            "minecraft:shulker_box",
            "minecraft:trapped_chest",
        ],
        nameable_inventory(),
    );
    schema.block_entities.insert(
        "minecraft:command_block",
        optional_fields([("LastOutput", Ref("text_component"))]),
    );
    schema.block_entities.insert(
        "minecraft:jukebox",
        optional_fields([("RecordItem", Ref("item_stack"))]),
    );
    schema
        .block_entities
        .insert("minecraft:mob_spawner", Ref("untagged_spawner"));
    schema.block_entities.insert(
        "minecraft:piston",
        optional_fields([("blockState", Ref("block_state"))]),
    );
    schema.block_entities.insert("minecraft:sign", sign());
    schema.block_entities.insert(
        "minecraft:skull",
        optional_fields([("custom_name", Ref("text_component"))]),
    );
    register_root_types(schema);
    schema.register("advancements", false, advancements());
    schema.register_many(&["biome", "block_name", "recipe"], false, NamespacedString);
    schema.register("block_entity", true, block_entity_choice(NamespacedString));
    schema.register("chunk", false, chunk([chunk_sections()]));
    schema.register(
        "entity",
        true,
        And(vec![
            Ref("entity_equipment"),
            optional_with_tail(
                [("CustomName", Ref("text_component"))],
                RegistryChoice {
                    tag: "id",
                    key: Box::new(NamespacedString),
                    registry: ChoiceRegistry::Entity,
                },
            ),
        ]),
    );
    schema.register("entity_equipment", true, entity_equipment());
    schema.register("entity_tree", true, passenger_tree());
    schema.register(
        "hotbar",
        false,
        CompoundList(Box::new(String), Box::new(list_of("item_stack"))),
    );
    schema.register(
        "item_stack",
        true,
        item_stack(Ref("item_name"), SchemaHook::AddItemNamesV705),
    );
    schema.register("objective", false, objective());
    schema.register("player", false, player_with_recipe_book());
    schema.register("stats", false, statistics());
    schema.register("untagged_spawner", true, spawner());
}
