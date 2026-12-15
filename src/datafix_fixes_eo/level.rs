use super::registry::Rule;
mod tables;

use super::{Dynamic as D, Options, Target, entity::fix_pos, nbt::namespaced, text, uuid};
use tables::*;

const FLAT_DEFAULT: &str = "minecraft:bedrock,2*minecraft:dirt,minecraft:grass_block;1;village";

pub(super) fn apply(rule: Rule, target: Target, tag: &mut D, options: &Options<'_>) {
    match rule {
        Rule::FeatureFlagRemoveFix => remove_flags(tag, options.remove_flags),
        Rule::GameRuleRegistryFix => {
            tag.rename("GameRules", "game_rules");
            tag.update("game_rules", game_rules);
        }
        Rule::LegacyDimensionIdFix if target == Target::Player => {
            tag.update("Dimension", dimension)
        }
        Rule::LegacyDimensionIdFix => {
            tag.update("data", |data| data.update("dimension", dimension))
        }
        Rule::LegacyDragonFightFix if tag.get("DragonFight").is_none() => {
            let mut fight = tag
                .get("DimensionData")
                .and_then(|data| data.get("1"))
                .and_then(|end| end.get("DragonFight"))
                .cloned()
                .unwrap_or_else(D::empty_map);
            fight.update("ExitPortalLocation", fix_pos);
            tag.set("DragonFight", fight);
        }
        Rule::LegacyWorldBorderFix => border(tag),
        Rule::LevelDatDifficultyFix => {
            let difficulty = match tag.int("Difficulty", 2) {
                0 => "peaceful",
                1 => "easy",
                3 => "hard",
                _ => "normal",
            };
            tag.set(
                "difficulty_settings",
                D::compound([
                    ("difficulty", D::string(difficulty)),
                    ("hardcore", D::boolean(tag.flag("hardcore", false))),
                    ("locked", D::boolean(tag.flag("DifficultyLocked", false))),
                ]),
            );
            tag.remove_fields(&["Difficulty", "hardcore", "DifficultyLocked"]);
        }
        Rule::LevelDatToSavedDataPreparationFix => prepare_saved_data(tag),
        Rule::LevelDataGeneratorOptionsFix => {
            if tag.str("generatorName").eq_ignore_ascii_case("flat") {
                tag.set(
                    "generatorOptions",
                    flat_options(tag.str("generatorOptions")),
                );
            } else if tag.str("generatorName").eq_ignore_ascii_case("buffet")
                && let Some(value) = tag
                    .get("generatorOptions")
                    .and_then(D::as_str)
                    .and_then(|s| text::parse_json(s, true))
            {
                tag.set("generatorOptions", value);
            }
        }
        Rule::LevelFlatGeneratorInfoFix
            if tag.str("generatorName").eq_ignore_ascii_case("flat") =>
        {
            tag.update("generatorOptions", |options| {
                if let Some(value) = options.as_str() {
                    *options = D::string(flat_info(value));
                }
            });
        }
        Rule::LevelLegacyWorldGenSettingsFix => {
            let mut worldgen = tag.remove("WorldGenSettings").unwrap_or_else(D::empty_map);
            for key in [
                "RandomSeed",
                "generatorName",
                "generatorOptions",
                "generatorVersion",
                "legacy_custom_options",
                "MapFeatures",
                "BonusChest",
            ] {
                tag.move_field(key, &mut worldgen, key);
            }
            tag.set("WorldGenSettings", worldgen);
        }
        Rule::LevelUUIDFix => uuid::level(tag),
        Rule::MissingDimensionFix
            if tag
                .get("dimensions")
                .and_then(D::as_map)
                .is_some_and(|map| map.is_empty()) =>
        {
            tag.set("dimensions", default_dimensions(tag.long("seed", 0)));
        }
        Rule::NamespacedTypeRenameFix => {
            if let (Some(id), Some(rename)) = (tag.as_str(), options.rename) {
                *tag = D::string(rename(&namespaced(id)));
            }
        }
        _ => {}
    }
}

fn remove_flags(tag: &mut D, flags: Option<&[&str]>) {
    const RETIRED: &[&str] = &[
        "minecraft:update_1_20",
        "minecraft:update_1_21",
        "minecraft:bundle",
        "minecraft:winter_drop",
        "minecraft:locator_bar",
    ];
    let flags = flags.unwrap_or(RETIRED);
    let mut removed = tag.list("removed_features").to_vec();
    if let Some(D::List(enabled)) = tag.get_mut("enabled_features") {
        enabled.retain(|flag| {
            if flag.as_str().is_some_and(|flag| flags.contains(&flag)) {
                removed.push(flag.clone());
                false
            } else {
                true
            }
        });
    }
    if !removed.is_empty() {
        tag.set("removed_features", D::List(removed));
    }
}

