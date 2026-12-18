use super::{
    MapTag, Tag, VersionRegistry, chunk, entities,
    ir::{Fields, map, namespaced},
    names::*,
    registry::{DataTypeId, DataTypeId::*},
    walkers::*,
    worldgen,
};

type Renames = &'static [(&'static str, &'static str)];

pub(super) fn register(r: &mut VersionRegistry) {
    value_rename(r, 2100, Recipe, RECIPE_2100);
    keys_rename(r, 2100, Advancements, ADVANCEMENT_2100);
    r.walker(2100, TileEntity, Some("minecraft:beehive"), walk_bees);
    r.map(2202, Chunk, None, chunk::volume_biomes);
    block_rename(r, 2209, BEEHIVE);
    value_rename(r, 2209, ItemName, BEEHIVE);
    r.map(2209, PoiChunk, None, |data| {
        for section in poi_sections(data) {
            for record in section.maps("Records") {
                rename_string(record, "type", BEEHIVE);
            }
        }
    });
    r.map(2211, StructureFeature, None, |data| {
        if data
            .get("references")
            .and_then(Tag::nbt_int)
            .is_some_and(|n| n <= 0)
        {
            data.put("references", Tag::Int(1));
        }
    });
    r.map(2218, PoiChunk, None, |data| {
        for section in poi_sections(data) {
            section.remove("Valid");
        }
    });

    for id in [
        "minecraft:furnace",
        "minecraft:blast_furnace",
        "minecraft:smoker",
    ] {
        r.map(2501, TileEntity, Some(id), furnace);
        r.walker(2501, TileEntity, Some(id), walk_furnace);
    }
    r.map(2503, BlockState, None, walls);
    keys_rename(r, 2503, Advancements, ADVANCEMENT_2503);
    r.map(2505, Entity, Some("minecraft:villager"), |data| {
        if let Some(memories) = data
            .map_mut("Brain")
            .and_then(|brain| brain.map_mut("memories"))
        {
            for value in memories.values_mut() {
                let original = std::mem::replace(value, Tag::End);
                *value = map([("value", original)]).into();
            }
        }
    });
    r.walker(2505, Entity, Some("minecraft:piglin"), walk_inventory);
    block_rename(r, 2508, FUNGUS);
    value_rename(r, 2508, ItemName, FUNGUS);
    value_rename(r, 2509, ItemName, ITEM_2509);
    r.map(2509, Entity, None, |data| {
        rename_string(data, "id", ENTITY_2509)
    });
    value_rename(r, 2509, EntityName, ENTITY_2509);

    for id in [
        "minecraft:egg",
        "minecraft:ender_pearl",
        "minecraft:experience_bottle",
        "minecraft:snowball",
        "minecraft:potion",
    ] {
        r.map(2511, Entity, Some(id), entities::throwable_owner);
    }
    r.map(2511, Entity, Some("minecraft:potion"), |data| {
        let potion = match data.remove("Potion") {
            Some(Tag::Compound(potion)) => potion,
            _ => MapTag::new(),
        };
        data.put("Item", potion);
    });
    r.map(
        2511,
        Entity,
        Some("minecraft:llama_spit"),
        entities::llama_spit_owner,
    );
    for id in ARROWS {
        r.map(2511, Entity, Some(id), entities::arrow_owner);
    }
    r.walker(2511, Entity, Some("minecraft:potion"), walk_item_upper);
    r.map(2514, Entity, None, entities::entity_uuid);
    r.map(
        2514,
        TileEntity,
        Some("minecraft:conduit"),
        entities::conduit_uuid,
    );
    r.map(
        2514,
        TileEntity,
        Some("minecraft:skull"),
        entities::skull_uuid,
    );
    r.map(2514, Player, None, entities::player_uuid);
    r.map(2514, Level, None, entities::level_uuid);
    r.map(2514, SavedDataRaids, None, entities::raids_uuid);
    r.map(2514, ItemStack, None, entities::item_uuid);
    for id in ["minecraft:villager", "minecraft:zombie_villager"] {
        r.map(2516, Entity, Some(id), entities::gossip_uuid);
    }
    r.map(2518, TileEntity, Some("minecraft:jigsaw"), |data| {
        let kind = remove_string(data, "attachement_type", "minecraft:empty");
        let pool = remove_string(data, "target_pool", "minecraft:empty");
        data.put("name", kind.clone());
        data.put("target", kind);
        data.put("pool", pool);
    });
    r.map(2518, BlockState, None, |data| {
        if let Some(properties) = properties(data, "minecraft:jigsaw") {
            let facing = remove_string(properties, "facing", "north");
            properties.put(
                "orientation",
                lookup(JIGSAW_FACING, &facing).unwrap_or(&facing),
            );
        }
    });
    for kind in [Entity, Player] {
        r.map(2523, kind, None, |data| {
            for attribute in data.maps("Attributes") {
                rename_string(attribute, "Name", ATTRIBUTES);
            }
        });
    }
    r.map(2523, ItemStack, None, |data| {
        if let Some(tag) = data.map_mut("tag") {
            for attribute in tag.maps("AttributeModifiers") {
                rename_string(attribute, "AttributeName", ATTRIBUTES);
            }
        }
    });
    r.map(2527, Chunk, None, chunk::pad_storage);
    value_rename(r, 2528, ItemName, ITEM_2528);
    block_rename(r, 2528, BLOCK_2528);
    r.map(2529, Entity, Some("minecraft:strider"), |data| {
        if data.boolean("NoGravity", false) {
            data.put("NoGravity", Tag::Byte(0));
        }
    });
    r.map(2531, BlockState, None, redstone);
    r.map(2533, Entity, Some("minecraft:villager"), |data| {
        for attribute in data.maps("Attributes") {
            if attribute.str("Name") == Some("generic.follow_range")
                && attribute.get("Base").and_then(number) == Some(16.0)
            {
                attribute.put("Base", Tag::Double(48.0_f64.to_bits()));
            }
        }
    });
    r.map(2535, Entity, Some("minecraft:shulker"), |data| {
        if let Some(Tag::Float(angle)) = data
            .get_mut("Rotation")
            .and_then(Tag::as_list_mut)
            .and_then(|rotation| rotation.first_mut())
        {
            *angle = (f32::from_bits(*angle) - 180.0).to_bits();
        }
    });
    r.map(2537, Player, None, |data| dimension(data, "Dimension"));
    r.map(2537, SavedDataMapData, None, |root| {
        if let Some(data) = root.map_mut("data") {
            dimension(data, "dimension");
        }
    });
    r.map(2538, Level, None, worldgen::collect_legacy_settings);
    r.map(2550, WorldGenSettings, None, worldgen::rewrite);
    r.walker(2551, WorldGenSettings, None, walk_early_worldgen);
    value_rename(r, 2552, Biome, BIOME_2552);
    value_rename(r, 2553, Biome, BIOME_2553);
    r.map(2556, Options, None, |data| {
        if let Some(value) = data.str("fancyGraphics") {
            let mode = if value == "true" { "1" } else { "0" };
            data.remove("fancyGraphics");
            data.put("graphicsMode", mode);
        }
    });
    keys_rename(r, 2558, Options, OPTIONS_2558);
    r.map(2558, WorldGenSettings, None, worldgen::recreate_dimensions);
    r.map(2679, BlockState, None, |data| {
        if let Some(properties) = properties(data, "minecraft:cauldron") {
            if properties.str("level").unwrap_or("0") == "0" {
                data.remove("Properties");
            } else {
                data.put("Name", "minecraft:water_cauldron");
            }
        }
    });
    for (version, names) in [
        (2680, PATH),
        (2690, COPPER_2690),
        (2691, COPPER_2691),
        (2696, DEEPSLATE),
        (2717, AZALEA),
    ] {
        value_rename(r, version, ItemName, names);
        block_rename(r, version, names);
    }
    r.walker(
        2684,
        TileEntity,
        Some("minecraft:sculk_sensor"),
        walk_game_event,
    );
    r.walker(
        2688,
        Entity,
        Some("minecraft:glow_item_frame"),
        walk_item_upper,
    );
    for (version, flag) in [(2693, false), (2707, true), (2825, false)] {
        r.map(version, WorldGenSettings, None, move |data| {
            worldgen::height_flag(data, flag)
        });
    }
    block_rename(r, 2700, VINES);
    r.map(2701, StructureFeature, None, worldgen::feature_pool);
    for id in ARROWS {
        r.map(2702, Entity, Some(id), |data| {
            if !data.contains_key("pickup") {
                let player = data.boolean("player", true);
                data.remove("player");
                data.put("pickup", Tag::Byte(i8::from(player)));
            }
        });
    }
    r.map(2710, Stats, None, |data| {
        if let Some(custom) = data
            .map_mut("stats")
            .and_then(|stats| stats.map_mut("minecraft:custom"))
        {
            rename_keys(custom, STATS_2710);
        }
    });
    r.map(2710, Objective, None, |data| {
        if let Some(criteria) = data.map_mut("CriteriaType")
            && criteria.str("type") == Some("minecraft:custom")
        {
            rename_string(criteria, "id", STATS_2710);
        }
    });

    r.map(2831, UntaggedSpawner, None, spawner);
    r.walker(2831, UntaggedSpawner, None, walk_spawner);
    r.map(2832, WorldGenSettings, None, worldgen::change_height);
    r.map(2832, Chunk, None, chunk::change_height);
    r.walker(2832, WorldGenSettings, None, walk_worldgen);
    r.walker(2832, Chunk, None, walk_height_chunk);
    r.add(2833, WorldGenSettings, None, worldgen::check_dimensions);
    value_rename(r, 2838, Biome, BIOME_2838);
    r.map(2841, Chunk, None, chunk::migrate_ticks);
    r.map(2842, Chunk, None, chunk::flatten);
    r.walker(2842, Chunk, None, walk_flat_chunk);
    value_rename(r, 2843, Biome, BIOME_2843);
    r.map(2843, Chunk, None, chunk::neighbor_ticks);
    r.walker(2843, Chunk, None, walk_neighbor_chunk);
    keys_rename(r, 2846, Advancements, ADVANCEMENT_2846);
    r.add(2852, WorldGenSettings, None, worldgen::check_dimensions);
    r.map(2967, WorldGenSettings, None, worldgen::placements);
    r.map(2970, Chunk, None, chunk::remap_structures);

    r.map(3077, Chunk, None, |data| {
        if !data.boolean("isLightOn", false) {
            chunk::remove_section_light(data);
        }
    });
    r.walker(
        3078,
        TileEntity,
        Some("minecraft:sculk_shrieker"),
        walk_game_event,
    );
    r.walker(3081, Entity, Some("minecraft:warden"), walk_game_event);
    r.walker(3082, Entity, Some("minecraft:chest_boat"), walk_items);
    r.walker(3083, Entity, Some("minecraft:allay"), walk_inventory);
    r.walker(3083, Entity, Some("minecraft:allay"), walk_game_event);
    namespaced_rename(r, 3084, GameEventName, GAME_EVENTS);
    r.map(3086, Entity, Some("minecraft:cat"), |data| {
        const CAT: &[&str] = &[
            "tabby",
            "black",
            "red",
            "siamese",
            "british",
            "calico",
            "persian",
            "ragdoll",
            "white",
            "jellie",
            "all_black",
        ];
        variant(data, "CatType", CAT, Some("tabby"));
    });
    cat_criteria(r, 3086, CAT_CRITERIA);
    r.map(3087, Entity, Some("minecraft:frog"), |data| {
        variant(data, "Variant", &["temperate", "warm", "cold"], None)
    });
    r.map(3088, Chunk, None, chunk::blending);
    r.map(3090, Entity, Some("minecraft:painting"), |data| {
        data.rename("Motive", "variant");
        data.rename("Facing", "facing");
    });
    r.map(3093, Entity, Some("minecraft:goat"), |data| {
        data.put("HasLeftHorn", Tag::Byte(1));
        data.put("HasRightHorn", Tag::Byte(1));
    });
    r.map(3094, ItemStack, Some("minecraft:goat_horn"), goat_horn);
    for id in ["minecraft:writable_book", "minecraft:written_book"] {
        r.map(3097, ItemStack, Some(id), |data| {
            if let Some(tag) = data.map_mut("tag") {
                tag.remove("filtered_title");
                tag.remove("filtered_pages");
            }
        });
    }
    r.map(3097, TileEntity, Some("minecraft:sign"), |data| {
        for key in [
            "FilteredText1",
            "FilteredText2",
            "FilteredText3",
            "FilteredText4",
        ] {
            data.remove(key);
        }
    });
    r.map(3097, Entity, Some("minecraft:cat"), |data| {
        rename_string(data, "variant", CAT_3097)
    });
    cat_criteria(r, 3097, CAT_3097);
    r.map(3097, PoiChunk, None, |data| {
        for section in poi_sections(data) {
            if let Some(records) = section.get_mut("Records").and_then(Tag::as_list_mut) {
                records.retain(|record| {
                    !matches!(
                        record.as_map().and_then(|record| record.str("type")),
                        Some("minecraft:unemployed" | "minecraft:nitwit")
                    )
                });
            }
        }
    });
    r.map(3108, Chunk, None, |data| {
        if !chunk::is_overworld(data) {
            data.remove("blending_data");
        }
    });
    r.map(3201, Options, None, |data| {
        for key in ["resourcePacks", "incompatibleResourcePacks"] {
            if let Some(value) = data.str(key) {
                data.put(
                    key,
                    value.replace("\"programer_art\"", "\"programmer_art\""),
                );
            }
        }
    });
    r.walker(
        3202,
        TileEntity,
        Some("minecraft:hanging_sign"),
        walk_legacy_sign,
    );
    r.walker(
        3204,
        TileEntity,
        Some("minecraft:chiseled_bookshelf"),
        walk_items,
    );
    r.map(3209, ItemStack, Some("minecraft:pig_spawn_egg"), |data| {
        if let Some(id) = data
            .map("tag")
            .and_then(|tag| tag.map("EntityTag"))
            .and_then(|entity| entity.str("id"))
        {
            data.put(
                "id",
                lookup(SPAWN_EGGS, id).unwrap_or("minecraft:pig_spawn_egg"),
            );
        }
    });
    r.map(3214, Options, None, |data| match data.str("ao") {
        Some("0") => data.put("ao", "false"),
        Some("1" | "2") => data.put("ao", "true"),
        _ => {}
    });
    r.map(3319, Options, None, |data| {
        data.put("onboardAccessibility", "false")
    });
    for kind in [Entity, Player] {
        r.map(3322, kind, None, |data| {
            for key in ["Effects", "ActiveEffects", "CustomPotionEffects"] {
                effects(data, key);
            }
        });
    }
    r.map(3322, ItemStack, None, |data| {
        if matches!(
            data.str("id"),
            Some(
                "minecraft:potion"
                    | "minecraft:splash_potion"
                    | "minecraft:lingering_potion"
                    | "minecraft:tipped_arrow"
            )
        ) && let Some(tag) = data.map_mut("tag")
        {
            effects(tag, "CustomPotionEffects");
        }
    });
    r.walker(3325, Entity, Some("minecraft:item_display"), walk_item);
    r.walker(
        3325,
        Entity,
        Some("minecraft:block_display"),
        walk_block_display,
    );
    r.walker(
        3325,
        Entity,
        Some("minecraft:text_display"),
        walk_text_display,
    );
    r.walker(
        3327,
        TileEntity,
        Some("minecraft:decorated_pot"),
        walk_shards,
    );
    r.walker(3327, TileEntity, Some("minecraft:decorated_pot"), walk_item);
    r.walker(
        3327,
        TileEntity,
        Some("minecraft:suspicious_sand"),
        walk_item,
    );

    r.walker(
        3438,
        TileEntity,
        Some("minecraft:brushable_block"),
        walk_item,
    );
    r.map(3438, TileEntity, None, |data| {
        rename_string(data, "id", TILE_3438)
    });
    r.map(
        3438,
        TileEntity,
        Some("minecraft:brushable_block"),
        |data| {
            data.rename("loot_table", "LootTable");
            data.rename("loot_table_seed", "LootTableSeed");
        },
    );
    value_rename(r, 3438, ItemName, ITEM_3438);
    for id in ["minecraft:sign", "minecraft:hanging_sign"] {
        r.map(3439, TileEntity, Some(id), sign);
        r.walker(3439, TileEntity, Some(id), walk_sign);
    }
    namespaced_rename(
        r,
        3440,
        MultiNoiseBiomeSourceParameterList,
        &[("minecraft:overworld_update_1_20", "minecraft:overworld")],
    );
    r.map(3440, LightweightLevel, None, feature_flags);
    r.map(3441, Chunk, None, chunk::blending);
    value_rename(r, 3447, ItemName, ITEM_3447);
    r.walker(
        3448,
        TileEntity,
        Some("minecraft:decorated_pot"),
        walk_sherds,
    );
    r.walker(3448, TileEntity, Some("minecraft:decorated_pot"), walk_item);
    r.map(3448, TileEntity, Some("minecraft:decorated_pot"), |data| {
        data.rename("shards", "sherds")
    });
    r.map(3450, Chunk, None, |data| {
        status(data, "Status");
        if let Some(retrogen) = data.map_mut("below_zero_retrogen") {
            status(retrogen, "target_status");
        }
    });
    r.map(3451, Chunk, None, |data| {
        data.remove("isLightOn");
        chunk::remove_section_light(data);
    });
    r.map(3459, Level, None, dragon_fight);
}

