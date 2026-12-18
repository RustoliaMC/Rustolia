use super::{
    MapTag, Tag,
    ir::{Fields, map},
    registry::{ConversionError, Result},
};

pub(super) fn collect_legacy_settings(level: &mut MapTag) {
    let fields: Vec<_> = [
        "RandomSeed",
        "generatorName",
        "generatorOptions",
        "generatorVersion",
        "legacy_custom_options",
        "MapFeatures",
        "BonusChest",
    ]
    .into_iter()
    .filter_map(|key| level.remove(key).map(|value| (key, value)))
    .collect();
    level
        .map_or_insert("WorldGenSettings")
        .extend(fields.into_iter().map(|(key, value)| (key.into(), value)));
}

fn layered(seed: i64, legacy: bool, large: bool) -> MapTag {
    let mut source = map([
        ("type", "minecraft:vanilla_layered".into()),
        ("seed", Tag::Long(seed)),
        ("large_biomes", Tag::Byte(i8::from(large))),
    ]);
    if legacy {
        source.put("legacy_biome_init_layer", Tag::Byte(1));
    }
    source
}

fn noise(seed: i64, settings: &str, source: MapTag) -> MapTag {
    map([
        ("type", "minecraft:noise".into()),
        ("biome_source", source.into()),
        ("seed", Tag::Long(seed)),
        ("settings", settings.into()),
    ])
}

fn default_overworld(seed: i64) -> MapTag {
    noise(seed, "minecraft:overworld", layered(seed, false, false))
}

fn dimensions(seed: i64, overworld: MapTag, caves: bool) -> MapTag {
    fn dimension(ty: &str, generator: MapTag) -> Tag {
        map([("type", ty.into()), ("generator", generator.into())]).into()
    }

    let nether = map([
        ("type", "minecraft:multi_noise".into()),
        ("seed", Tag::Long(seed)),
        ("preset", "minecraft:nether".into()),
    ]);
    let end = map([
        ("type", "minecraft:the_end".into()),
        ("seed", Tag::Long(seed)),
    ]);
    map([
        (
            "minecraft:overworld",
            dimension(
                if caves {
                    "minecraft:overworld_caves"
                } else {
                    "minecraft:overworld"
                },
                overworld,
            ),
        ),
        (
            "minecraft:the_nether",
            dimension(
                "minecraft:the_nether",
                noise(seed, "minecraft:nether", nether),
            ),
        ),
        (
            "minecraft:the_end",
            dimension("minecraft:the_end", noise(seed, "minecraft:end", end)),
        ),
    ])
}

fn layer(height: i32, block: &str) -> Tag {
    map([("height", Tag::Int(height)), ("block", block.into())]).into()
}