fn game_rules(tag: &mut D) {
    if !tag
        .get("doFireTick")
        .and_then(D::as_str)
        .unwrap_or("true")
        .eq_ignore_ascii_case("true")
    {
        tag.set("minecraft:fire_spread_radius_around_player", D::Int(0));
    } else if tag
        .str("allowFireTicksAwayFromPlayer")
        .eq_ignore_ascii_case("true")
    {
        tag.set("minecraft:fire_spread_radius_around_player", D::Int(-1));
    }
    tag.remove_fields(&[
        "spawnChunkRadius",
        "entitiesWithPassengersCanUsePortals",
        "gameLoopFunction",
        "doFireTick",
        "allowFireTicksAwayFromPlayer",
    ]);
    for &(old, new, conversion) in GAME_RULES {
        if let Some(value) = tag.remove(old) {
            let string = value.as_str().unwrap_or_default();
            let converted = match conversion {
                Conversion::Boolean => D::boolean(string.eq_ignore_ascii_case("true")),
                Conversion::Invert => D::boolean(!string.eq_ignore_ascii_case("true")),
                Conversion::Integer(min, max) => string
                    .parse::<i32>()
                    .map_or(value, |n| D::Int(n.clamp(min, max))),
            };
            tag.set(new, converted);
        }
    }
}

fn dimension(value: &mut D) {
    if let Some(id) = value.as_i32() {
        *value = D::string(match id {
            -1 => "minecraft:the_nether",
            1 => "minecraft:the_end",
            _ => "minecraft:overworld",
        });
    }
}

fn border(tag: &mut D) {
    let mut border = D::empty_map();
    for (old, new, default) in [
        ("BorderCenterX", "center_x", 0.0),
        ("BorderCenterZ", "center_z", 0.0),
        ("BorderSize", "size", f64::from(5.999997e7_f32)),
        ("BorderSizeLerpTarget", "lerp_target", 0.0),
        ("BorderSafeZone", "safe_zone", 5.0),
        ("BorderDamagePerBlock", "damage_per_block", 0.2),
    ] {
        border.set(new, D::double(tag.number(old, default)));
        tag.remove(old);
    }
    border.set("lerp_time", D::Long(tag.long("BorderSizeLerpTime", 0)));
    border.set("warning_blocks", D::Int(tag.int("BorderWarningBlocks", 5)));
    border.set("warning_time", D::Int(tag.int("BorderWarningTime", 15)));
    tag.remove_fields(&[
        "BorderSizeLerpTime",
        "BorderWarningBlocks",
        "BorderWarningTime",
    ]);
    tag.set("world_border", border);
}

fn prepare_saved_data(tag: &mut D) {
    if let Some(mut fight) = tag.remove("DragonFight") {
        fight.renames(&[
            ("NeedsStateScanning", "needs_state_scanning"),
            ("DragonKilled", "dragon_killed"),
            ("PreviouslyKilled", "previously_killed"),
            ("Dragon", "dragon_uuid"),
            ("ExitPortalLocation", "exit_portal_location"),
            ("Gateways", "gateways"),
        ]);
        if fight.flag("IsRespawning", false) {
            fight.set("respawn_stage", D::string("start"));
            fight.set("respawn_time", D::Int(0));
        }
        fight.remove("IsRespawning");
        tag.set("dragon_fight", fight);
    }
    tag.set(
        "wandering_trader_migration_data",
        D::compound([
            (
                "spawn_delay",
                D::Int(tag.int("WanderingTraderSpawnDelay", 24000)),
            ),
            (
                "spawn_chance",
                D::Int(tag.int("WanderingTraderSpawnChance", 25)),
            ),
        ]),
    );
    tag.set(
        "weather_data",
        D::compound([
            ("clear_weather_time", D::Int(tag.int("clearWeatherTime", 0))),
            ("rain_time", D::Int(tag.int("rainTime", 0))),
            ("thunder_time", D::Int(tag.int("thunderTime", 0))),
            ("raining", D::boolean(tag.flag("raining", false))),
            ("thundering", D::boolean(tag.flag("thundering", false))),
        ]),
    );
    tag.remove_fields(&[
        "WanderingTraderSpawnDelay",
        "WanderingTraderSpawnChance",
        "WanderingTraderId",
        "clearWeatherTime",
        "rainTime",
        "thunderTime",
        "raining",
        "thundering",
    ]);
    let mut events = tag
        .remove("ScheduledEvents")
        .filter(|v| v.as_list().is_some())
        .unwrap_or(D::List(Vec::new()));
    events.each(|event| {
        event.renames(&[
            ("Name", "id"),
            ("TriggerTime", "trigger_time"),
            ("Callback", "callback"),
        ]);
        event.update("callback", |callback| {
            callback.renames(&[("Type", "type"), ("Name", "id")])
        });
    });
    tag.set("scheduled_events", D::compound([("events", events)]));
    if let Some(mut settings) = tag.remove("WorldGenSettings") {
        settings.rename("generate_features", "generate_structures");
        tag.set("world_gen_settings", settings);
    }
}

