use super::*;
use DataTypeId::*;

pub(super) fn register(r: &mut VersionRegistry) {
    register!(r, 4420 {
        0 Converter Entity["minecraft:area_effect_cloud"] => on_map!(d, { d.rename("Particle", "custom_particle"); });
        0 Walker Entity["minecraft:area_effect_cloud"] => on_map!(d, c, { c.field(Particle, d, "custom_particle"); });
    });
    register!(r, 4421 {});
    register!(r, 4424 {
        0 Converter LightweightLevel => on_map!(d, { release::remove_flag(d, "minecraft:locator_bar"); });
        0 Converter Entity => LOCATOR;
        0 Converter Player => LOCATOR;
    });
    register!(r, 4439 { 0 Converter Entity => on_map!(d, { if d.number("fall_distance") == Some(0.0) { d.remove("fall_distance"); } }); });
    register!(r, 4533 { 0 Walker TileEntity["minecraft:shelf"] => early::ITEMS; });
    register!(r, 4535 {
        0 Converter Entity["minecraft:copper_golem"] => on_map!(d, {
            d.set("weather_state", match d.int("weather_state", 0) { 1 => "exposed", 2 => "weathered", 3 => "oxidized", _ => "unaffected" });
        });
    });
    register!(r, 4537 {
        0 Converter Chunk => on_map!(d, { d.remove("isLightOn"); for s in d.maps_mut("sections") { s.remove("BlockLight"); s.remove("SkyLight"); } });
    });
    register!(r, 4541 {
        0 Converter BlockName => |v, _| early::rename_id(v, CHAIN);
        0 Converter BlockState => on_map!(d, { rename_string(d, "Name", |s| lookup(CHAIN, s).map(str::to_owned)); });
        0 Converter FlatBlockState => |v, _| early::flat_block(v, CHAIN);
        0 Converter ItemName => |v, _| early::rename_id(v, CHAIN);
    });
    register!(r, 4544 { 0 Converter Level => on_map!(d, { world_border(d); }); });
    register!(r, 4548 {
        0 Converter Level => on_map!(d, {
            let pos = ["SpawnX", "SpawnY", "SpawnZ"].map(|k| { let n = d.int(k, 0); d.remove(k); n }).to_vec();
            let yaw = d.remove("SpawnAngle").and_then(|v| v.as_f64()).unwrap_or_default() as f32;
            d.set("spawn", compound!("dimension": "minecraft:overworld", "pos": pos, "yaw": yaw, "pitch": 0.0f32));
        });
        0 Converter Player => on_map!(d, {
            if let Some(respawn) = d.map_mut("respawn") {
                let yaw = respawn.remove("angle").and_then(|v| v.as_f64()).unwrap_or_default() as f32;
                respawn.set("yaw", yaw); respawn.set("pitch", 0.0f32);
                if respawn.get("dimension").and_then(NbtValue::as_str).is_none() { respawn.set("dimension", "minecraft:overworld"); }
            }
        });
    });
    register!(r, 4648 {});
    register!(r, 4649 {
        0 Converter DataComponents => on_map!(d, {
            if let Some(c) = d.map_mut("minecraft:consumable") {
                if c.str("animation") == "spear" { c.set("animation", "trident"); }
            }
        });
    });
    register!(r, 4651 {
        0 Converter Options => on_map!(d, {
            let (fast, fabulous) = (d.str("graphicsMode") == "0", d.str("graphicsMode") == "2");
            d.set("cutoutLeaves", if fast { "false" } else { "true" });
            d.set("weatherRadius", if fast { "5" } else { "10" });
            d.set("vignette", if fast { "false" } else { "true" });
            d.set("improvedTransparency", if fabulous { "true" } else { "false" });
        });
        0 Converter Options => on_map!(d, { d.set("graphicsPreset", "custom"); });
    });
    register!(r, 4656 {});
    register!(r, 4657 {
        0 Converter SavedDataWorldBorder => on_map!(d, { if let Some(border) = d.map_mut("data") { border.set("warning_time", border.int("warning_time", 15).wrapping_mul(20)); } });
    });
    register!(r, 4658 { 0 Converter Level => on_map!(d, { game_rules(d); }); });
    register!(r, 4661 {
        0 Converter Options => on_map!(d, {
            if let Some(old) = d.remove("showNowPlayingToast") {
                d.set("musicToast", if old.as_str().unwrap_or("false") == "false" { "never" } else { "pause_and_toast" });
            }
        });
    });
    register!(r, 4763 {
        0 Converter Entity["minecraft:villager"] => FINALIZED;
        0 Converter Entity["minecraft:zombie_villager"] => FINALIZED;
    });
    register!(r, 4769 {
        0 Converter Recipe => |v, _| early::rename_id(v, RECIPES);
        0 Converter Advancements => on_map!(d, { rename_keys(d, |s| lookup(ADVANCEMENTS, s).map(str::to_owned)); });
    });
    register!(r, 4882 { 0 Converter Chunk => BLENDING; });
    register!(r, 4885 {
        0 Converter ItemStack => on_map!(d, {
            if let Some(c) = d.map_mut("components") { remove_bed(c, "minecraft:block_entity_data"); }
        });
        0 Converter Entity["minecraft:falling_block"] => on_map!(d, { remove_bed(d, "TileEntityData"); });
        0 Converter Structure => on_map!(d, { for b in d.maps_mut("blocks") { remove_bed(b, "nbt"); } });
        0 Converter Chunk => on_map!(d, c, { remove_chunk_beds(d, c); });
    });
    register!(r, 4888 {
        0 Converter DataComponents => on_map!(d, { attribute_rename(d, "minecraft:attribute_modifiers", "type"); });
        0 Converter Entity => NAME_TAG_DISTANCE;
        0 Converter Player => NAME_TAG_DISTANCE;
    });
    register!(r, 4892 { 0 Converter Options => on_map!(d, { d.set("preferredGraphicsBackend", "default"); }); });
    register!(r, 4996 {
        0 Converter DataComponents => on_map!(d, { unpack_decorations(d, "minecraft:pot_decorations", false); });
        1 Converter TileEntity["minecraft:decorated_pot"] => on_map!(d, { unpack_decorations(d, "sherds", true); });
        1 Walker TileEntity["minecraft:decorated_pot"] => on_map!(d, c, { c.field(ItemStack, d, "item"); });
        1 Walker TileEntity["minecraft:decorated_pot"] => on_map!(d, c, {
            if let Some(decorations) = d.map_mut("sherds") { c.fields(ItemStack, decorations, &SIDES); }
        });
        0 Walker DataComponents => on_map!(d, c, { components::walk_components(d, c, 4996); });
    });
    register!(r, 4997 {
        0 Converter Chunk => BLENDING;
        0 Walker Entity["minecraft:poplar_chest_boat"] => early::ITEMS;
    });
    register!(r, 5002 {
        0 Converter TileEntity["minecraft:sign"] => ALLOW_OP;
        0 Converter TileEntity["minecraft:hanging_sign"] => ALLOW_OP;
    });
    register!(r, 5006 {
        0 Converter BlockState => on_map!(d, { d.rename_all(&[("Name", "id"), ("Properties", "properties")]); });
        0 Walker StructureFeature => on_map!(d, c, { structure_feature(d, c); });
    });
    register!(r, 5007 {
        0 Converter DataComponents => on_map!(d, {
            if let Some(animation) = d.remove("minecraft:swing_animation") {
                d.set("minecraft:attack_animation", animation.clone());
                d.set("minecraft:interact_animation", animation);
            }
            hidden_component(d, "minecraft:swing_animation", &["minecraft:attack_animation", "minecraft:interact_animation"]);
        });
    });
    register!(r, 5008 {
        0 Converter ItemStack["minecraft:filled_map"] => on_map!(d, { explorer_map(d); });
        0 Converter DataComponents => on_map!(d, { d.remove("minecraft:map_color"); hidden_component(d, "minecraft:map_color", &[]); });
    });
    register!(r, 5009 {
        0 Converter Chunk => on_map!(d, {
            if let Some(b) = d.map_mut("blending_data") {
                if b.contains_key("heights") {
                    let heights: Vec<_> = b.list("heights").iter().map(|v| {
                        let h = v.as_f64().unwrap_or(f64::MAX);
                        NbtValue::from(if h == f64::MAX { f32::MAX } else { h as f32 })
                    }).collect();
                    b.set("heights", heights);
                }
            }
        });
        0 Converter Entity => on_map!(d, {
            if let Some(memories) = d.map_mut("Brain").and_then(|b| b.map_mut("memories")) { memories.remove("minecraft:is_tempted"); }
        });
    });
    register!(r, 5012 { 0 Converter ItemName => |v, _| early::rename_id(v, MAP_RENAMES); });
    register!(r, 5013 { 0 Converter Chunk => on_map!(d, { chunk_status(d); }); });
    register!(r, 5014 {
        0 Converter DataComponents => on_map!(d, { d.remove("minecraft:block_transformer"); hidden_component(d, "minecraft:block_transformer", &[]); });
    });
    register!(r, 5016 {
        0 Converter ItemStack["minecraft:map"] => on_map!(d, {
            if let Some(name) = d.map_mut("components").and_then(|c| c.map_mut("minecraft:item_name")) {
                if name.len() == 1 && name.str("translate") == "filled_map.buried_treasure" {
                    name.set("translate", "item.minecraft.buried_treasure_map");
                }
            }
        });
    });
}

