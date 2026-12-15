use super::{
    MapTag, Tag, Version,
    ir::{Fields, map, namespaced},
    registry::{DataTypeId, DataTypeId::*, Result},
};

type Visitor<'a> = dyn FnMut(DataTypeId, &mut Tag) -> Result + 'a;

/// A schema path. "*" visits list elements and "{}" visits compound values.
type Path = (DataTypeId, &'static [&'static str]);

fn visit(tag: &mut Tag, path: &[&str], kind: DataTypeId, walk: &mut Visitor<'_>) -> Result {
    match path.split_first() {
        Some((&"*", next)) => {
            for tag in tag.as_list_mut().into_iter().flatten() {
                visit(tag, next, kind, walk)?;
            }
        }
        Some((&"{}", next)) => {
            if let Some(map) = tag.as_map_mut() {
                for tag in map.values_mut() {
                    visit(tag, next, kind, walk)?;
                }
            }
        }
        Some((&key, next)) => {
            if let Some(tag) = tag.as_map_mut().and_then(|map| map.get_mut(key)) {
                visit(tag, next, kind, walk)?;
            }
        }
        None => walk(kind, tag)?,
    }
    Ok(())
}

fn paths(tag: &mut Tag, paths: &[Path], walk: &mut Visitor<'_>) -> Result {
    for &(kind, path) in paths {
        visit(tag, path, kind, walk)?;
    }
    Ok(())
}

macro_rules! schema {
    ($name:ident: $($kind:ident => [$($path:literal),*]),+ $(,)?) => {
        pub(super) fn $name(tag: &mut Tag, walk: &mut Visitor<'_>) -> Result {
            paths(tag, &[$(($kind, &[$($path),*])),+], walk)
        }
    };
}

schema!(walk_bees: Entity => ["Bees", "*", "EntityData"]);
schema!(walk_inventory: ItemStack => ["Inventory", "*"]);
schema!(walk_items: ItemStack => ["Items", "*"]);
schema!(walk_item_upper: ItemStack => ["Item"]);
schema!(walk_item: ItemStack => ["item"]);
schema!(walk_game_event: GameEventName => ["listener", "event", "game_event"]);
schema!(walk_block_display: BlockState => ["block_state"]);
schema!(walk_text_display: TextComponent => ["text"]);
schema!(walk_shards: ItemName => ["shards", "*"]);
schema!(walk_sherds: ItemName => ["sherds", "*"]);
schema!(walk_legacy_sign:
    TextComponent => ["Text1"], TextComponent => ["Text2"],
    TextComponent => ["Text3"], TextComponent => ["Text4"],
    TextComponent => ["FilteredText1"], TextComponent => ["FilteredText2"],
    TextComponent => ["FilteredText3"], TextComponent => ["FilteredText4"],
);
schema!(walk_sign:
    TextComponent => ["front_text", "messages", "*"], TextComponent => ["front_text", "filtered_messages", "*"],
    TextComponent => ["back_text", "messages", "*"], TextComponent => ["back_text", "filtered_messages", "*"],
);
schema!(walk_spawner:
    Entity => ["SpawnPotentials", "*", "data", "entity"],
    Entity => ["SpawnData", "entity"],
);
schema!(walk_height_chunk:
    Entity => ["Level", "Entities", "*"], TileEntity => ["Level", "TileEntities", "*"],
    BlockName => ["Level", "TileTicks", "*", "i"],
    Biome => ["Level", "Sections", "*", "biomes", "palette", "*"],
    BlockState => ["Level", "Sections", "*", "block_states", "palette", "*"],
    StructureFeature => ["Level", "Structures", "Starts", "{}"],
);
schema!(walk_flat_chunk:
    Entity => ["entities", "*"], TileEntity => ["block_entities", "*"],
    BlockName => ["block_ticks", "*", "i"],
    Biome => ["sections", "*", "biomes", "palette", "*"],
    BlockState => ["sections", "*", "block_states", "palette", "*"],
    StructureFeature => ["structures", "starts", "{}"],
);
schema!(walk_neighbor_chunk:
    Entity => ["entities", "*"], TileEntity => ["block_entities", "*"],
    BlockName => ["block_ticks", "*", "i"], BlockName => ["UpgradeData", "neighbor_block_ticks", "*", "i"],
    Biome => ["sections", "*", "biomes", "palette", "*"],
    BlockState => ["sections", "*", "block_states", "palette", "*"],
    StructureFeature => ["structures", "starts", "{}"],
);