pub(super) fn rewrite(data: &mut MapTag) {
    let seed = data.long("RandomSeed");
    let name = data.str("generatorName").map(str::to_ascii_lowercase);
    let options = data.map("generatorOptions");
    let legacy = data.str("legacy_custom_options").or_else(|| {
        (name.as_deref() == Some("customized"))
            .then(|| data.str("generatorOptions"))
            .flatten()
    });
    let mut caves = false;
    let generator = match name.as_deref() {
        None | Some("customized") => default_overworld(seed),
        Some("flat") => {
            let layers = options
                .and_then(|options| options.list("layers"))
                .map_or_else(
                    || {
                        vec![
                            layer(1, "minecraft:bedrock"),
                            layer(2, "minecraft:dirt"),
                            layer(1, "minecraft:grass_block"),
                        ]
                    },
                    <[Tag]>::to_vec,
                );
            let settings = map([
                ("structures", flat_structures(options).into()),
                ("layers", Tag::List(layers)),
                (
                    "biome",
                    options
                        .and_then(|options| options.str("biome"))
                        .unwrap_or("minecraft:plains")
                        .into(),
                ),
            ]);
            map([
                ("type", "minecraft:flat".into()),
                ("settings", settings.into()),
            ])
        }
        Some("debug_all_block_states") => map([("type", "minecraft:debug".into())]),
        Some("buffet") => {
            let ty = match options
                .and_then(|options| options.map("chunk_generator"))
                .and_then(|chunk| chunk.str("type"))
            {
                Some("minecraft:caves") => {
                    caves = true;
                    "minecraft:caves"
                }
                Some("minecraft:floating_islands") => "minecraft:floating_islands",
                _ => "minecraft:overworld",
            };
            let mut source = options
                .and_then(|options| options.map("biome_source"))
                .cloned()
                .unwrap_or_else(|| map([("type", "minecraft:fixed".into())]));
            if source.str("type") == Some("minecraft:fixed") {
                let biome = source
                    .map("options")
                    .and_then(|options| options.list("biomes"))
                    .and_then(|biomes| biomes.first())
                    .and_then(Tag::as_str)
                    .unwrap_or("minecraft:ocean")
                    .to_owned();
                source.remove("options");
                source.put("biome", biome);
            }
            noise(seed, ty, source)
        }
        Some(name) => noise(
            seed,
            if name == "amplified" {
                "minecraft:amplified"
            } else {
                "minecraft:overworld"
            },
            layered(
                seed,
                name == "default_1_1" || (name == "default" && data.int("generatorVersion") == 0),
                name == "largebiomes",
            ),
        ),
    };
    let mut output = map([
        ("seed", Tag::Long(seed)),
        (
            "generate_features",
            Tag::Byte(i8::from(data.boolean("MapFeatures", true))),
        ),
        (
            "bonus_chest",
            Tag::Byte(i8::from(data.boolean("BonusChest", false))),
        ),
        ("dimensions", dimensions(seed, generator, caves).into()),
    ]);
    if let Some(legacy) = legacy {
        output.put("legacy_custom_options", legacy);
    }
    *data = output;
}

fn flat_structures(options: Option<&MapTag>) -> MapTag {
    // (spacing, separation, salt)
    const DEFAULTS: &[(&str, (i32, i32, i32))] = &[
        ("minecraft:village", (32, 8, 10387312)),
        ("minecraft:desert_pyramid", (32, 8, 14357617)),
        ("minecraft:igloo", (32, 8, 14357618)),
        ("minecraft:jungle_pyramid", (32, 8, 14357619)),
        ("minecraft:swamp_hut", (32, 8, 14357620)),
        ("minecraft:pillager_outpost", (32, 8, 165745296)),
        ("minecraft:monument", (32, 5, 10387313)),
        ("minecraft:endcity", (20, 11, 10387313)),
        ("minecraft:mansion", (80, 20, 10387319)),
    ];
    let mut stronghold = options.is_none();
    let (mut distance, mut spread, mut count) = (32, 3, 128);
    let mut structures = std::collections::BTreeMap::new();
    if options.is_none() {
        structures.insert(DEFAULTS[0].0, DEFAULTS[0].1);
    }
    for (name, value) in options
        .and_then(|options| options.map("structures"))
        .into_iter()
        .flatten()
    {
        let Some(values) = value.as_map() else {
            continue;
        };
        for (key, value) in values {
            let input = value.as_str().and_then(|value| value.parse::<i32>().ok());
            if name == "stronghold" {
                stronghold = true;
                let target = match key.as_str() {
                    "distance" => &mut distance,
                    "spread" => &mut spread,
                    "count" => &mut count,
                    _ => continue,
                };
                *target = input.unwrap_or(*target).max(1);
                continue;
            }
            let (range, minimum) = match (name.as_str(), key.as_str()) {
                ("village", "distance") => (0..1, 9),
                ("biome_1", "distance") => (1..6, 9),
                ("endcity", "distance") => (7..8, 1),
                ("mansion", "distance") => (8..9, 1),
                ("oceanmonument", "distance" | "spacing" | "separation") => (6..7, 1),
                _ => continue,
            };
            for &(id, defaults) in &DEFAULTS[range] {
                let config = structures.entry(id).or_insert(defaults);
                // V2550 writes spacing for the monument's separation option as well.
                let previous = if key == "separation" {
                    config.1
                } else {
                    config.0
                };
                config.0 = input.unwrap_or(previous).max(minimum);
            }
        }
    }
    let structures: MapTag = structures
        .into_iter()
        .map(|(id, (spacing, separation, salt))| {
            (
                id.into(),
                map([
                    ("spacing", Tag::Int(spacing)),
                    ("separation", Tag::Int(separation)),
                    ("salt", Tag::Int(salt)),
                ])
                .into(),
            )
        })
        .collect();
    let mut output = map([("structures", structures.into())]);
    if stronghold {
        output.put(
            "stronghold",
            map([
                ("distance", Tag::Int(distance)),
                ("spread", Tag::Int(spread)),
                ("count", Tag::Int(count)),
            ]),
        );
    }
    output
}