const ARROWS: &[&str] = &[
    "minecraft:arrow",
    "minecraft:spectral_arrow",
    "minecraft:trident",
];

fn lookup(table: Renames, key: &str) -> Option<&'static str> {
    table
        .iter()
        .find_map(|&(from, to)| (from == key).then_some(to))
}

fn rename_string(data: &mut MapTag, key: &str, table: Renames) {
    if let Some(replacement) = data.str(key).and_then(|value| lookup(table, value)) {
        data.put(key, replacement);
    }
}

fn rename_keys(data: &mut MapTag, table: Renames) {
    let changes: Vec<_> = table
        .iter()
        .filter_map(|&(old, new)| data.remove(old).map(|value| (new.to_owned(), value)))
        .collect();
    data.extend(changes);
}

fn keys_rename(r: &mut VersionRegistry, major: i32, kind: DataTypeId, table: Renames) {
    r.map(major, kind, None, move |data| rename_keys(data, table));
}

fn value_rename(r: &mut VersionRegistry, major: i32, kind: DataTypeId, table: Renames) {
    r.add(major, kind, None, move |tag| {
        if let Some(replacement) = tag.as_str().and_then(|value| lookup(table, value)) {
            *tag = replacement.into();
        }
        Ok(())
    });
}

fn namespaced_rename(r: &mut VersionRegistry, major: i32, kind: DataTypeId, table: Renames) {
    r.add(major, kind, None, move |tag| {
        if let Some(replacement) = tag
            .as_str()
            .and_then(|value| lookup(table, &namespaced(value)))
        {
            *tag = replacement.into();
        }
        Ok(())
    });
}

