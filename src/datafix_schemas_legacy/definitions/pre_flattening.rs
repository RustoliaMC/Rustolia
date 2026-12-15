use super::{
    ChoiceRegistry, Registrations, SchemaHook, TypeTemplate::*, add_choices, advancements,
    block_entity_choice, chunk, chunk_sections, entity_equipment, inventory, item_stack, list_of,
    nameable_inventory, objective, optional_fields, optional_with_tail, passenger_tree,
    player_with_recipe_book, rename_choices, spawner, statistics,
};

pub(super) fn v100(schema: &mut Registrations) {
    schema.register("entity_equipment", true, entity_equipment());
}

pub(super) fn v102(schema: &mut Registrations) {
    schema.register(
        "item_stack",
        true,
        item_stack(Ref("item_name"), SchemaHook::AddItemNamesV99),
    );
}

pub(super) fn v106(schema: &mut Registrations) {
    schema.register("untagged_spawner", true, spawner());
}

pub(super) fn v107(schema: &mut Registrations) {
    schema.entities.remove("Minecart");
}

pub(super) fn v135(schema: &mut Registrations) {
    schema.register("entity_tree", true, passenger_tree());
    schema.register(
        "player",
        false,
        optional_fields([
            (
                "RootVehicle",
                optional_fields([("Entity", Ref("entity_tree"))]),
            ),
            ("ender_pearls", list_of("entity_tree")),
            ("Inventory", list_of("item_stack")),
            ("EnderItems", list_of("item_stack")),
        ]),
    );
}

pub(super) fn v143(schema: &mut Registrations) {
    schema.entities.remove("TippedArrow");
}

pub(super) fn v501(schema: &mut Registrations) {
    schema.entities.insert("PolarBear", Remainder);
}

pub(super) fn v700(schema: &mut Registrations) {
    schema.entities.insert("ElderGuardian", Remainder);
}

pub(super) fn v701(schema: &mut Registrations) {
    add_choices(
        &mut schema.entities,
        &["Stray", "WitherSkeleton"],
        Remainder,
    );
}

pub(super) fn v702(schema: &mut Registrations) {
    schema.entities.insert("Husk", Remainder);
    schema.entities.insert(
        "ZombieVillager",
        optional_fields([(
            "Offers",
            optional_fields([("Recipes", list_of("villager_trade"))]),
        )]),
    );
}

pub(super) fn v703(schema: &mut Registrations) {
    schema.entities.remove("EntityHorse");
    add_choices(
        &mut schema.entities,
        &["Donkey", "Mule"],
        optional_fields([
            ("Items", list_of("item_stack")),
            ("SaddleItem", Ref("item_stack")),
        ]),
    );
    schema.entities.insert(
        "Horse",
        optional_fields([
            ("ArmorItem", Ref("item_stack")),
            ("SaddleItem", Ref("item_stack")),
        ]),
    );
    add_choices(
        &mut schema.entities,
        &["SkeletonHorse", "ZombieHorse"],
        optional_fields([("SaddleItem", Ref("item_stack"))]),
    );
}

pub(super) fn v704(schema: &mut Registrations) {
    rename_choices(
        &mut schema.block_entities,
        &[
            ("Airportal", "minecraft:end_portal"),
            ("Banner", "minecraft:banner"),
            ("Beacon", "minecraft:beacon"),
            ("Cauldron", "minecraft:brewing_stand"),
            ("Chest", "minecraft:chest"),
            ("Comparator", "minecraft:comparator"),
            ("Control", "minecraft:command_block"),
            ("DLDetector", "minecraft:daylight_detector"),
            ("Dropper", "minecraft:dropper"),
            ("EnchantTable", "minecraft:enchanting_table"),
            ("EndGateway", "minecraft:end_gateway"),
            ("EnderChest", "minecraft:ender_chest"),
            ("FlowerPot", "minecraft:flower_pot"),
            ("Furnace", "minecraft:furnace"),
            ("Hopper", "minecraft:hopper"),
            ("MobSpawner", "minecraft:mob_spawner"),
            ("Music", "minecraft:noteblock"),
            ("Piston", "minecraft:piston"),
            ("RecordPlayer", "minecraft:jukebox"),
            ("Sign", "minecraft:sign"),
            ("Skull", "minecraft:skull"),
            ("Structure", "minecraft:structure_block"),
            ("Trap", "minecraft:dispenser"),
        ],
    );
    schema.register("block_entity", true, block_entity_choice(NamespacedString));
    schema.register(
        "item_stack",
        true,
        item_stack(Ref("item_name"), SchemaHook::AddItemNamesV704),
    );
}

pub(super) fn v808(schema: &mut Registrations) {
    schema
        .block_entities
        .insert("minecraft:shulker_box", inventory());
}

pub(super) fn v1022(schema: &mut Registrations) {
    schema.register(
        "hotbar",
        false,
        CompoundList(Box::new(String), Box::new(list_of("item_stack"))),
    );
    schema.register("player", false, player_with_recipe_book());
    schema.register("recipe", false, NamespacedString);
}

pub(super) fn v1125(schema: &mut Registrations) {
    schema.block_entities.insert("minecraft:bed", Remainder);
    schema.register("advancements", false, advancements());
    schema.register("biome", false, NamespacedString);
}

pub(super) fn v1451(schema: &mut Registrations) {
    schema
        .block_entities
        .insert("minecraft:trapped_chest", inventory());
}

pub(super) fn v1451_1(schema: &mut Registrations) {
    schema.register("chunk", false, chunk([chunk_sections()]));
}

pub(super) fn v1451_2(schema: &mut Registrations) {
    schema.block_entities.insert(
        "minecraft:piston",
        optional_fields([("blockState", Ref("block_state"))]),
    );
}

pub(super) fn v1451_3(schema: &mut Registrations) {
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
        &[
            "minecraft:egg",
            "minecraft:ender_pearl",
            "minecraft:fireball",
            "minecraft:small_fireball",
            "minecraft:snowball",
            "minecraft:wither_skull",
            "minecraft:xp_bottle",
        ],
        Remainder,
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
        "minecraft:potion",
        optional_fields([("Potion", Ref("item_stack"))]),
    );
    schema.entities.insert(
        "minecraft:spawner_minecart",
        optional_with_tail(
            [("DisplayState", Ref("block_state"))],
            Ref("untagged_spawner"),
        ),
    );
}

pub(super) fn v1451_4(schema: &mut Registrations) {
    schema.register("block_name", false, NamespacedString);
}

pub(super) fn v1451_5(schema: &mut Registrations) {
    schema.block_entities.remove("minecraft:flower_pot");
    schema.block_entities.remove("minecraft:noteblock");
}

pub(super) fn v1451_6(schema: &mut Registrations) {
    schema.register("objective", false, objective());
    schema.register("stats", false, statistics());
}

pub(super) fn v1458(schema: &mut Registrations) {
    add_choices(
        &mut schema.block_entities,
        &["minecraft:beacon", "minecraft:enchanting_table"],
        optional_fields([("CustomName", Ref("text_component"))]),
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
}