pub(super) fn recreate_dimensions(data: &mut MapTag) {
    let seed = data.long("seed");
    if data.map_or_insert("dimensions").is_empty() {
        data.put(
            "dimensions",
            dimensions(seed, default_overworld(seed), false),
        );
    }
}

pub(super) fn height_flag(data: &mut MapTag, value: bool) {
    data.entry("has_increased_height_already".into())
        .or_insert(Tag::Byte(i8::from(value)));
}

pub(super) fn change_height(data: &mut MapTag) {
    let flag = data.remove("has_increased_height_already");
    let Some(generator) = data
        .map_mut("dimensions")
        .and_then(|dims| dims.map_mut("minecraft:overworld"))
        .and_then(|world| world.map_mut("generator"))
    else {
        return;
    };

    match generator.str("type") {
        Some("minecraft:noise") => {
            let Some(source) = generator.map("biome_source") else {
                return;
            };
            let source_type = source.str("type");
            if source_type == Some("minecraft:vanilla_layered")
                || (flag.is_none() && source_type == Some("minecraft:multi_noise"))
            {
                let large = source.boolean("large_biomes", false);
                generator.put(
                    "biome_source",
                    map([
                        ("preset", "minecraft:overworld".into()),
                        ("type", "minecraft:multi_noise".into()),
                    ]),
                );
                if large && generator.str("settings") == Some("minecraft:overworld") {
                    generator.put("settings", "minecraft:large_biomes");
                }
            }
        }
        Some("minecraft:flat") if flag.as_ref().and_then(Tag::boolean) == Some(false) => {
            if let Some(layers) = generator
                .map_mut("settings")
                .and_then(|settings| settings.get_mut("layers"))
                .and_then(Tag::as_list_mut)
            {
                layers.insert(0, layer(64, "minecraft:air"));
            }
        }
        _ => {}
    }
}

pub(super) fn check_dimensions(data: &mut Tag) -> Result {
    if let Some(dimensions) = data.as_map().and_then(|root| root.map("dimensions"))
        && dimensions
            .values()
            .filter_map(Tag::as_map)
            .any(|dimension| !dimension.contains_key("type"))
    {
        return Err(ConversionError::OldCustomWorld);
    }
    Ok(())
}

pub(super) fn placements(data: &mut MapTag) {
    let Some(dimensions) = data.map_mut("dimensions") else {
        return;
    };
    for dimension in dimensions.values_mut().filter_map(Tag::as_map_mut) {
        let Some(structures) = dimension
            .map_mut("generator")
            .and_then(|generator| generator.map_mut("settings"))
            .and_then(|settings| settings.map_mut("structures"))
        else {
            continue;
        };
        for structure in structures.values_mut().filter_map(Tag::as_map_mut) {
            structure.put("type", "minecraft:random_spread");
        }
        if let Some(stronghold) = structures.map_mut("stronghold") {
            stronghold.put("type", "minecraft:concentric_rings");
            let copy = stronghold.clone();
            structures.put("minecraft:stronghold", copy);
        }
    }
}

