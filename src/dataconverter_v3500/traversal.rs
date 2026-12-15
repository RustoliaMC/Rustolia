//! Inherited schema paths that connect the modern registrations to root tags.
use super::*;
use DataTypeId::*;

pub(super) fn pre_walk(kind: DataTypeId, value: &mut NbtValue) {
    match kind {
        ItemStack | Entity | TileEntity => {
            if let Some(d) = value.as_map_mut() {
                rename_string(d, "id", |s| match namespaced(s) {
                    std::borrow::Cow::Owned(s) => Some(s),
                    std::borrow::Cow::Borrowed(_) => None,
                });
            }
        }
        ItemName | BlockName | EntityName | Biome => {
            if let Some(s) = value.as_str() {
                if let std::borrow::Cow::Owned(s) = namespaced(s) {
                    *value = s.into();
                }
            }
        }
        _ => {}
    }
}

pub(super) fn walk(kind: DataTypeId, id: Option<&str>, value: &mut NbtValue, c: Context<'_>) {
    if kind == Player && id.is_none() {
        player(value, c);
        return;
    }
    if kind == Entity && id.is_none() {
        if let Some(d) = value.as_map_mut() {
            c.list(Entity, d, "Passengers");
            c.field(TextComponent, d, "CustomName");
        }
        c.convert(EntityEquipment, value);
        return;
    }
    if kind == Level && id.is_none() {
        if let Some(d) = value.as_map_mut() {
            c.list_path(TextComponent, d, "CustomBossEvents", &["Name"]);
        }
        c.convert(LightweightLevel, value);
        return;
    }
    let Some(d) = value.as_map_mut() else {
        return;
    };
    if let Some(id) = id {
        match kind {
            Entity => entity(d, id, c),
            TileEntity => tile(d, id, c),
            _ => {}
        }
        return;
    }
    match kind {
        Chunk => chunk(d, c),
        WorldGenSettings => world_gen(d, c),
        EntityChunk => c.list(Entity, d, "Entities"),
        TileEntity => c.field(DataComponents, d, "components"),
        ItemStack => legacy_stack(d, c),
        EntityEquipment => {
            c.list(ItemStack, d, "ArmorItems");
            c.list(ItemStack, d, "HandItems");
            c.fields(ItemStack, d, &["body_armor_item", "saddle"]);
        }
        Hotbar => {
            for list in d.values_mut().filter_map(NbtValue::as_list_mut) {
                for item in list {
                    c.convert(ItemStack, item);
                }
            }
        }
        VillagerTrade => c.fields(ItemStack, d, &["buy", "buyB", "sell"]),
        Structure => {
            c.list_path(Entity, d, "entities", &["nbt"]);
            c.list_path(TileEntity, d, "blocks", &["nbt"]);
            c.list(BlockState, d, "palette");
            if let Some(palettes) = d.list_mut("palettes") {
                for palette in palettes.iter_mut().filter_map(NbtValue::as_list_mut) {
                    for block in palette {
                        c.convert(BlockState, block);
                    }
                }
            }
        }
        StructureFeature => {
            for child in d.maps_mut("Children") {
                c.fields(BlockState, child, &["CA", "CB", "CC", "CD"]);
            }
            c.field(Biome, d, "biome");
        }
        SavedDataMapData => {
            c.list_path(TextComponent, d, "banners", &["Name"]);
            if let Some(data) = d.map_mut("data") {
                c.list_path(TextComponent, data, "banners", &["Name"]);
            }
        }
        SavedDataScoreboard => {
            if let Some(data) = d.map_mut("data") {
                c.list(Objective, data, "Objectives");
                c.list(Team, data, "Teams");
                c.list_path(TextComponent, data, "PlayerScores", &["display"]);
            }
        }
        Objective => c.field(TextComponent, d, "DisplayName"),
        Team => c.fields(
            TextComponent,
            d,
            &["DisplayName", "MemberNamePrefix", "MemberNameSuffix"],
        ),
        UntaggedSpawner => early::spawn_walk(d, c),
        _ => {}
    }
}