fn block_rename(r: &mut VersionRegistry, major: i32, table: Renames) {
    value_rename(r, major, BlockName, table);
    r.map(major, BlockState, None, move |data| {
        rename_string(data, "Name", table)
    });
    r.add(major, FlatBlockState, None, move |tag| {
        if let Some(value) = tag.as_str() {
            let end = ['[', '{']
                .into_iter()
                .filter_map(|char| value.find(char))
                .filter(|&i| i > 0)
                .min()
                .unwrap_or(value.len());
            if let Some(replacement) = lookup(table, &value[..end]) {
                *tag = format!("{replacement}{}", &value[end..]).into();
            }
        }
        Ok(())
    });
}

fn poi_sections(data: &mut MapTag) -> impl Iterator<Item = &mut MapTag> {
    data.map_mut("Sections")
        .into_iter()
        .flat_map(MapTag::values_mut)
        .filter_map(Tag::as_map_mut)
}

fn furnace(data: &mut MapTag) {
    let count = data.int("RecipesUsedSize");
    data.remove("RecipesUsedSize");
    if count <= 0 {
        return;
    }
    let indices: std::collections::BTreeSet<_> = data
        .keys()
        .filter_map(|key| {
            let suffix = key
                .strip_prefix("RecipeLocation")
                .or_else(|| key.strip_prefix("RecipeAmount"))?;
            let index: i32 = suffix.parse().ok()?;
            (index >= 0 && index < count && index.to_string() == suffix).then_some(index)
        })
        .collect();
    let mut recipes = MapTag::new();
    for index in indices {
        let recipe = data.remove(&format!("RecipeLocation{index}"));
        let amount = data
            .remove(&format!("RecipeAmount{index}"))
            .and_then(|tag| tag.nbt_int())
            .unwrap_or_default();
        if index > 0
            && let Some(Tag::String(recipe)) = recipe
        {
            recipes.insert(recipe, Tag::Int(amount));
        }
    }
    data.put("RecipesUsed", recipes);
}

