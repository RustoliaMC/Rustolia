//! Nested NBT traversal selected by the target schema.
use super::{
    DataTypeId::{self, *},
    MapTag, NbtValue as Tag, Version,
    legacy::{item_name, table},
    names::lookup,
    registry::Context,
    walker_schema::WALKERS,
};

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Field(DataTypeId, &'static [&'static str]),
    List(DataTypeId, &'static [&'static str]),
    EntityRoot,
    Spawner,
    Trades,
    Villager,
    TraderLlama,
    LevelRoot,
    Item,
    ChunkRoot,
    MapData,
    Scoreboard,
    StructureIndices,
    StructureRoot,
    Equipment,
    SpawnerContents,
    PlayerRoot,
    HotbarRoot,
    AdvancementCriteria,
    StatsRoot,
    ObjectiveRoot,
    Feature,
}

pub(crate) fn walk(
    kind: DataTypeId,
    id: Option<&str>,
    version: Version,
    value: &mut Tag,
    ctx: Context,
) {
    for &(_, _, _, _, op) in WALKERS.iter().filter(|&&(n, step, ty, name, _)| {
        ty == kind && name == id && version == Version::new(n, step)
    }) {
        apply_value(op, version, value, ctx);
    }
}

pub(crate) fn apply_value(op: Operation, version: Version, value: &mut Tag, ctx: Context) {
    if let Operation::Spawner = op {
        ctx.child(UntaggedSpawner, value);
    } else if let Some(map) = value.as_map_mut() {
        apply(op, version, map, ctx);
    }
}

fn apply(op: Operation, version: Version, map: &mut MapTag, ctx: Context) {
    use Operation::*;
    let major = version.data_version;
    match op {
        Field(kind, fields) => {
            for field in fields {
                ctx.field(kind, map, field);
            }
        }
        List(kind, fields) => {
            for field in fields {
                ctx.list(kind, map, field);
            }
        }
        EntityRoot => {
            if major == 99 {
                ctx.field(Entity, map, "Riding");
            } else {
                ctx.list(Entity, map, "Passengers");
            }
            if major >= 1458 {
                ctx.field(TextComponent, map, "CustomName");
            }
            let mut entity = Tag::Compound(std::mem::take(map));
            ctx.child(EntityEquipment, &mut entity);
            if let Tag::Compound(equipment) = entity {
                *map = equipment;
            }
        }
        Equipment => {
            ctx.list(ItemStack, map, "ArmorItems");
            ctx.list(ItemStack, map, "HandItems");
            ctx.field(ItemStack, map, "body_armor_item");
            ctx.field(ItemStack, map, "saddle");
        }
        Spawner => {}
        SpawnerContents => {
            list_fields(ctx, map, "SpawnPotentials", Entity, "Entity");
            ctx.field(Entity, map, "SpawnData");
        }
        TraderLlama => {
            ctx.field(ItemStack, map, "SaddleItem");
            ctx.field(ItemStack, map, "DecorItem");
            ctx.list(ItemStack, map, "Items");
        }
        Trades | Villager => {
            if matches!(op, Villager) {
                ctx.list(ItemStack, map, "Inventory");
            }
            if let Some(offers) = map.map_mut("Offers") {
                ctx.list(VillagerTrade, offers, "Recipes");
            }
        }
        LevelRoot => {
            list_fields(ctx, map, "CustomBossEvents", TextComponent, "Name");
            // The lightweight level has no walkers in this version range.
        }
        Item => item(map, ctx, major >= 704),
        ChunkRoot => {
            if let Some(level) = map.map_mut("Level") {
                ctx.list(Entity, level, "Entities");
                ctx.list(TileEntity, level, "TileEntities");
                list_fields(ctx, level, "TileTicks", BlockName, "i");
                if major >= 1451 {
                    for section in level.maps_mut("Sections") {
                        ctx.list(BlockState, section, "Palette");
                    }
                }
                if major >= 1466
                    && let Some(starts) = level
                        .map_mut("Structures")
                        .and_then(|s| s.map_mut("Starts"))
                {
                    for start in starts.values_mut() {
                        ctx.child(StructureFeature, start);
                    }
                }
            }
        }
        MapData => {
            if major == 99 {
                list_fields(ctx, map, "banners", TextComponent, "Name");
            }
            if let Some(data) = map.map_mut("data") {
                list_fields(ctx, data, "banners", TextComponent, "Name");
            }
        }
        Scoreboard => {
            if let Some(data) = map.map_mut("data") {
                ctx.list(Objective, data, "Objectives");
                ctx.list(Team, data, "Teams");
                list_fields(ctx, data, "PlayerScores", TextComponent, "display");
            }
        }
        StructureIndices => {
            if let Some(features) = map
                .map_mut("data")
                .and_then(|data| data.map_mut("Features"))
            {
                for feature in features.values_mut() {
                    ctx.child(StructureFeature, feature);
                }
            }
        }
        StructureRoot => {
            list_fields(ctx, map, "entities", Entity, "nbt");
            list_fields(ctx, map, "blocks", TileEntity, "nbt");
            ctx.list(BlockState, map, "palette");
            if let Some(palettes) = map.list_mut("palettes") {
                for palette in palettes.iter_mut().filter_map(Tag::as_list_mut) {
                    for state in palette {
                        ctx.child(BlockState, state);
                    }
                }
            }
        }
        PlayerRoot => {
            if let Some(vehicle) = map.map_mut("RootVehicle") {
                ctx.field(Entity, vehicle, "Entity");
            }
            ctx.list(Entity, map, "ender_pearls");
            if major >= 1022 {
                ctx.list(ItemStack, map, "Inventory");
                ctx.list(ItemStack, map, "EnderItems");
                ctx.field(Entity, map, "ShoulderEntityLeft");
                ctx.field(Entity, map, "ShoulderEntityRight");
                if let Some(book) = map.map_mut("recipeBook") {
                    ctx.list(Recipe, book, "recipes");
                    ctx.list(Recipe, book, "toBeDisplayed");
                }
            }
            if major >= 1458 {
                ctx.field(TextComponent, map, "CustomName");
            }
        }
        HotbarRoot => {
            for row in map.values_mut().filter_map(Tag::as_list_mut) {
                for item in row {
                    ctx.child(ItemStack, item);
                }
            }
        }
        AdvancementCriteria => {
            for (advancement, kind) in [
                ("minecraft:adventure/adventuring_time", Biome),
                ("minecraft:adventure/kill_a_mob", EntityName),
                ("minecraft:adventure/kill_all_mobs", EntityName),
                ("minecraft:adventure/bred_all_animals", EntityName),
            ] {
                if let Some(criteria) = map
                    .map_mut(advancement)
                    .and_then(|entry| entry.map_mut("criteria"))
                {
                    ctx.keys(kind, criteria);
                }
            }
        }
        StatsRoot => {
            if let Some(stats) = map.map_mut("stats") {
                for category in stats.keys().cloned().collect::<Vec<_>>() {
                    if let Some(kind) = stat_kind(&category)
                        && let Some(group) = stats.map_mut(&category)
                    {
                        ctx.keys(kind, group);
                    }
                }
            }
        }
        ObjectiveRoot => {
            ctx.field(TextComponent, map, "DisplayName");
            if let Some(criteria) = map.map_mut("CriteriaType")
                && let Some(kind) = stat_kind(criteria.str("type"))
            {
                ctx.field(kind, criteria, "id");
            }
        }
        Feature => {
            for child in map.maps_mut("Children") {
                for field in ["CA", "CB", "CC", "CD"] {
                    ctx.field(BlockState, child, field);
                }
            }
            if major >= 1466 {
                ctx.field(Biome, map, "biome");
            }
        }
    }
}