pub(super) fn player(v: &mut NbtValue, c: Context<'_>) {
    if let Some(d) = v.as_map_mut() {
        c.path(Entity, d, &["RootVehicle", "Entity"]);
        c.list(Entity, d, "ender_pearls");
        c.list(ItemStack, d, "Inventory");
        c.list(ItemStack, d, "EnderItems");
        c.fields(Entity, d, &["ShoulderEntityLeft", "ShoulderEntityRight"]);
        if let Some(book) = d.map_mut("recipeBook") {
            c.list(Recipe, book, "recipes");
            c.list(Recipe, book, "toBeDisplayed");
        }
        c.field(TextComponent, d, "CustomName");
    }
    c.convert(EntityEquipment, v);
}

fn chunk(d: &mut MapTag, c: Context<'_>) {
    c.list(Entity, d, "entities");
    c.list(TileEntity, d, "block_entities");
    c.list_path(BlockName, d, "block_ticks", &["i"]);
    if let Some(upgrade) = d.map_mut("UpgradeData") {
        c.list_path(BlockName, upgrade, "neighbor_block_ticks", &["i"]);
    }
    for section in d.maps_mut("sections") {
        if let Some(biomes) = section.map_mut("biomes") {
            c.list(Biome, biomes, "palette");
        }
        if let Some(blocks) = section.map_mut("block_states") {
            c.list(BlockState, blocks, "palette");
        }
    }
    if let Some(starts) = d.map_mut("structures").and_then(|s| s.map_mut("starts")) {
        for start in starts.values_mut() {
            c.convert(StructureFeature, start);
        }
    }
}