fn lookup<K: Copy + Ord, V: Copy>(table: &[(K, V)], key: K) -> Option<V> {
    table
        .binary_search_by_key(&key, |(k, _)| *k)
        .ok()
        .map(|i| table[i].1)
}

fn flat_info(input: &str) -> String {
    if input.is_empty() {
        return FLAT_DEFAULT.to_owned();
    }
    let mut parts = input.splitn(5, ';');
    let first = parts.next().unwrap_or_default();
    let (version, layers) = parts.next().map_or((0, first), |layers| {
        (first.parse::<i32>().unwrap_or(0), layers)
    });
    if !(0..=3).contains(&version) {
        return FLAT_DEFAULT.to_owned();
    }
    let delimiter = if version < 3 { 'x' } else { '*' };
    let mut result = layers
        .split(',')
        .map(|layer| {
            let (height, block) = layer
                .split_once(delimiter)
                .map_or((1, layer), |(count, name)| {
                    (count.parse::<i32>().unwrap_or(0), name)
                });
            let mut parts = block.splitn(3, ':');
            let first = parts.next().unwrap_or_default();
            let block = if first == "minecraft" {
                parts.next().unwrap_or_default()
            } else {
                first
            };
            let id = if version == 3 {
                lookup(BLOCK_IDS, format!("minecraft:{block}").as_str()).unwrap_or(0)
            } else {
                block.parse::<i32>().unwrap_or(0)
            };
            let data = parts
                .next()
                .and_then(|p| p.parse::<i32>().ok())
                .unwrap_or(0);
            let packed = id.wrapping_shl(4) | data;
            let name = lookup(BLOCK_VARIANTS, packed)
                .or_else(|| lookup(BLOCK_DEFAULTS, packed >> 4))
                .unwrap_or("minecraft:air");
            if height == 1 {
                name.to_owned()
            } else {
                format!("{height}*{name}")
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    for part in parts {
        result.push(';');
        result.push_str(part);
    }
    result
}

fn flat_options(input: &str) -> D {
    fn layer(height: i32, block: &str) -> D {
        D::compound([("height", D::Int(height)), ("block", D::string(block))])
    }
    let mut parts = input.split(';');
    let first = parts.next().unwrap_or_default();
    let layers = if input.is_empty() {
        vec![
            layer(1, "minecraft:bedrock"),
            layer(2, "minecraft:dirt"),
            layer(1, "minecraft:grass_block"),
        ]
    } else {
        let mut split: Vec<_> = first.split(',').collect();
        if !first.is_empty() {
            while split.last() == Some(&"") {
                split.pop();
            }
        }
        split
            .into_iter()
            .map(|part| {
                if let Some((height, name)) = part.split_once('*') {
                    Some(layer(height.parse().ok()?, name))
                } else {
                    Some(layer(1, part))
                }
            })
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    };
    let mut biome = "minecraft:plains";
    let mut structures = D::empty_map();
    if !layers.is_empty() {
        if let Some(id) = parts.next() {
            biome = lookup(BIOMES, id).unwrap_or("minecraft:plains");
        }
        if let Some(options) = parts.next() {
            for entry in options.to_lowercase().split(',') {
                let (structure, args) = entry.split_once('(').unwrap_or((entry, ""));
                if structure.is_empty() {
                    continue;
                }
                let mut data = D::empty_map();
                if let Some(args) = args.strip_suffix(')') {
                    for arg in args.split(' ') {
                        if let Some((key, value)) = arg.split_once('=') {
                            data.set(key, D::string(value));
                        }
                    }
                }
                structures.set(structure, data);
            }
        } else {
            structures.set("village", D::empty_map());
        }
    }
    D::compound([
        ("layers", D::List(layers)),
        ("biome", D::string(biome)),
        ("structures", structures),
    ])
}

fn default_dimensions(seed: i64) -> D {
    let noise = |dimension, settings, biome_source| {
        D::compound([
            ("type", D::string(dimension)),
            (
                "generator",
                D::compound([
                    ("type", D::string("minecraft:noise")),
                    ("seed", D::Long(seed)),
                    ("settings", D::string(settings)),
                    ("biome_source", biome_source),
                ]),
            ),
        ])
    };
    let overworld = noise(
        "minecraft:overworld",
        "minecraft:overworld",
        D::compound([
            ("type", D::string("minecraft:vanilla_layered")),
            ("seed", D::Long(seed)),
            ("large_biomes", D::boolean(false)),
        ]),
    );
    let nether = noise(
        "minecraft:the_nether",
        "minecraft:nether",
        D::compound([
            ("type", D::string("minecraft:multi_noise")),
            ("seed", D::Long(seed)),
            ("preset", D::string("minecraft:nether")),
        ]),
    );
    let end = noise(
        "minecraft:the_end",
        "minecraft:end",
        D::compound([
            ("type", D::string("minecraft:the_end")),
            ("seed", D::Long(seed)),
        ]),
    );
    D::compound([
        ("minecraft:overworld", overworld),
        ("minecraft:the_nether", nether),
        ("minecraft:the_end", end),
    ])
}