fn walls(data: &mut MapTag) {
    if !data.str("Name").is_some_and(|name| WALLS.contains(&name)) {
        return;
    }
    if let Some(properties) = data.map_mut("Properties") {
        for key in ["east", "west", "north", "south"] {
            if let Some(value) = properties.str(key) {
                properties.put(key, if value == "true" { "low" } else { "none" });
            }
        }
    }
}

fn properties<'a>(data: &'a mut MapTag, name: &str) -> Option<&'a mut MapTag> {
    if data.str("Name") == Some(name) {
        data.map_mut("Properties")
    } else {
        None
    }
}

fn redstone(data: &mut MapTag) {
    let Some(properties) = properties(data, "minecraft:redstone_wire") else {
        return;
    };
    let [east, west, north, south] = ["east", "west", "north", "south"]
        .map(|key| properties.str(key).unwrap_or("none").to_owned());
    let connected_x = east != "none" || west != "none";
    let connected_z = north != "none" || south != "none";
    for (key, value, perpendicular) in [
        ("east", east, connected_z),
        ("west", west, connected_z),
        ("north", north, connected_x),
        ("south", south, connected_x),
    ] {
        if properties.contains_key(key) {
            properties.put(
                key,
                if value == "none" && !perpendicular {
                    "side"
                } else {
                    &value
                },
            );
        }
    }
}