fn world_gen(d: &mut MapTag, c: Context<'_>) {
    let Some(dimensions) = d.map_mut("dimensions") else {
        return;
    };
    for generator in dimensions
        .values_mut()
        .filter_map(NbtValue::as_map_mut)
        .filter_map(|d| d.map_mut("generator"))
    {
        match generator.str("type") {
            "minecraft:flat" => {
                if let Some(settings) = generator.map_mut("settings") {
                    c.field(Biome, settings, "biome");
                    c.list_path(BlockName, settings, "layers", &["block"]);
                }
            }
            "minecraft:noise" => {
                if let Some(settings) = generator.map_mut("settings") {
                    c.fields(BlockName, settings, &["default_block", "default_fluid"]);
                }
                if let Some(source) = generator.map_mut("biome_source") {
                    match source.str("type") {
                        "minecraft:fixed" => c.field(Biome, source, "biome"),
                        "minecraft:multi_noise" => c.list_path(Biome, source, "biomes", &["biome"]),
                        "minecraft:checkerboard" => c.list(Biome, source, "biomes"),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

fn entity(d: &mut MapTag, id: &str, c: Context<'_>) {
    match id {
        "minecraft:item"
        | "minecraft:item_frame"
        | "minecraft:glow_item_frame"
        | "minecraft:firework_rocket"
        | "minecraft:potion"
        | "minecraft:eye_of_ender"
        | "minecraft:egg"
        | "minecraft:snowball"
        | "minecraft:ender_pearl"
        | "minecraft:experience_bottle" => {
            c.field(
                ItemStack,
                d,
                if id == "minecraft:firework_rocket" {
                    "FireworksItem"
                } else {
                    "Item"
                },
            );
        }
        "minecraft:falling_block" => {
            c.field(BlockState, d, "BlockState");
            c.field(TileEntity, d, "TileEntityData");
        }
        "minecraft:enderman" => c.field(BlockState, d, "carriedBlockState"),
        "minecraft:minecart"
        | "minecraft:chest_minecart"
        | "minecraft:hopper_minecart"
        | "minecraft:furnace_minecart"
        | "minecraft:tnt_minecart"
        | "minecraft:spawner_minecart"
        | "minecraft:command_block_minecart" => {
            c.field(BlockState, d, "DisplayState");
            if matches!(id, "minecraft:chest_minecart" | "minecraft:hopper_minecart") {
                c.list(ItemStack, d, "Items");
            }
            if id == "minecraft:spawner_minecart" {
                early::spawn_walk(d, c);
            }
            if id == "minecraft:command_block_minecart" {
                c.field(Command, d, "Command");
                c.field(TextComponent, d, "LastOutput");
            }
        }
        "minecraft:horse" => c.fields(ItemStack, d, &["ArmorItem", "SaddleItem"]),
        "minecraft:llama" | "minecraft:trader_llama" => {
            c.list(ItemStack, d, "Items");
            c.fields(ItemStack, d, &["DecorItem", "SaddleItem"]);
        }
        "minecraft:donkey" | "minecraft:mule" => {
            c.list(ItemStack, d, "Items");
            c.field(ItemStack, d, "SaddleItem");
        }
        "minecraft:camel" | "minecraft:skeleton_horse" | "minecraft:zombie_horse" => {
            c.field(ItemStack, d, "SaddleItem")
        }
        "minecraft:piglin" | "minecraft:allay" => c.list(ItemStack, d, "Inventory"),
        "minecraft:chest_boat" => c.list(ItemStack, d, "Items"),
        "minecraft:villager" | "minecraft:wandering_trader" => {
            c.list(ItemStack, d, "Inventory");
            if let Some(offers) = d.map_mut("Offers") {
                c.list(VillagerTrade, offers, "Recipes");
            }
        }
        "minecraft:area_effect_cloud" => c.field(Particle, d, "Particle"),
        "minecraft:block_display" => c.field(BlockState, d, "block_state"),
        "minecraft:item_display" => c.field(ItemStack, d, "item"),
        "minecraft:text_display" => c.field(TextComponent, d, "text"),
        _ => {}
    }
}

fn tile(d: &mut MapTag, id: &str, c: Context<'_>) {
    match id {
        "minecraft:sign" | "minecraft:hanging_sign" => {
            for key in ["front_text", "back_text"] {
                if let Some(text) = d.map_mut(key) {
                    c.list(TextComponent, text, "messages");
                    c.list(TextComponent, text, "filtered_messages");
                }
            }
        }
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
            c.field(TextComponent, d, "CustomName");
            c.list(ItemStack, d, "Items");
            if let Some(recipes) = d.map_mut("RecipesUsed") {
                rename_keys(recipes, |id| {
                    let mut value = NbtValue::from(id);
                    c.convert(Recipe, &mut value);
                    value.as_str().filter(|next| *next != id).map(str::to_owned)
                });
            }
        }
        "minecraft:chest"
        | "minecraft:trapped_chest"
        | "minecraft:barrel"
        | "minecraft:hopper"
        | "minecraft:dispenser"
        | "minecraft:dropper"
        | "minecraft:brewing_stand"
        | "minecraft:shulker_box"
        | "minecraft:campfire"
        | "minecraft:chiseled_bookshelf" => {
            c.field(TextComponent, d, "CustomName");
            c.list(ItemStack, d, "Items");
        }
        "minecraft:banner"
        | "minecraft:beacon"
        | "minecraft:enchanting_table"
        | "minecraft:ender_chest" => c.field(TextComponent, d, "CustomName"),
        "minecraft:decorated_pot" => {
            c.list(ItemName, d, "sherds");
            c.field(ItemStack, d, "item");
        }
        "minecraft:mob_spawner" => early::spawn_walk(d, c),
        "minecraft:piston" => c.field(BlockState, d, "blockState"),
        "minecraft:lectern" => c.field(ItemStack, d, "Book"),
        "minecraft:jukebox" => c.field(ItemStack, d, "RecordItem"),
        "minecraft:brushable_block" => c.field(ItemStack, d, "item"),
        "minecraft:beehive" => c.list_path(Entity, d, "Bees", &["EntityData"]),
        "minecraft:command_block" => {
            c.field(Command, d, "Command");
            c.fields(TextComponent, d, &["CustomName", "LastOutput"]);
        }
        _ => {}
    }
}

fn legacy_stack(d: &mut MapTag, c: Context<'_>) {
    c.field(ItemName, d, "id");
    let id = d.str("id").to_owned();
    let Some(tag) = d.map_mut("tag") else {
        return;
    };
    for list in ["Items", "ChargedProjectiles"] {
        c.list(ItemStack, tag, list);
    }
    if id == "minecraft:written_book" {
        c.list(TextComponent, tag, "pages");
        c.list(TextComponent, tag, "filtered_pages");
    }
    if let Some(display) = tag.map_mut("display") {
        c.field(TextComponent, display, "Name");
        c.list(TextComponent, display, "Lore");
    }
    let entity_id = id
        .split_once("_spawn_egg")
        .map(|(entity, _)| entity)
        .or_else(|| lookup(ITEM_ENTITIES, &id));
    walk_embedded(tag, c, Entity, "EntityTag", entity_id);
    walk_embedded(
        tag,
        c,
        TileEntity,
        "BlockEntityTag",
        lookup(ITEM_BLOCK_ENTITIES, &id),
    );
    c.list(BlockName, tag, "CanDestroy");
    c.list(BlockName, tag, "CanPlaceOn");
}

fn walk_embedded(d: &mut MapTag, c: Context<'_>, kind: DataTypeId, key: &str, id: Option<&str>) {
    let Some(root) = d.map_mut(key) else {
        return;
    };
    if let Some(id) = id.filter(|_| root.get("id").and_then(NbtValue::as_str).is_none()) {
        root.set("id", id);
    }
    c.field(kind, d, key);
}

const ITEM_ENTITIES: &[(&str, &str)] = &[
    ("minecraft:armor_stand", "minecraft:armor_stand"),
    ("minecraft:painting", "minecraft:painting"),
    ("minecraft:boat", "minecraft:boat"),
    ("minecraft:oak_boat", "minecraft:boat"),
    ("minecraft:oak_chest_boat", "minecraft:chest_boat"),
    ("minecraft:spruce_boat", "minecraft:boat"),
    ("minecraft:spruce_chest_boat", "minecraft:chest_boat"),
    ("minecraft:birch_boat", "minecraft:boat"),
    ("minecraft:birch_chest_boat", "minecraft:chest_boat"),
    ("minecraft:jungle_boat", "minecraft:boat"),
    ("minecraft:jungle_chest_boat", "minecraft:chest_boat"),
    ("minecraft:acacia_boat", "minecraft:boat"),
    ("minecraft:acacia_chest_boat", "minecraft:chest_boat"),
    ("minecraft:cherry_boat", "minecraft:boat"),
    ("minecraft:cherry_chest_boat", "minecraft:chest_boat"),
    ("minecraft:dark_oak_boat", "minecraft:boat"),
    ("minecraft:dark_oak_chest_boat", "minecraft:chest_boat"),
    ("minecraft:mangrove_boat", "minecraft:boat"),
    ("minecraft:mangrove_chest_boat", "minecraft:chest_boat"),
    ("minecraft:bamboo_raft", "minecraft:boat"),
    ("minecraft:bamboo_chest_raft", "minecraft:chest_boat"),
    ("minecraft:minecart", "minecraft:minecart"),
    ("minecraft:chest_minecart", "minecraft:chest_minecart"),
    ("minecraft:furnace_minecart", "minecraft:furnace_minecart"),
    ("minecraft:tnt_minecart", "minecraft:tnt_minecart"),
    ("minecraft:hopper_minecart", "minecraft:hopper_minecart"),
    ("minecraft:item_frame", "minecraft:item_frame"),
    ("minecraft:glow_item_frame", "minecraft:glow_item_frame"),
    ("minecraft:pufferfish_bucket", "minecraft:pufferfish"),
    ("minecraft:salmon_bucket", "minecraft:salmon"),
    ("minecraft:cod_bucket", "minecraft:cod"),
    ("minecraft:tropical_fish_bucket", "minecraft:tropical_fish"),
    ("minecraft:axolotl_bucket", "minecraft:axolotl"),
    ("minecraft:tadpole_bucket", "minecraft:tadpole"),
];

const ITEM_BLOCK_ENTITIES: &[(&str, &str)] = &[
    ("minecraft:furnace", "minecraft:furnace"),
    ("minecraft:lit_furnace", "minecraft:furnace"),
    ("minecraft:chest", "minecraft:chest"),
    ("minecraft:trapped_chest", "minecraft:chest"),
    ("minecraft:ender_chest", "minecraft:ender_chest"),
    ("minecraft:jukebox", "minecraft:jukebox"),
    ("minecraft:dispenser", "minecraft:dispenser"),
    ("minecraft:dropper", "minecraft:dropper"),
    ("minecraft:sign", "minecraft:sign"),
    ("minecraft:mob_spawner", "minecraft:mob_spawner"),
    ("minecraft:spawner", "minecraft:mob_spawner"),
    ("minecraft:noteblock", "minecraft:noteblock"),
    ("minecraft:brewing_stand", "minecraft:brewing_stand"),
    ("minecraft:enhanting_table", "minecraft:enchanting_table"),
    ("minecraft:command_block", "minecraft:command_block"),
    ("minecraft:beacon", "minecraft:beacon"),
    ("minecraft:skull", "minecraft:skull"),
    ("minecraft:daylight_detector", "minecraft:daylight_detector"),
    ("minecraft:hopper", "minecraft:hopper"),
    ("minecraft:banner", "minecraft:banner"),
    ("minecraft:flower_pot", "minecraft:flower_pot"),
    (
        "minecraft:repeating_command_block",
        "minecraft:command_block",
    ),
    ("minecraft:chain_command_block", "minecraft:command_block"),
    ("minecraft:shulker_box", "minecraft:shulker_box"),
    ("minecraft:white_shulker_box", "minecraft:shulker_box"),
    ("minecraft:orange_shulker_box", "minecraft:shulker_box"),
    ("minecraft:magenta_shulker_box", "minecraft:shulker_box"),
    ("minecraft:light_blue_shulker_box", "minecraft:shulker_box"),
    ("minecraft:yellow_shulker_box", "minecraft:shulker_box"),
    ("minecraft:lime_shulker_box", "minecraft:shulker_box"),
    ("minecraft:pink_shulker_box", "minecraft:shulker_box"),
    ("minecraft:gray_shulker_box", "minecraft:shulker_box"),
    ("minecraft:silver_shulker_box", "minecraft:shulker_box"),
    ("minecraft:cyan_shulker_box", "minecraft:shulker_box"),
    ("minecraft:purple_shulker_box", "minecraft:shulker_box"),
    ("minecraft:blue_shulker_box", "minecraft:shulker_box"),
    ("minecraft:brown_shulker_box", "minecraft:shulker_box"),
    ("minecraft:green_shulker_box", "minecraft:shulker_box"),
    ("minecraft:red_shulker_box", "minecraft:shulker_box"),
    ("minecraft:black_shulker_box", "minecraft:shulker_box"),
    ("minecraft:bed", "minecraft:bed"),
    ("minecraft:light_gray_shulker_box", "minecraft:shulker_box"),
    ("minecraft:white_banner", "minecraft:banner"),
    ("minecraft:orange_banner", "minecraft:banner"),
    ("minecraft:magenta_banner", "minecraft:banner"),
    ("minecraft:light_blue_banner", "minecraft:banner"),
    ("minecraft:yellow_banner", "minecraft:banner"),
    ("minecraft:lime_banner", "minecraft:banner"),
    ("minecraft:pink_banner", "minecraft:banner"),
    ("minecraft:gray_banner", "minecraft:banner"),
    ("minecraft:silver_banner", "minecraft:banner"),
    ("minecraft:cyan_banner", "minecraft:banner"),
    ("minecraft:purple_banner", "minecraft:banner"),
    ("minecraft:blue_banner", "minecraft:banner"),
    ("minecraft:brown_banner", "minecraft:banner"),
    ("minecraft:green_banner", "minecraft:banner"),
    ("minecraft:red_banner", "minecraft:banner"),
    ("minecraft:black_banner", "minecraft:banner"),
    ("minecraft:standing_sign", "minecraft:sign"),
    ("minecraft:wall_sign", "minecraft:sign"),
    ("minecraft:piston_head", "minecraft:piston"),
    (
        "minecraft:daylight_detector_inverted",
        "minecraft:daylight_detector",
    ),
    ("minecraft:unpowered_comparator", "minecraft:comparator"),
    ("minecraft:powered_comparator", "minecraft:comparator"),
    ("minecraft:wall_banner", "minecraft:banner"),
    ("minecraft:standing_banner", "minecraft:banner"),
    ("minecraft:structure_block", "minecraft:structure_block"),
    ("minecraft:end_portal", "minecraft:end_portal"),
    ("minecraft:end_gateway", "minecraft:end_gateway"),
    ("minecraft:shield", "minecraft:banner"),
    ("minecraft:white_bed", "minecraft:bed"),
    ("minecraft:orange_bed", "minecraft:bed"),
    ("minecraft:magenta_bed", "minecraft:bed"),
    ("minecraft:light_blue_bed", "minecraft:bed"),
    ("minecraft:yellow_bed", "minecraft:bed"),
    ("minecraft:lime_bed", "minecraft:bed"),
    ("minecraft:pink_bed", "minecraft:bed"),
    ("minecraft:gray_bed", "minecraft:bed"),
    ("minecraft:silver_bed", "minecraft:bed"),
    ("minecraft:cyan_bed", "minecraft:bed"),
    ("minecraft:purple_bed", "minecraft:bed"),
    ("minecraft:blue_bed", "minecraft:bed"),
    ("minecraft:brown_bed", "minecraft:bed"),
    ("minecraft:green_bed", "minecraft:bed"),
    ("minecraft:red_bed", "minecraft:bed"),
    ("minecraft:black_bed", "minecraft:bed"),
    ("minecraft:oak_sign", "minecraft:sign"),
    ("minecraft:spruce_sign", "minecraft:sign"),
    ("minecraft:birch_sign", "minecraft:sign"),
    ("minecraft:jungle_sign", "minecraft:sign"),
    ("minecraft:acacia_sign", "minecraft:sign"),
    ("minecraft:dark_oak_sign", "minecraft:sign"),
    ("minecraft:crimson_sign", "minecraft:sign"),
    ("minecraft:warped_sign", "minecraft:sign"),
    ("minecraft:skeleton_skull", "minecraft:skull"),
    ("minecraft:wither_skeleton_skull", "minecraft:skull"),
    ("minecraft:zombie_head", "minecraft:skull"),
    ("minecraft:player_head", "minecraft:skull"),
    ("minecraft:creeper_head", "minecraft:skull"),
    ("minecraft:dragon_head", "minecraft:skull"),
    ("minecraft:barrel", "minecraft:barrel"),
    ("minecraft:conduit", "minecraft:conduit"),
    ("minecraft:smoker", "minecraft:smoker"),
    ("minecraft:blast_furnace", "minecraft:blast_furnace"),
    ("minecraft:lectern", "minecraft:lectern"),
    ("minecraft:bell", "minecraft:bell"),
    ("minecraft:jigsaw", "minecraft:jigsaw"),
    ("minecraft:campfire", "minecraft:campfire"),
    ("minecraft:bee_nest", "minecraft:beehive"),
    ("minecraft:beehive", "minecraft:beehive"),
    ("minecraft:sculk_sensor", "minecraft:sculk_sensor"),
    ("minecraft:decorated_pot", "minecraft:decorated_pot"),
    ("minecraft:crafter", "minecraft:crafter"),
    ("minecraft:enchanting_table", "minecraft:enchanting_table"),
    ("minecraft:comparator", "minecraft:comparator"),
    ("minecraft:light_gray_bed", "minecraft:bed"),
    ("minecraft:light_gray_banner", "minecraft:banner"),
    ("minecraft:soul_campfire", "minecraft:campfire"),
    ("minecraft:sculk_catalyst", "minecraft:sculk_catalyst"),
    ("minecraft:mangrove_sign", "minecraft:sign"),
    ("minecraft:sculk_shrieker", "minecraft:sculk_shrieker"),
    (
        "minecraft:chiseled_bookshelf",
        "minecraft:chiseled_bookshelf",
    ),
    ("minecraft:bamboo_sign", "minecraft:sign"),
    ("minecraft:oak_hanging_sign", "minecraft:sign"),
    ("minecraft:spruce_hanging_sign", "minecraft:sign"),
    ("minecraft:birch_hanging_sign", "minecraft:sign"),
    ("minecraft:jungle_hanging_sign", "minecraft:sign"),
    ("minecraft:acacia_hanging_sign", "minecraft:sign"),
    ("minecraft:dark_oak_hanging_sign", "minecraft:sign"),
    ("minecraft:mangrove_hanging_sign", "minecraft:sign"),
    ("minecraft:bamboo_hanging_sign", "minecraft:sign"),
    ("minecraft:crimson_hanging_sign", "minecraft:sign"),
    ("minecraft:warped_hanging_sign", "minecraft:sign"),
    ("minecraft:piglin_head", "minecraft:skull"),
    ("minecraft:suspicious_sand", "minecraft:brushable_block"),
    ("minecraft:cherry_sign", "minecraft:sign"),
    ("minecraft:cherry_hanging_sign", "minecraft:sign"),
    ("minecraft:suspicious_gravel", "minecraft:brushable_block"),
    (
        "minecraft:calibrated_sculk_sensor",
        "minecraft:calibrated_sculk_sensor",
    ),
    ("minecraft:trial_spawner", "minecraft:trial_spawner"),
    ("minecraft:vault", "minecraft:vault"),
];