fn list_fields(ctx: Context, map: &mut MapTag, list: &str, kind: DataTypeId, field: &str) {
    for entry in map.maps_mut(list) {
        ctx.field(kind, entry, field);
    }
}

fn stat_kind(category: &str) -> Option<DataTypeId> {
    match category {
        "minecraft:mined" => Some(BlockName),
        "minecraft:crafted"
        | "minecraft:used"
        | "minecraft:broken"
        | "minecraft:picked_up"
        | "minecraft:dropped" => Some(ItemName),
        "minecraft:killed" | "minecraft:killed_by" => Some(EntityName),
        _ => None,
    }
}

fn item(data: &mut MapTag, ctx: Context, modern: bool) {
    ctx.field(ItemName, data, "id");
    let id = data
        .string("id")
        .or_else(|| {
            if modern {
                None
            } else {
                item_name(data.integer("id")?).map(str::to_owned)
            }
        })
        .unwrap_or_default();
    let Some(tag) = data.map_mut("tag") else {
        return;
    };

    ctx.list(ItemStack, tag, "Items");
    ctx.list(ItemStack, tag, "ChargedProjectiles");
    if id == "minecraft:written_book" {
        ctx.list(TextComponent, tag, "pages");
        ctx.list(TextComponent, tag, "filtered_pages");
    }
    if modern
        && ctx.to.data_version >= 1458
        && let Some(display) = tag.map_mut("display")
    {
        ctx.field(TextComponent, display, "Name");
        if ctx.to.data_version >= 1803 {
            ctx.list(TextComponent, display, "Lore");
        }
    }

    let mapped_entity = if modern {
        id.split_once("_spawn_egg").map(|(id, _)| id).or_else(|| {
            let table = if ctx.from.data_version >= 705 {
                table!("item_entity_modern")
            } else {
                table!("item_entity_legacy")
            };
            lookup(table, &id)
        })
    } else {
        match id.as_str() {
            "minecraft:armor_stand" => Some("ArmorStand"),
            "minecraft:item_frame" => Some("ItemFrame"),
            "minecraft:painting" => Some("Painting"),
            _ => None,
        }
    };
    embedded(ctx, tag, "EntityTag", Entity, mapped_entity, modern);
    let tile_table = if modern {
        table!("item_tile_704")
    } else {
        table!("item_tile_99")
    };
    let tile = if modern && id == "minecraft:suspicious_sand" {
        Some("minecraft:suspicious_sand")
    } else {
        lookup(tile_table, &id)
    };
    embedded(ctx, tag, "BlockEntityTag", TileEntity, tile, modern);
    ctx.list(BlockName, tag, "CanDestroy");
    ctx.list(BlockName, tag, "CanPlaceOn");
}

fn embedded(
    ctx: Context,
    tag: &mut MapTag,
    field: &str,
    kind: DataTypeId,
    id: Option<&str>,
    modern: bool,
) {
    let Some(value) = tag.get_mut(field) else {
        return;
    };
    let Some(map) = value.as_map_mut() else {
        return;
    };
    let missing = map.get("id").and_then(Tag::as_str).is_none();
    if let Some(id) = id
        && (missing || (!modern && kind == TileEntity))
    {
        map.set("id", id);
    }
    ctx.child(kind, value);
    if !modern
        && missing
        && id.is_some()
        && let Some(map) = value.as_map_mut()
    {
        map.remove("id");
    }
}