fn remove_string(data: &mut MapTag, key: &str, default: &str) -> String {
    match data.remove(key) {
        Some(Tag::String(value)) => value,
        _ => default.to_owned(),
    }
}

fn number(value: &Tag) -> Option<f64> {
    match *value {
        Tag::Double(value) => Some(f64::from_bits(value)),
        Tag::Float(value) => Some(f32::from_bits(value).into()),
        _ => value.as_long().map(|value| value as f64),
    }
}

fn dimension(data: &mut MapTag, key: &str) {
    if let Some(dimension) = data.get(key).and_then(Tag::as_int) {
        data.put(
            key,
            match dimension {
                -1 => "minecraft:the_nether",
                1 => "minecraft:the_end",
                _ => "minecraft:overworld",
            },
        );
    }
}

fn spawner(data: &mut MapTag) {
    if data.map("SpawnData").is_some()
        && let Some(entity) = data.remove("SpawnData")
    {
        data.put("SpawnData", map([("entity", entity)]));
    }
    for potential in data.maps("SpawnPotentials") {
        let entity = potential.remove("Entity");
        let weight = potential
            .remove("Weight")
            .and_then(|tag| tag.nbt_int())
            .unwrap_or(1);
        let entry = entity
            .filter(|tag| tag.as_map().is_some())
            .map_or_else(MapTag::new, |entity| map([("entity", entity)]));
        potential.put("weight", Tag::Int(weight));
        potential.put("data", entry);
    }
}