pub(super) fn walk_furnace(tag: &mut Tag, walk: &mut Visitor<'_>) -> Result {
    walk_items(tag, walk)?;
    visit(tag, &["CustomName"], TextComponent, walk)?;
    if let Some(data) = tag.as_map_mut() {
        walk_keys(data, "RecipesUsed", Recipe, walk)?;
    }
    Ok(())
}

pub(super) fn walk_early_worldgen(tag: &mut Tag, walk: &mut Visitor<'_>) -> Result {
    worldgen(tag, false, walk)
}

pub(super) fn walk_worldgen(tag: &mut Tag, walk: &mut Visitor<'_>) -> Result {
    worldgen(tag, true, walk)
}

fn worldgen(tag: &mut Tag, preset: bool, walk: &mut Visitor<'_>) -> Result {
    let Some(dimensions) = tag.as_map_mut().and_then(|root| root.map_mut("dimensions")) else {
        return Ok(());
    };
    for generator in dimensions
        .values_mut()
        .filter_map(Tag::as_map_mut)
        .filter_map(|dim| dim.get_mut("generator"))
    {
        match generator
            .as_map()
            .and_then(|generator| generator.str("type"))
        {
            Some("minecraft:flat") => paths(
                generator,
                &[
                    (Biome, &["settings", "biome"]),
                    (BlockName, &["settings", "layers", "*", "block"]),
                ],
                walk,
            )?,
            Some("minecraft:noise") => {
                paths(
                    generator,
                    &[
                        (BlockName, &["settings", "default_block"]),
                        (BlockName, &["settings", "default_fluid"]),
                    ],
                    walk,
                )?;
                let Some(source) = generator
                    .as_map_mut()
                    .and_then(|generator| generator.get_mut("biome_source"))
                else {
                    continue;
                };
                match source.as_map().and_then(|source| source.str("type")) {
                    Some("minecraft:fixed") => visit(source, &["biome"], Biome, walk)?,
                    Some("minecraft:multi_noise") => {
                        if preset {
                            visit(
                                source,
                                &["preset"],
                                MultiNoiseBiomeSourceParameterList,
                                walk,
                            )?;
                        }
                        visit(source, &["biomes", "*", "biome"], Biome, walk)?;
                    }
                    Some("minecraft:checkerboard") => visit(source, &["biomes", "*"], Biome, walk)?,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn walk_existing(
    kind: DataTypeId,
    from: Version,
    to: Version,
    tag: &mut Tag,
    walk: &mut Visitor<'_>,
) -> Result {
    match kind {
        Stats => walk_stats(tag, walk),
        Objective => walk_objective(tag, walk),
        Advancements => walk_advancements(tag, walk),
        Level => walk(LightweightLevel, tag),
        Player => paths(
            tag,
            &[
                (Entity, &["RootVehicle", "Entity"]),
                (Entity, &["ender_pearls", "*"]),
                (ItemStack, &["Inventory", "*"]),
                (ItemStack, &["EnderItems", "*"]),
                (Entity, &["ShoulderEntityLeft"]),
                (Entity, &["ShoulderEntityRight"]),
                (Recipe, &["recipeBook", "recipes", "*"]),
                (Recipe, &["recipeBook", "toBeDisplayed", "*"]),
                (TextComponent, &["CustomName"]),
            ],
            walk,
        ),
        Chunk => paths(
            tag,
            &[
                (Entity, &["Level", "Entities", "*"]),
                (TileEntity, &["Level", "TileEntities", "*"]),
                (BlockName, &["Level", "TileTicks", "*", "i"]),
                (BlockState, &["Level", "Sections", "*", "Palette", "*"]),
                (StructureFeature, &["Level", "Structures", "Starts", "{}"]),
            ],
            walk,
        ),
        EntityChunk => visit(tag, &["Entities", "*"], Entity, walk),
        Entity => walk_existing_entity(tag, to, walk),
        TileEntity => walk_existing_tile_entity(tag, to, walk),
        ItemStack => walk_existing_item(tag, from, walk),
        UntaggedSpawner => paths(
            tag,
            &[
                (Entity, &["SpawnData"]),
                (Entity, &["SpawnPotentials", "*", "Entity"]),
            ],
            walk,
        ),
        Structure => paths(
            tag,
            &[
                (Entity, &["entities", "*", "nbt"]),
                (TileEntity, &["blocks", "*", "nbt"]),
                (BlockState, &["palette", "*"]),
                (BlockState, &["palettes", "*", "*"]),
            ],
            walk,
        ),
        StructureFeature => paths(
            tag,
            &[
                (BlockState, &["Children", "*", "CA"]),
                (BlockState, &["Children", "*", "CB"]),
                (BlockState, &["Children", "*", "CC"]),
                (BlockState, &["Children", "*", "CD"]),
                (Biome, &["biome"]),
            ],
            walk,
        ),
        SavedDataStructureFeatureIndices => {
            visit(tag, &["data", "Features", "{}"], StructureFeature, walk)
        }
        SavedDataScoreboard => paths(
            tag,
            &[
                (Objective, &["data", "Objectives", "*"]),
                (TextComponent, &["data", "PlayerScores", "*", "display"]),
            ],
            walk,
        ),
        Hotbar => visit(tag, &["{}", "*"], ItemStack, walk),
        VillagerTrade => paths(
            tag,
            &[
                (ItemStack, &["buy"]),
                (ItemStack, &["buyB"]),
                (ItemStack, &["sell"]),
            ],
            walk,
        ),
        _ => Ok(()),
    }
}

fn walk_existing_entity(tag: &mut Tag, to: Version, walk: &mut Visitor<'_>) -> Result {
    paths(
        tag,
        &[
            (Entity, &["Passengers", "*"]),
            (TextComponent, &["CustomName"]),
            (ItemStack, &["ArmorItems", "*"]),
            (ItemStack, &["HandItems", "*"]),
            (ItemStack, &["body_armor_item"]),
            (ItemStack, &["saddle"]),
        ],
        walk,
    )?;
    let id = tag
        .as_map()
        .and_then(|map| map.str("id"))
        .unwrap_or_default();
    match id {
        "minecraft:villager" | "minecraft:wandering_trader" => paths(
            tag,
            &[
                (ItemStack, &["Inventory", "*"]),
                (VillagerTrade, &["Offers", "Recipes", "*"]),
            ],
            walk,
        ),
        "minecraft:zombie_villager" => visit(tag, &["Offers", "Recipes", "*"], VillagerTrade, walk),
        "minecraft:item" | "minecraft:item_frame" => walk_item_upper(tag, walk),
        "minecraft:potion" if to.major < 2511 => visit(tag, &["Potion"], ItemStack, walk),
        "minecraft:falling_block" => paths(
            tag,
            &[
                (BlockState, &["BlockState"]),
                (TileEntity, &["TileEntityData"]),
            ],
            walk,
        ),
        "minecraft:enderman" => visit(tag, &["carriedBlockState"], BlockState, walk),
        "minecraft:firework_rocket" => visit(tag, &["FireworksItem"], ItemStack, walk),
        "minecraft:arrow" | "minecraft:spectral_arrow" | "minecraft:trident" => {
            visit(tag, &["inBlockState"], BlockState, walk)
        }
        "minecraft:horse" => paths(
            tag,
            &[(ItemStack, &["ArmorItem"]), (ItemStack, &["SaddleItem"])],
            walk,
        ),
        "minecraft:donkey" | "minecraft:mule" => paths(
            tag,
            &[(ItemStack, &["Items", "*"]), (ItemStack, &["SaddleItem"])],
            walk,
        ),
        "minecraft:llama" | "minecraft:trader_llama" => paths(
            tag,
            &[
                (ItemStack, &["Items", "*"]),
                (ItemStack, &["DecorItem"]),
                (ItemStack, &["SaddleItem"]),
            ],
            walk,
        ),
        "minecraft:skeleton_horse" | "minecraft:zombie_horse" => {
            visit(tag, &["SaddleItem"], ItemStack, walk)
        }
        "minecraft:chest_minecart" | "minecraft:hopper_minecart" => paths(
            tag,
            &[
                (BlockState, &["DisplayState"]),
                (ItemStack, &["Items", "*"]),
            ],
            walk,
        ),
        "minecraft:spawner_minecart" => {
            visit(tag, &["DisplayState"], BlockState, walk)?;
            walk(UntaggedSpawner, tag)
        }
        id if id.ends_with("minecart") => visit(tag, &["DisplayState"], BlockState, walk),
        _ => Ok(()),
    }
}

pub(super) fn walk_existing_tile_entity(
    tag: &mut Tag,
    to: Version,
    walk: &mut Visitor<'_>,
) -> Result {
    match tag
        .as_map()
        .and_then(|map| map.str("id"))
        .unwrap_or_default()
    {
        "minecraft:sign" if to.major < 3439 => walk_legacy_sign(tag, walk),
        "minecraft:chest"
        | "minecraft:trapped_chest"
        | "minecraft:shulker_box"
        | "minecraft:brewing_stand"
        | "minecraft:dispenser"
        | "minecraft:dropper"
        | "minecraft:hopper"
        | "minecraft:barrel" => {
            walk_items(tag, walk)?;
            visit(tag, &["CustomName"], TextComponent, walk)
        }
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" if to.major < 2501 => {
            walk_items(tag, walk)
        }
        "minecraft:campfire" => walk_items(tag, walk),
        "minecraft:jukebox" => visit(tag, &["RecordItem"], ItemStack, walk),
        "minecraft:piston" => visit(tag, &["blockState"], BlockState, walk),
        "minecraft:mob_spawner" => walk(UntaggedSpawner, tag),
        "minecraft:command_block" => paths(
            tag,
            &[
                (TextComponent, &["LastOutput"]),
                (TextComponent, &["CustomName"]),
            ],
            walk,
        ),
        _ => Ok(()),
    }
}

pub(super) fn walk_existing_item(tag: &mut Tag, from: Version, walk: &mut Visitor<'_>) -> Result {
    visit(tag, &["id"], ItemName, walk)?;
    let id = tag
        .as_map()
        .and_then(|map| map.str("id"))
        .unwrap_or_default()
        .to_owned();
    paths(
        tag,
        &[
            (ItemStack, &["tag", "Items", "*"]),
            (ItemStack, &["tag", "ChargedProjectiles", "*"]),
            (TextComponent, &["tag", "display", "Name"]),
            (TextComponent, &["tag", "display", "Lore", "*"]),
        ],
        walk,
    )?;
    if id == "minecraft:written_book" {
        paths(
            tag,
            &[
                (TextComponent, &["tag", "pages", "*"]),
                (TextComponent, &["tag", "filtered_pages", "*"]),
            ],
            walk,
        )?;
    }
    let entity_id = id.split_once("_spawn_egg").map(|(id, _)| id).or_else(|| {
        super::names::ITEM_ENTITIES
            .iter()
            .find_map(|&(item, entity)| (item == id).then_some(entity))
    });
    let block_id = if from.major < 3438 && id == "minecraft:suspicious_sand" {
        Some("minecraft:suspicious_sand")
    } else {
        super::names::ITEM_BLOCK_ENTITIES
            .iter()
            .find_map(|&(item, block)| (item == id).then_some(block))
    };
    if let Some(item_data) = tag.as_map_mut().and_then(|data| data.map_mut("tag")) {
        for (key, id) in [("EntityTag", entity_id), ("BlockEntityTag", block_id)] {
            if let Some(payload) = item_data.map_mut(key)
                && payload.str("id").is_none()
                && let Some(id) = id
            {
                payload.put("id", id);
            }
        }
    }
    paths(
        tag,
        &[
            (Entity, &["tag", "EntityTag"]),
            (TileEntity, &["tag", "BlockEntityTag"]),
            (BlockName, &["tag", "CanDestroy", "*"]),
            (BlockName, &["tag", "CanPlaceOn", "*"]),
        ],
        walk,
    )
}

pub(super) fn namespace(kind: DataTypeId, tag: &mut Tag) {
    let value = match kind {
        BlockName | ItemName | EntityName | Biome => Some(tag),
        Entity | TileEntity | ItemStack => tag.as_map_mut().and_then(|map| map.get_mut("id")),
        _ => None,
    };
    if let Some(value) = value
        && let Some(id) = value.as_str()
    {
        if let std::borrow::Cow::Owned(canonical) = namespaced(id) {
            *value = canonical.into();
        }
    }
}

fn walk_keys(data: &mut MapTag, key: &str, kind: DataTypeId, walk: &mut Visitor<'_>) -> Result {
    let Some(fields) = data.map_mut(key) else {
        return Ok(());
    };
    let mut changes = Vec::new();
    for key in fields.keys() {
        let mut value = Tag::String(key.clone());
        walk(kind, &mut value)?;
        if let Tag::String(renamed) = value
            && renamed != *key
        {
            changes.push((key.clone(), renamed));
        }
    }
    let changes: Vec<_> = changes
        .into_iter()
        .filter_map(|(old, new)| fields.remove(&old).map(|value| (new, value)))
        .collect();
    fields.extend(changes);
    Ok(())
}

const STAT_TYPES: &[(&str, DataTypeId)] = &[
    ("minecraft:mined", BlockName),
    ("minecraft:crafted", ItemName),
    ("minecraft:used", ItemName),
    ("minecraft:broken", ItemName),
    ("minecraft:picked_up", ItemName),
    ("minecraft:dropped", ItemName),
    ("minecraft:killed", EntityName),
    ("minecraft:killed_by", EntityName),
];

fn walk_stats(tag: &mut Tag, walk: &mut Visitor<'_>) -> Result {
    if let Some(stats) = tag.as_map_mut().and_then(|map| map.map_mut("stats")) {
        for &(key, kind) in STAT_TYPES {
            walk_keys(stats, key, kind, walk)?;
        }
    }
    Ok(())
}

fn walk_advancements(tag: &mut Tag, walk: &mut Visitor<'_>) -> Result {
    let Some(advancements) = tag.as_map_mut() else {
        return Ok(());
    };
    for (key, kind) in [
        ("minecraft:adventure/adventuring_time", Biome),
        ("minecraft:adventure/kill_a_mob", EntityName),
        ("minecraft:adventure/kill_all_mobs", EntityName),
        ("minecraft:adventure/bred_all_animals", EntityName),
    ] {
        if let Some(advancement) = advancements.map_mut(key) {
            walk_keys(advancement, "criteria", kind, walk)?;
        }
    }
    Ok(())
}

fn walk_objective(tag: &mut Tag, walk: &mut Visitor<'_>) -> Result {
    visit(tag, &["DisplayName"], TextComponent, walk)?;
    if let Some(ty) = tag
        .as_map()
        .and_then(|data| data.map("CriteriaType"))
        .and_then(|criteria| criteria.str("type"))
        && let Some(&(_, kind)) = STAT_TYPES.iter().find(|&&(key, _)| key == ty)
    {
        visit(tag, &["CriteriaType", "id"], kind, walk)?;
    }
    Ok(())
}

pub(crate) fn unpack_objective(tag: &mut Tag) {
    let Some(data) = tag.as_map_mut() else { return };
    let Some(name) = data.str("CriteriaName") else {
        return;
    };
    let unpack = |part: &str| {
        let unpacked = part.replacen('.', ":", 1);
        super::ir::identifier(&unpacked).map(|(namespace, path)| format!("{namespace}:{path}"))
    };
    let parts = name
        .split_once(':')
        .and_then(|(ty, id)| Some((unpack(ty)?, unpack(id)?)));
    let (ty, id) = parts.unwrap_or_else(|| ("_special".into(), name.into()));
    data.put(
        "CriteriaType",
        map([("type", ty.into()), ("id", id.into())]),
    );
}

pub(crate) fn pack_objective(tag: &mut Tag) {
    let Some(data) = tag.as_map_mut() else { return };
    let Some(criteria) = data.map("CriteriaType") else {
        return;
    };
    let (Some(ty), Some(id)) = (criteria.str("type"), criteria.str("id")) else {
        return;
    };
    let pack = |id: &str| {
        super::ir::identifier(id).map_or_else(
            || id.to_owned(),
            |(namespace, path)| format!("{namespace}.{path}"),
        )
    };
    let name = if ty == "_special" {
        id.to_owned()
    } else {
        format!("{}:{}", pack(ty), pack(id))
    };
    data.remove("CriteriaType");
    data.put("CriteriaName", name);
}
