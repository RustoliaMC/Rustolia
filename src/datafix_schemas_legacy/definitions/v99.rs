use super::{
    ChoiceRegistry, Registrations, SchemaHook, TypeTemplate::*, add_choices, block_entity_choice,
    chunk, inventory, item_stack, list_of, optional_fields, optional_with_tail,
    register_root_types, sign, villager_inventory_and_trades,
};

pub(super) fn v99(schema: &mut Registrations) {
    schema.entities.insert(
        "AreaEffectCloud",
        optional_fields([("Particle", Ref("particle"))]),
    );
    add_choices(
        &mut schema.entities,
        &[
            "ArmorStand",
            "Bat",
            "Blaze",
            "Boat",
            "CaveSpider",
            "Chicken",
            "Cow",
            "Creeper",
            "DragonFireball",
            "EnderCrystal",
            "EnderDragon",
            "Endermite",
            "EyeOfEnderSignal",
            "Ghast",
            "Giant",
            "Guardian",
            "LavaSlime",
            "LeashKnot",
            "MushroomCow",
            "Ozelot",
            "Painting",
            "Pig",
            "PigZombie",
            "PrimedTnt",
            "Rabbit",
            "Sheep",
            "Shulker",
            "ShulkerBullet",
            "Silverfish",
            "Skeleton",
            "Slime",
            "SnowMan",
            "Spider",
            "Squid",
            "VillagerGolem",
            "Witch",
            "WitherBoss",
            "Wolf",
            "XPOrb",
            "Zombie",
        ],
        Remainder,
    );
    add_choices(
        &mut schema.entities,
        &[
            "Arrow",
            "Fireball",
            "SmallFireball",
            "Snowball",
            "SpectralArrow",
            "ThrownEgg",
            "ThrownEnderpearl",
            "ThrownExpBottle",
            "TippedArrow",
            "WitherSkull",
        ],
        optional_fields([("inTile", Ref("block_name"))]),
    );
    schema.entities.insert(
        "Enderman",
        optional_fields([("carried", Ref("block_name"))]),
    );
    schema.entities.insert(
        "EntityHorse",
        optional_fields([
            ("Items", list_of("item_stack")),
            ("ArmorItem", Ref("item_stack")),
            ("SaddleItem", Ref("item_stack")),
        ]),
    );
    schema.entities.insert(
        "FallingSand",
        optional_fields([
            ("Block", Ref("block_name")),
            ("TileEntityData", Ref("block_entity")),
        ]),
    );
    schema.entities.insert(
        "FireworksRocketEntity",
        optional_fields([("FireworksItem", Ref("item_stack"))]),
    );
    add_choices(
        &mut schema.entities,
        &["Item", "ItemFrame"],
        optional_fields([("Item", Ref("item_stack"))]),
    );
    add_choices(
        &mut schema.entities,
        &["Minecart", "MinecartChest", "MinecartHopper"],
        optional_fields([
            ("DisplayTile", Ref("block_name")),
            ("Items", list_of("item_stack")),
        ]),
    );
    schema.entities.insert(
        "MinecartCommandBlock",
        optional_fields([
            ("DisplayTile", Ref("block_name")),
            ("LastOutput", Ref("text_component")),
        ]),
    );
    add_choices(
        &mut schema.entities,
        &["MinecartFurnace", "MinecartRideable", "MinecartTNT"],
        optional_fields([("DisplayTile", Ref("block_name"))]),
    );
    schema.entities.insert(
        "MinecartSpawner",
        optional_with_tail(
            [("DisplayTile", Ref("block_name"))],
            Ref("untagged_spawner"),
        ),
    );
    schema.entities.insert(
        "ThrownPotion",
        optional_fields([("inTile", Ref("block_name")), ("Potion", Ref("item_stack"))]),
    );
    schema
        .entities
        .insert("Villager", villager_inventory_and_trades());
    add_choices(
        &mut schema.block_entities,
        &[
            "Airportal",
            "Beacon",
            "Comparator",
            "DLDetector",
            "EnchantTable",
            "EndGateway",
            "EnderChest",
            "Music",
            "Piston",
            "Structure",
        ],
        Remainder,
    );
    schema.block_entities.insert(
        "Banner",
        optional_fields([("CustomName", Ref("text_component"))]),
    );
    add_choices(
        &mut schema.block_entities,
        &["Cauldron", "Chest", "Dropper", "Furnace", "Hopper", "Trap"],
        inventory(),
    );
    schema.block_entities.insert(
        "Control",
        optional_fields([("LastOutput", Ref("text_component"))]),
    );
    schema.block_entities.insert(
        "FlowerPot",
        optional_fields([("Item", Or(Box::new(Int), Box::new(Ref("item_name"))))]),
    );
    schema
        .block_entities
        .insert("MobSpawner", Ref("untagged_spawner"));
    schema.block_entities.insert(
        "RecordPlayer",
        optional_fields([("RecordItem", Ref("item_stack"))]),
    );
    schema.block_entities.insert("Sign", sign());
    schema.block_entities.insert(
        "Skull",
        optional_fields([("custom_name", Ref("text_component"))]),
    );
    register_root_types(schema);
    schema.register("block_entity", true, block_entity_choice(String));
    schema.register(
        "block_name",
        false,
        Or(Box::new(Int), Box::new(NamespacedString)),
    );
    schema.register("chunk", false, chunk([]));
    schema.register(
        "entity",
        true,
        And(vec![
            Ref("entity_equipment"),
            optional_with_tail(
                [("CustomName", String)],
                RegistryChoice {
                    tag: "id",
                    key: Box::new(String),
                    registry: ChoiceRegistry::Entity,
                },
            ),
        ]),
    );
    schema.register(
        "entity_equipment",
        true,
        Optional(Box::new(Field(
            "Equipment",
            Box::new(list_of("item_stack")),
        ))),
    );
    schema.register(
        "entity_tree",
        true,
        optional_with_tail([("Riding", Ref("entity_tree"))], Ref("entity")),
    );
    schema.register(
        "item_stack",
        true,
        item_stack(
            Or(Box::new(Int), Box::new(Ref("item_name"))),
            SchemaHook::AddItemNamesV99,
        ),
    );
    schema.register_many(&["objective", "stats"], false, Remainder);
    schema.register(
        "player",
        false,
        optional_fields([
            ("Inventory", list_of("item_stack")),
            ("EnderItems", list_of("item_stack")),
        ]),
    );
    schema.register("untagged_spawner", true, Remainder);
}