fn cat_criteria(r: &mut VersionRegistry, major: i32, table: Renames) {
    r.map(major, Advancements, None, move |data| {
        if let Some(criteria) = data
            .map_mut("minecraft:husbandry/complete_catalogue")
            .and_then(|advancement| advancement.map_mut("criteria"))
        {
            rename_keys(criteria, table);
        }
    });
}

fn variant(data: &mut MapTag, key: &str, names: &[&str], default: Option<&str>) {
    if let Some(index) = data.get(key).and_then(Tag::as_int)
        && let Some(name) = names.get(index as usize).copied().or(default)
    {
        data.put("variant", format!("minecraft:{name}"));
    }
}

fn goat_horn(data: &mut MapTag) {
    const INSTRUMENTS: &[&str] = &[
        "ponder", "sing", "seek", "feel", "admire", "call", "yearn", "dream",
    ];
    if let Some(tag) = data.map_mut("tag") {
        let index = tag.int("SoundVariant") as usize;
        tag.remove("SoundVariant");
        let instrument = INSTRUMENTS.get(index).unwrap_or(&"ponder");
        tag.put("instrument", format!("minecraft:{instrument}_goat_horn"));
    }
}

fn effects(data: &mut MapTag, key: &str) {
    for effect in data.maps(key) {
        let duration = effect.get("Duration").and_then(Tag::nbt_int).unwrap_or(-1);
        if let Some(factor) = effect.map_mut("FactorCalculationData") {
            let timestamp = factor
                .remove("effect_changed_timestamp")
                .and_then(|tag| tag.nbt_int())
                .unwrap_or(-1);
            factor.put("ticks_active", Tag::Int(timestamp.wrapping_sub(duration)));
        }
    }
}