pub(super) fn feature_pool(data: &mut MapTag) {
    for child in data.maps("Children") {
        if !matches!(
            child.str("id"),
            Some(
                "minecraft:jigsaw"
                    | "minecraft:nvi"
                    | "minecraft:pcp"
                    | "minecraft:bastionremnant"
                    | "minecraft:runtime"
            )
        ) {
            continue;
        }
        let Some(pool) = child.map_mut("pool_element") else {
            continue;
        };
        if pool.str("element_type") != Some("minecraft:feature_pool_element") {
            continue;
        }
        if let Some(replacement) = pool.map("feature").and_then(feature_id) {
            pool.put("feature", replacement);
        }
    }
}

fn feature_id(feature: &MapTag) -> Option<&'static str> {
    let config = feature.map("config");
    let provider = config.and_then(|config| config.map("state_provider"));
    let state_type = provider.and_then(|p| p.str("type"));
    let state_name = provider
        .and_then(|p| p.map("state"))
        .and_then(|state| state.str("Name"));
    let first_entry = provider
        .and_then(|p| p.list("entries"))
        .and_then(|list| list.first())
        .and_then(Tag::as_map)
        .and_then(|entry| entry.map("data"))
        .and_then(|entry| entry.str("Name"));
    let foliage = config
        .and_then(|c| c.map("foliage_placer"))
        .and_then(|foliage| foliage.str("type"));
    let leaves = config
        .and_then(|c| c.map("leaves_provider"))
        .and_then(|p| p.map("state"))
        .and_then(|state| state.str("Name"));
    let feature_type = feature.str("type").filter(|s| !s.is_empty()).or_else(|| {
        feature.str("name").map(|name| {
            if name == "minecraft:normal_tree" {
                "minecraft:tree"
            } else {
                name
            }
        })
    });
    match feature_type? {
        "minecraft:random_patch" => match (state_type, state_name, first_entry) {
            (Some("minecraft:simple_state_provider"), Some("minecraft:sweet_berry_bush"), _) => {
                Some("minecraft:patch_berry_bush")
            }
            (Some("minecraft:simple_state_provider"), Some("minecraft:cactus"), _) => {
                Some("minecraft:patch_cactus")
            }
            (
                Some("minecraft:weighted_state_provider"),
                _,
                Some("minecraft:grass" | "minecraft:fern"),
            ) => Some("minecraft:patch_taiga_grass"),
            _ => None,
        },
        "minecraft:block_pile" => match (state_type, state_name, first_entry) {
            (
                Some("minecraft:simple_state_provider" | "minecraft:rotated_block_provider"),
                Some("minecraft:hay_block"),
                _,
            ) => Some("minecraft:pile_hay"),
            (
                Some("minecraft:simple_state_provider" | "minecraft:rotated_block_provider"),
                Some("minecraft:melon"),
                _,
            ) => Some("minecraft:pile_melon"),
            (
                Some("minecraft:simple_state_provider" | "minecraft:rotated_block_provider"),
                Some("minecraft:snow"),
                _,
            ) => Some("minecraft:pile_snow"),
            (
                Some("minecraft:weighted_state_provider"),
                _,
                Some("minecraft:packed_ice" | "minecraft:blue_ice"),
            ) => Some("minecraft:pile_ice"),
            (
                Some("minecraft:weighted_state_provider"),
                _,
                Some("minecraft:jack_o_lantern" | "minecraft:pumpkin"),
            ) => Some("minecraft:pile_pumpkin"),
            _ => None,
        },
        "minecraft:flower" => Some("minecraft:flower_plain"),
        "minecraft:tree" => match (foliage, leaves) {
            (Some("minecraft:acacia_foliage_placer"), _) => Some("minecraft:acacia"),
            (Some("minecraft:blob_foliage_placer"), Some("minecraft:oak_leaves")) => {
                Some("minecraft:oak")
            }
            (Some("minecraft:pine_foliage_placer"), _) => Some("minecraft:pine"),
            (Some("minecraft:spruce_foliage_placer"), _) => Some("minecraft:spruce"),
            _ => None,
        },
        _ => None,
    }
}