type Op = fn(&mut NbtValue, Context<'_>);
const LOCATOR: Op = on_map!(d, {
    if let Some(icon) = d.map_mut("locator_bar_icon") {
        icon.set("style", "minecraft:default");
    }
});
const FINALIZED: Op = on_map!(d, {
    d.set("VillagerDataFinalized", true);
});
const NAME_TAG_DISTANCE: Op = on_map!(d, {
    attribute_rename(d, "attributes", "id");
});
const ALLOW_OP: Op = on_map!(d, {
    d.set("allow_op_features", true);
});
const CHAIN: &[(&str, &str)] = &[("minecraft:chain", "minecraft:iron_chain")];
const SIDES: [&str; 4] = ["back", "left", "right", "front"];
pub(super) const BLENDING: Op = on_map!(d, {
    blending(d);
});

fn world_border(d: &mut MapTag) {
    let mut border = MapTag::new();
    for (old, new, default) in [
        ("BorderCenterX", "center_x", 0.0),
        ("BorderCenterZ", "center_z", 0.0),
        ("BorderSize", "size", f64::from(5.999997e7f32)),
        ("BorderSizeLerpTarget", "lerp_target", 0.0),
        ("BorderSafeZone", "safe_zone", 5.0),
        ("BorderDamagePerBlock", "damage_per_block", 0.2),
    ] {
        border.set(
            new,
            d.remove(old).and_then(|v| v.as_f64()).unwrap_or(default),
        );
    }
    border.set(
        "lerp_time",
        d.remove("BorderSizeLerpTime")
            .and_then(|v| v.as_i64())
            .unwrap_or_default(),
    );
    for (old, new, default) in [
        ("BorderWarningBlocks", "warning_blocks", 5),
        ("BorderWarningTime", "warning_time", 15),
    ] {
        border.set(new, d.int(old, default));
        d.remove(old);
    }
    d.set("world_border", border);
}

fn game_rules(d: &mut MapTag) {
    d.rename("GameRules", "game_rules");
    let Some(rules) = d.map_mut("game_rules") else {
        return;
    };
    let fire = rules
        .get("doFireTick")
        .and_then(NbtValue::as_str)
        .unwrap_or("true")
        .eq_ignore_ascii_case("true");
    let away = rules
        .str("allowFireTicksAwayFromPlayer")
        .eq_ignore_ascii_case("true");
    for old in [
        "spawnChunkRadius",
        "entitiesWithPassengersCanUsePortals",
        "gameLoopFunction",
        "doFireTick",
        "allowFireTicksAwayFromPlayer",
    ] {
        rules.remove(old);
    }
    if !fire || away {
        rules.set(
            "minecraft:fire_spread_radius_around_player",
            if fire { -1 } else { 0 },
        );
    }
    for &(old, new, invert) in BOOL_RULES {
        if let Some(v) = rules.remove(old) {
            rules.set(
                new,
                v.as_str().unwrap_or_default().eq_ignore_ascii_case("true") ^ invert,
            );
        }
    }
    for &(old, new, min, max) in INT_RULES {
        if let Some(v) = rules.remove(old) {
            let raw = v.as_str().unwrap_or_default();
            match raw.parse::<i32>() {
                Ok(n) => rules.set(new, n.clamp(min, max)),
                Err(_) => rules.set(new, raw),
            }
        }
    }
}

fn blending(d: &mut MapTag) {
    const SKIP: &[&str] = &[
        "minecraft:empty",
        "minecraft:structure_starts",
        "minecraft:structure_references",
        "minecraft:biomes",
    ];
    d.remove("blending_data");
    if !d
        .map("__context")
        .is_some_and(|c| c.str("dimension") == "minecraft:overworld")
    {
        return;
    }
    let Some(status) = d.get("Status").and_then(NbtValue::as_str) else {
        return;
    };
    if !SKIP.contains(&namespaced(status).as_ref()) {
        d.set(
            "blending_data",
            compound!("min_section": -4, "max_section": 20),
        );
    } else if d.map("below_zero_retrogen").is_some_and(|r| {
        let status = r
            .get("target_status")
            .and_then(NbtValue::as_str)
            .unwrap_or("empty");
        !SKIP.contains(&namespaced(status).as_ref())
    }) {
        d.set(
            "blending_data",
            compound!("min_section": 0, "max_section": 16),
        );
    }
}

fn remove_chunk_beds(d: &mut MapTag, c: Context<'_>) {
    let level = d
        .map("__context")
        .and_then(|context| context.get("level_identifier"))
        .and_then(NbtValue::as_str)
        .map(str::to_owned);
    if let Some(list) = d.list_mut("block_entities") {
        list.retain(|value| {
            let Some(bed) = value
                .as_map()
                .filter(|bed| bed.str("id") == "minecraft:bed")
            else {
                return true;
            };
            if let (Some(level_identifier), Some(notify)) = (level.as_deref(), c.removal_hook) {
                if ["x", "y", "z"].iter().all(|key| bed.number(key).is_some()) {
                    notify(BlockEntityRemoval {
                        level_identifier,
                        id: "minecraft:bed",
                        position: ["x", "y", "z"].map(|key| bed.int(key, 0)),
                        persistent_data: bed.map("PublicBukkitValues"),
                    });
                }
            }
            false
        });
    }
}

fn is_bed(v: &NbtValue) -> bool {
    v.as_map().is_some_and(|m| m.str("id") == "minecraft:bed")
}

fn remove_bed(d: &mut MapTag, key: &str) {
    if d.get(key).is_some_and(is_bed) {
        d.remove(key);
    }
}

fn attribute_rename(d: &mut MapTag, list: &str, key: &str) {
    for m in d.maps_mut(list) {
        if m.str(key) == "minecraft:nameplate_distance" {
            m.set(key, "minecraft:name_tag_distance");
        }
    }
}

fn unpack_decorations(d: &mut MapTag, key: &str, create_missing: bool) {
    let list = match d.get(key) {
        Some(NbtValue::List(list)) => list.as_slice(),
        None if create_missing => &[],
        _ => return,
    };
    let items: Option<MapTag> = SIDES
        .iter()
        .enumerate()
        .map(|(i, side)| {
            let id = list
                .get(i)
                .and_then(NbtValue::as_str)
                .unwrap_or("minecraft:brick");
            (!id.is_empty()).then(|| ((*side).to_owned(), compound!("id": id).into()))
        })
        .collect();
    if let Some(items) = items {
        d.set(key, items);
    }
}

fn structure_feature(d: &mut MapTag, c: Context<'_>) {
    for child in d.maps_mut("Children") {
        c.fields(BlockState, child, &["CA", "CB", "CC", "CD"]);
        if let Some(element) = child.map_mut("pool_element") {
            pool_element(element, c, 0);
        }
    }
    c.field(Biome, d, "biome");
}

fn pool_element(d: &mut MapTag, c: Context<'_>, depth: usize) {
    if depth >= 512 {
        return;
    }
    for child in d.maps_mut("elements") {
        pool_element(child, c, depth + 1);
    }
    let Some(processors) = d.get_mut("processors") else {
        return;
    };
    let list = match processors {
        NbtValue::List(list) => Some(list),
        NbtValue::Compound(map) => map.list_mut("processors"),
        _ => None,
    };
    for p in list.into_iter().flatten().filter_map(NbtValue::as_map_mut) {
        processor(p, c);
    }
}

fn processor(mut d: &mut MapTag, c: Context<'_>) {
    loop {
        match namespaced(d.str("processor_type")).as_ref() {
            "minecraft:rule" => {
                for r in d.maps_mut("rules") {
                    for key in ["input_predicate", "location_predicate"] {
                        if let Some(p) = r.map_mut(key) {
                            match namespaced(p.str("predicate_type")).as_ref() {
                                "minecraft:block_match" | "minecraft:random_block_match" => {
                                    c.field(BlockName, p, "block")
                                }
                                "minecraft:blockstate_match"
                                | "minecraft:random_blockstate_match" => {
                                    c.field(BlockState, p, "block_state")
                                }
                                _ => {}
                            }
                        }
                    }
                    c.field(BlockState, r, "output_state");
                }
                break;
            }
            "minecraft:block_ignore" => {
                c.list(BlockState, d, "blocks");
                break;
            }
            "minecraft:capped" => {
                let Some(delegate) = d.map_mut("delegate") else {
                    break;
                };
                d = delegate;
            }
            _ => break,
        }
    }
}

pub(super) fn hidden_component(d: &mut MapTag, from: &str, to: &[&str]) {
    let Some(list) = d
        .map_mut("minecraft:tooltip_display")
        .and_then(|m| m.list_mut("hidden_components"))
    else {
        return;
    };
    let matches = |v: &NbtValue, id: &str| v.as_str().is_some_and(|s| namespaced(s) == id);
    let Some(mut index) = list.iter().position(|v| matches(v, from)) else {
        return;
    };
    list.retain(|v| !matches(v, from));
    for &new in to {
        if !list.iter().any(|v| matches(v, new)) {
            list.insert(index, new.into());
            index += 1;
        }
    }
}

fn explorer_map(d: &mut MapTag) {
    let Some(c) = d.map_mut("components") else {
        return;
    };
    let Some(explorer) = c.map("minecraft:map_decorations").and_then(|m| m.map("+")) else {
        return;
    };
    let kind = namespaced(explorer.str("type"));
    let Some(id) = lookup(MAP_ITEMS, &kind) else {
        return;
    };
    let expected = lookup(MAP_TRANSLATIONS, &kind);
    if c.map("minecraft:item_name")
        .is_some_and(|n| n.len() == 1 && n.get("translate").and_then(NbtValue::as_str) == expected)
    {
        c.remove("minecraft:item_name");
    }
    d.set("id", id);
}

fn chunk_status(d: &mut MapTag) {
    fn status(d: &mut MapTag, key: &str) -> bool {
        let old = namespaced(
            d.get(key)
                .and_then(NbtValue::as_str)
                .unwrap_or("minecraft:empty"),
        );
        let (new, intermediate) = match old.as_ref() {
            "minecraft:carvers" => ("minecraft:terrain", false),
            "minecraft:noise" | "minecraft:surface" => ("minecraft:biomes", true),
            other => (other, false),
        };
        d.set(key, new.to_owned());
        intermediate
    }
    let main = status(d, "Status");
    let target = d
        .map_mut("below_zero_retrogen")
        .map(|r| status(r, "target_status"));
    if main || target == Some(true) {
        d.remove("Heightmaps");
        d.remove("blending_data");
        for section in d.maps_mut("sections") {
            if target != Some(false) || (section.int("Y", 0) as i8) < 0 {
                section.remove("block_states");
            }
        }
    }
}

const RECIPES: &[(&str, &str)] = &[
    (
        "minecraft:chiseled_stone_bricks_stone_from_stonecutting",
        "minecraft:chiseled_stone_bricks_from_stone_stonecutting",
    ),
    (
        "minecraft:end_stone_brick_slab_from_end_stone_brick_stonecutting",
        "minecraft:end_stone_brick_slab_from_end_stone_bricks_stonecutting",
    ),
    (
        "minecraft:end_stone_brick_stairs_from_end_stone_brick_stonecutting",
        "minecraft:end_stone_brick_stairs_from_end_stone_bricks_stonecutting",
    ),
    (
        "minecraft:end_stone_brick_wall_from_end_stone_brick_stonecutting",
        "minecraft:end_stone_brick_wall_from_end_stone_bricks_stonecutting",
    ),
    (
        "minecraft:mossy_stone_brick_slab_from_mossy_stone_brick_stonecutting",
        "minecraft:mossy_stone_brick_slab_from_mossy_stone_bricks_stonecutting",
    ),
    (
        "minecraft:mossy_stone_brick_stairs_from_mossy_stone_brick_stonecutting",
        "minecraft:mossy_stone_brick_stairs_from_mossy_stone_bricks_stonecutting",
    ),
    (
        "minecraft:mossy_stone_brick_wall_from_mossy_stone_brick_stonecutting",
        "minecraft:mossy_stone_brick_wall_from_mossy_stone_bricks_stonecutting",
    ),
    (
        "minecraft:prismarine_brick_slab_from_prismarine_stonecutting",
        "minecraft:prismarine_brick_slab_from_prismarine_bricks_stonecutting",
    ),
    (
        "minecraft:prismarine_brick_stairs_from_prismarine_stonecutting",
        "minecraft:prismarine_brick_stairs_from_prismarine_bricks_stonecutting",
    ),
    (
        "minecraft:quartz_slab_from_stonecutting",
        "minecraft:quartz_slab_from_quartz_block_stonecutting",
    ),
    (
        "minecraft:stone_brick_walls_from_stone_stonecutting",
        "minecraft:stone_brick_wall_from_stone_stonecutting",
    ),
];

const ADVANCEMENTS: &[(&str, &str)] = &[
    (
        "minecraft:recipes/building_blocks/chiseled_stone_bricks_stone_from_stonecutting",
        "minecraft:recipes/building_blocks/chiseled_stone_bricks_from_stone_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/end_stone_brick_slab_from_end_stone_brick_stonecutting",
        "minecraft:recipes/building_blocks/end_stone_brick_slab_from_end_stone_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/end_stone_brick_stairs_from_end_stone_brick_stonecutting",
        "minecraft:recipes/building_blocks/end_stone_brick_stairs_from_end_stone_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/decorations/end_stone_brick_wall_from_end_stone_brick_stonecutting",
        "minecraft:recipes/decorations/end_stone_brick_wall_from_end_stone_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/mossy_stone_brick_slab_from_mossy_stone_brick_stonecutting",
        "minecraft:recipes/building_blocks/mossy_stone_brick_slab_from_mossy_stone_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/mossy_stone_brick_stairs_from_mossy_stone_brick_stonecutting",
        "minecraft:recipes/building_blocks/mossy_stone_brick_stairs_from_mossy_stone_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/mossy_stone_brick_wall_from_mossy_stone_brick_stonecutting",
        "minecraft:recipes/decorations/mossy_stone_brick_wall_from_mossy_stone_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/prismarine_brick_slab_from_prismarine_stonecutting",
        "minecraft:recipes/building_blocks/prismarine_brick_slab_from_prismarine_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/prismarine_brick_stairs_from_prismarine_stonecutting",
        "minecraft:recipes/building_blocks/prismarine_brick_stairs_from_prismarine_bricks_stonecutting",
    ),
    (
        "minecraft:recipes/building_blocks/quartz_slab_from_stonecutting",
        "minecraft:recipes/building_blocks/quartz_slab_from_quartz_block_stonecutting",
    ),
    (
        "minecraft:recipes/decorations/stone_brick_walls_from_stone_stonecutting",
        "minecraft:recipes/decorations/stone_brick_wall_from_stone_stonecutting",
    ),
];

const MAP_ITEMS: &[(&str, &str)] = &[
    ("minecraft:mansion", "minecraft:woodland_explorer_map"),
    ("minecraft:monument", "minecraft:ocean_explorer_map"),
    ("minecraft:trial_chambers", "minecraft:trial_explorer_map"),
    ("minecraft:jungle_temple", "minecraft:jungle_explorer_map"),
    ("minecraft:swamp_hut", "minecraft:swamp_explorer_map"),
    ("minecraft:village_desert", "minecraft:desert_village_map"),
    ("minecraft:village_plains", "minecraft:plains_village_map"),
    ("minecraft:village_savanna", "minecraft:savanna_village_map"),
    ("minecraft:village_snowy", "minecraft:snowy_village_map"),
    ("minecraft:village_taiga", "minecraft:taiga_village_map"),
    ("minecraft:red_x", "minecraft:buried_treasure_map"),
];

const MAP_TRANSLATIONS: &[(&str, &str)] = &[
    ("minecraft:mansion", "filled_map.mansion"),
    ("minecraft:monument", "filled_map.monument"),
    ("minecraft:trial_chambers", "filled_map.trial_chambers"),
    ("minecraft:jungle_temple", "filled_map.explorer_jungle"),
    ("minecraft:swamp_hut", "filled_map.explorer_swamp"),
    ("minecraft:village_desert", "filled_map.village_desert"),
    ("minecraft:village_plains", "filled_map.village_plains"),
    ("minecraft:village_savanna", "filled_map.village_savanna"),
    ("minecraft:village_snowy", "filled_map.village_snowy"),
    ("minecraft:village_taiga", "filled_map.village_taiga"),
    ("minecraft:red_x", "filled_map.buried_treasure"),
];

const MAP_RENAMES: &[(&str, &str)] = &[
    (
        "minecraft:ocean_explorer_map",
        "minecraft:ocean_monument_map",
    ),
    ("minecraft:swamp_explorer_map", "minecraft:swamp_hut_map"),
    (
        "minecraft:trial_explorer_map",
        "minecraft:buried_trial_chambers_map",
    ),
    (
        "minecraft:woodland_explorer_map",
        "minecraft:woodland_mansion_map",
    ),
    (
        "minecraft:jungle_explorer_map",
        "minecraft:jungle_pyramid_map",
    ),
];

const BOOL_RULES: &[(&str, &str, bool)] = &[
    (
        "allowEnteringNetherUsingPortals",
        "minecraft:allow_entering_nether_using_portals",
        false,
    ),
    (
        "announceAdvancements",
        "minecraft:show_advancement_messages",
        false,
    ),
    (
        "blockExplosionDropDecay",
        "minecraft:block_explosion_drop_decay",
        false,
    ),
    (
        "commandBlockOutput",
        "minecraft:command_block_output",
        false,
    ),
    (
        "enableCommandBlocks",
        "minecraft:command_blocks_work",
        false,
    ),
    (
        "commandBlocksEnabled",
        "minecraft:command_blocks_work",
        false,
    ),
    (
        "disableElytraMovementCheck",
        "minecraft:elytra_movement_check",
        true,
    ),
    (
        "disablePlayerMovementCheck",
        "minecraft:player_movement_check",
        true,
    ),
    ("disableRaids", "minecraft:raids", true),
    ("doDaylightCycle", "minecraft:advance_time", false),
    ("doEntityDrops", "minecraft:entity_drops", false),
    ("doImmediateRespawn", "minecraft:immediate_respawn", false),
    ("doInsomnia", "minecraft:spawn_phantoms", false),
    ("doLimitedCrafting", "minecraft:limited_crafting", false),
    ("doMobLoot", "minecraft:mob_drops", false),
    ("doMobSpawning", "minecraft:spawn_mobs", false),
    ("doPatrolSpawning", "minecraft:spawn_patrols", false),
    ("doTileDrops", "minecraft:block_drops", false),
    (
        "doTraderSpawning",
        "minecraft:spawn_wandering_traders",
        false,
    ),
    ("doVinesSpread", "minecraft:spread_vines", false),
    ("doWardenSpawning", "minecraft:spawn_wardens", false),
    ("doWeatherCycle", "minecraft:advance_weather", false),
    ("drowningDamage", "minecraft:drowning_damage", false),
    (
        "enderPearlsVanishOnDeath",
        "minecraft:ender_pearls_vanish_on_death",
        false,
    ),
    ("fallDamage", "minecraft:fall_damage", false),
    ("fireDamage", "minecraft:fire_damage", false),
    (
        "forgiveDeadPlayers",
        "minecraft:forgive_dead_players",
        false,
    ),
    ("freezeDamage", "minecraft:freeze_damage", false),
    ("globalSoundEvents", "minecraft:global_sound_events", false),
    ("keepInventory", "minecraft:keep_inventory", false),
    (
        "lavaSourceConversion",
        "minecraft:lava_source_conversion",
        false,
    ),
    ("locatorBar", "minecraft:locator_bar", false),
    ("logAdminCommands", "minecraft:log_admin_commands", false),
    (
        "mobExplosionDropDecay",
        "minecraft:mob_explosion_drop_decay",
        false,
    ),
    ("mobGriefing", "minecraft:mob_griefing", false),
    (
        "naturalRegeneration",
        "minecraft:natural_health_regeneration",
        false,
    ),
    (
        "projectilesCanBreakBlocks",
        "minecraft:projectiles_can_break_blocks",
        false,
    ),
    ("pvp", "minecraft:pvp", false),
    ("reducedDebugInfo", "minecraft:reduced_debug_info", false),
    (
        "sendCommandFeedback",
        "minecraft:send_command_feedback",
        false,
    ),
    ("showDeathMessages", "minecraft:show_death_messages", false),
    ("spawnMonsters", "minecraft:spawn_monsters", false),
    (
        "spawnerBlocksEnabled",
        "minecraft:spawner_blocks_work",
        false,
    ),
    (
        "spectatorsGenerateChunks",
        "minecraft:spectators_generate_chunks",
        false,
    ),
    ("tntExplodes", "minecraft:tnt_explodes", false),
    (
        "tntExplosionDropDecay",
        "minecraft:tnt_explosion_drop_decay",
        false,
    ),
    ("universalAnger", "minecraft:universal_anger", false),
    (
        "waterSourceConversion",
        "minecraft:water_source_conversion",
        false,
    ),
];

const INT_RULES: &[(&str, &str, i32, i32)] = &[
    (
        "commandModificationBlockLimit",
        "minecraft:max_block_modifications",
        1,
        i32::MAX,
    ),
    (
        "maxCommandChainLength",
        "minecraft:max_command_sequence_length",
        0,
        i32::MAX,
    ),
    (
        "maxCommandForkCount",
        "minecraft:max_command_forks",
        0,
        i32::MAX,
    ),
    (
        "maxEntityCramming",
        "minecraft:max_entity_cramming",
        0,
        i32::MAX,
    ),
    (
        "minecartMaxSpeed",
        "minecraft:max_minecart_speed",
        i32::MIN,
        i32::MAX,
    ),
    (
        "playersNetherPortalCreativeDelay",
        "minecraft:players_nether_portal_creative_delay",
        0,
        i32::MAX,
    ),
    (
        "playersNetherPortalDefaultDelay",
        "minecraft:players_nether_portal_default_delay",
        0,
        i32::MAX,
    ),
    (
        "playersSleepingPercentage",
        "minecraft:players_sleeping_percentage",
        0,
        i32::MAX,
    ),
    (
        "randomTickSpeed",
        "minecraft:random_tick_speed",
        0,
        i32::MAX,
    ),
    (
        "snowAccumulationHeight",
        "minecraft:max_snow_accumulation_height",
        0,
        8,
    ),
    (
        "spawnRadius",
        "minecraft:respawn_radius",
        i32::MIN,
        i32::MAX,
    ),
];