fn sign(data: &mut MapTag) {
    const EMPTY: &str = r#"{"text":""}"#;
    let messages: Vec<Tag> = (1..=4)
        .map(|index| data.str(&format!("Text{index}")).unwrap_or(EMPTY).into())
        .collect();
    let mut filtered = messages.clone();
    let mut any_filtered = false;
    // Canvas reads FilteredText0..3 here, even though the old walker visits 1..4.
    for (index, message) in filtered.iter_mut().enumerate() {
        if let Some(value) = data.str(&format!("FilteredText{index}")) {
            *message = value.into();
            any_filtered = true;
        }
    }
    let mut front = map([
        ("messages", Tag::List(messages)),
        ("color", data.str("Color").unwrap_or("black").into()),
        (
            "has_glowing_text",
            Tag::Byte(i8::from(data.boolean("GlowingText", false))),
        ),
        ("_filtered_correct", Tag::Byte(1)),
    ]);
    if any_filtered {
        front.put("filtered_messages", Tag::List(filtered));
    }
    data.put("front_text", front);
    data.put(
        "back_text",
        map([
            ("messages", Tag::List(vec![EMPTY.into(); 4])),
            ("color", "black".into()),
            ("has_glowing_text", Tag::Byte(0)),
        ]),
    );
    data.put("is_waxed", Tag::Byte(0));
}

fn feature_flags(data: &mut MapTag) {
    let flag = "minecraft:update_1_20";
    let Some(enabled) = data.get_mut("enabled_features").and_then(Tag::as_list_mut) else {
        return;
    };
    let len = enabled.len();
    enabled.retain(|feature| feature.as_str() != Some(flag));
    let removed = len - enabled.len();
    if removed > 0 {
        let list = data
            .entry("removed_features".into())
            .or_insert_with(|| Tag::List(Vec::new()));
        match list {
            Tag::List(list) => list.extend(std::iter::repeat_n(flag.into(), removed)),
            _ => *list = Tag::List(vec![flag.into(); removed]),
        }
    }
}

fn status(data: &mut MapTag, key: &str) {
    if let Some(value) = data.str(key) {
        let canonical = namespaced(value);
        data.put(
            key,
            lookup(STATUS_3450, &canonical)
                .unwrap_or(&canonical)
                .to_owned(),
        );
    }
}

fn dragon_fight(data: &mut MapTag) {
    if data.contains_key("DragonFight") {
        return;
    }
    if let Some(end) = data
        .map("DimensionData")
        .and_then(|dimensions| dimensions.map("1"))
    {
        let mut fight = end.map("DragonFight").cloned().unwrap_or_default();
        if let Some(pos) = fight.map("ExitPortalLocation")
            && let (Some(x), Some(y), Some(z)) = (
                pos.get("X").and_then(Tag::as_int),
                pos.get("Y").and_then(Tag::as_int),
                pos.get("Z").and_then(Tag::as_int),
            )
        {
            fight.put("ExitPortalLocation", Tag::IntArray(vec![x, y, z]));
        }
        data.put("DragonFight", fight);
    }
}
