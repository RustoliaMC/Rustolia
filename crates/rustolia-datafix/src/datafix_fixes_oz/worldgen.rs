use super::{Dynamic as D, FixError, MapTag};

pub(super) fn disallow_custom(tag: &D) -> Result<(), FixError> {
    if tag
        .get("dimensions")
        .and_then(D::as_map)
        .is_some_and(|dimensions| {
            dimensions
                .values()
                .any(|d| d.get("type").and_then(D::as_str).is_none())
        })
    {
        return Err(FixError::OldCustomWorld);
    }
    Ok(())
}

pub(super) fn spawn(tag: &mut D) {
    let pos = ["SpawnX", "SpawnY", "SpawnZ"]
        .map(|key| tag.remove(key).and_then(|v| v.as_i32()).unwrap_or(0));
    let yaw = tag
        .remove("SpawnAngle")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    tag.set(
        "spawn",
        D::compound([
            ("dimension", "minecraft:overworld".into()),
            ("pos", D::IntArray(pos.to_vec())),
            ("yaw", D::Float(yaw as f32)),
            ("pitch", D::Float(0.0)),
        ]),
    );
}

fn noise(seed: i64, settings: &str, biome_source: D) -> D {
    D::compound([
        ("type", "minecraft:noise".into()),
        ("seed", D::Long(seed)),
        ("settings", settings.into()),
        ("biome_source", biome_source),
    ])
}

fn layered(seed: i64, legacy: bool, large: bool) -> D {
    let mut source = D::compound([
        ("type", "minecraft:vanilla_layered".into()),
        ("seed", D::Long(seed)),
        ("large_biomes", large.into()),
    ]);
    if legacy {
        source.set("legacy_biome_init_layer", true.into());
    }
    source
}

fn dimension(kind: &str, generator: D) -> D {
    D::compound([("type", kind.into()), ("generator", generator)])
}

fn layer(height: i32, block: &str) -> D {
    D::compound([("height", D::Int(height)), ("block", block.into())])
}

pub(super) fn settings(tag: &mut D) {
    let seed = tag.long("RandomSeed", 0);
    let name = tag
        .get("generatorName")
        .and_then(D::as_str)
        .map(str::to_lowercase);
    let options = tag.get("generatorOptions");
    let legacy = tag
        .get("legacy_custom_options")
        .and_then(D::as_str)
        .or_else(|| {
            if name.as_deref() == Some("customized") {
                options.and_then(D::as_str)
            } else {
                None
            }
        });
    let mut overworld = "minecraft:overworld";
    let generator = match name.as_deref() {
        Some("flat") => {
            let flat = options.unwrap_or(tag);
            D::compound([
                ("type", "minecraft:flat".into()),
                (
                    "settings",
                    D::compound([
                        ("structures", flat_structures(options)),
                        (
                            "layers",
                            options
                                .and_then(|o| o.get("layers"))
                                .cloned()
                                .unwrap_or_else(|| {
                                    D::List(vec![
                                        layer(1, "minecraft:bedrock"),
                                        layer(2, "minecraft:dirt"),
                                        layer(1, "minecraft:grass_block"),
                                    ])
                                }),
                        ),
                        (
                            "biome",
                            if options.is_some() {
                                flat.get("biome")
                                    .and_then(D::as_str)
                                    .unwrap_or("minecraft:plains")
                            } else {
                                "minecraft:plains"
                            }
                            .into(),
                        ),
                    ]),
                ),
            ])
        }
        Some("debug_all_block_states") => D::compound([("type", "minecraft:debug".into())]),
        Some("buffet") => {
            let settings = match options
                .and_then(|o| o.path(&["chunk_generator", "type"]))
                .and_then(D::as_str)
            {
                Some("minecraft:caves") => {
                    overworld = "minecraft:overworld_caves";
                    "minecraft:caves"
                }
                Some("minecraft:floating_islands") => "minecraft:floating_islands",
                _ => "minecraft:overworld",
            };
            let mut source = options
                .and_then(|o| o.get("biome_source"))
                .cloned()
                .unwrap_or_else(|| D::compound([("type", "minecraft:fixed".into())]));
            if source.string("type") == "minecraft:fixed" {
                let biome = source
                    .remove("options")
                    .and_then(|o| {
                        o.list("biomes")
                            .first()
                            .and_then(D::as_str)
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| "minecraft:ocean".into());
                source.set("biome", biome.into());
            }
            noise(seed, settings, source)
        }
        name => {
            let version = tag.int("generatorVersion", 0);
            let legacy = name == Some("default_1_1") || name == Some("default") && version == 0;
            let settings = if name == Some("amplified") {
                "minecraft:amplified"
            } else {
                "minecraft:overworld"
            };
            noise(
                seed,
                settings,
                layered(seed, legacy, name == Some("largebiomes")),
            )
        }
    };
    let dimensions = D::compound([
        ("minecraft:overworld", dimension(overworld, generator)),
        (
            "minecraft:the_nether",
            dimension(
                "minecraft:the_nether",
                noise(
                    seed,
                    "minecraft:nether",
                    D::compound([
                        ("type", "minecraft:multi_noise".into()),
                        ("seed", D::Long(seed)),
                        ("preset", "minecraft:nether".into()),
                    ]),
                ),
            ),
        ),
        (
            "minecraft:the_end",
            dimension(
                "minecraft:the_end",
                noise(
                    seed,
                    "minecraft:end",
                    D::compound([
                        ("type", "minecraft:the_end".into()),
                        ("seed", D::Long(seed)),
                    ]),
                ),
            ),
        ),
    ]);
    let mut result = D::compound([
        ("seed", D::Long(seed)),
        ("generate_features", tag.boolean("MapFeatures", true).into()),
        ("bonus_chest", tag.boolean("BonusChest", false).into()),
        ("dimensions", dimensions),
    ]);
    if let Some(legacy) = legacy {
        result.set("legacy_custom_options", legacy.into());
    }
    *tag = result;
}

#[derive(Clone, Copy)]
struct Placement {
    spacing: i32,
    separation: i32,
    salt: i32,
}

const VILLAGE: (&str, Placement) = (
    "minecraft:village",
    Placement {
        spacing: 32,
        separation: 8,
        salt: 10387312,
    },
);
const MONUMENT: (&str, Placement) = (
    "minecraft:monument",
    Placement {
        spacing: 32,
        separation: 5,
        salt: 10387313,
    },
);
const ENDCITY: (&str, Placement) = (
    "minecraft:endcity",
    Placement {
        spacing: 20,
        separation: 11,
        salt: 10387313,
    },
);
const MANSION: (&str, Placement) = (
    "minecraft:mansion",
    Placement {
        spacing: 80,
        separation: 20,
        salt: 10387319,
    },
);
const BIOME_STRUCTURES: &[(&str, Placement)] = &[
    (
        "minecraft:desert_pyramid",
        Placement {
            spacing: 32,
            separation: 8,
            salt: 14357617,
        },
    ),
    (
        "minecraft:igloo",
        Placement {
            spacing: 32,
            separation: 8,
            salt: 14357618,
        },
    ),
    (
        "minecraft:jungle_pyramid",
        Placement {
            spacing: 32,
            separation: 8,
            salt: 14357619,
        },
    ),
    (
        "minecraft:swamp_hut",
        Placement {
            spacing: 32,
            separation: 8,
            salt: 14357620,
        },
    ),
    (
        "minecraft:pillager_outpost",
        Placement {
            spacing: 32,
            separation: 8,
            salt: 165745296,
        },
    ),
];

fn flat_structures(options: Option<&D>) -> D {
    let mut stronghold = [32, 3, 128];
    let mut has_stronghold = options.is_none();
    let mut config = std::collections::BTreeMap::new();
    if options.is_none() {
        config.insert(VILLAGE.0, VILLAGE.1);
    }
    if let Some(structures) = options
        .and_then(|o| o.get("structures"))
        .and_then(D::as_map)
    {
        for (name, entries) in structures {
            let Some(entries) = entries.as_map() else {
                continue;
            };
            for (key, value) in entries {
                let value = value.as_str().and_then(|v| v.parse::<i32>().ok());
                if name == "stronghold" {
                    has_stronghold = true;
                    for (field, target) in ["distance", "spread", "count"]
                        .into_iter()
                        .zip(&mut stronghold)
                    {
                        if key == field {
                            *target = value.unwrap_or(*target).max(1);
                        }
                    }
                    continue;
                }
                let (targets, min) = match (name.as_str(), key.as_str()) {
                    ("village", "distance") => (std::slice::from_ref(&VILLAGE), 9),
                    ("biome_1", "distance") => (BIOME_STRUCTURES, 9),
                    ("endcity", "distance") => (std::slice::from_ref(&ENDCITY), 1),
                    ("mansion", "distance") => (std::slice::from_ref(&MANSION), 1),
                    ("oceanmonument", "spacing" | "separation") => {
                        (std::slice::from_ref(&MONUMENT), 1)
                    }
                    _ => continue,
                };
                for &(id, default) in targets {
                    let placement = config.entry(id).or_insert(default);
                    let fallback = if key == "separation" {
                        placement.separation
                    } else {
                        placement.spacing
                    };
                    // The historical separation option also writes spacing.
                    placement.spacing = value.unwrap_or(fallback).max(min);
                }
            }
        }
    }
    let structures = config
        .into_iter()
        .map(|(id, p)| {
            (
                id.into(),
                D::compound([
                    ("spacing", D::Int(p.spacing)),
                    ("separation", D::Int(p.separation)),
                    ("salt", D::Int(p.salt)),
                ]),
            )
        })
        .collect::<MapTag>();
    let mut result = D::compound([("structures", D::Compound(structures))]);
    if has_stronghold {
        let [distance, spread, count] = stronghold;
        result.set(
            "stronghold",
            D::compound([
                ("distance", D::Int(distance)),
                ("spread", D::Int(spread)),
                ("count", D::Int(count)),
            ]),
        );
    }
    result
}

pub(super) fn height_and_biome(tag: &mut D) {
    let previous = tag.remove("has_increased_height_already");
    let experimental = previous.is_none();
    let already_increased = previous.and_then(|v| v.as_bool()).unwrap_or(true);
    tag.update("dimensions", |dimensions| {
        dimensions.update("minecraft:overworld", |world| {
            world.update("generator", |generator| match generator.string("type") {
                "minecraft:noise" => {
                    let mut large = false;
                    generator.update("biome_source", |source| {
                        let kind = source.string("type");
                        if kind == "minecraft:vanilla_layered"
                            || experimental && kind == "minecraft:multi_noise"
                        {
                            large = source.boolean("large_biomes", false);
                            *source = D::compound([
                                ("preset", "minecraft:overworld".into()),
                                ("type", "minecraft:multi_noise".into()),
                            ]);
                        }
                    });
                    if large && generator.string("settings") == "minecraft:overworld" {
                        generator.set("settings", "minecraft:large_biomes".into());
                    }
                }
                "minecraft:flat" if !already_increased => {
                    generator.update("settings", |settings| {
                        settings.update("layers", |layers| {
                            layers.stream_list().insert(0, layer(64, "minecraft:air"));
                        })
                    });
                }
                _ => {}
            });
        })
    });
}

pub(super) fn flatten_structures(tag: &mut D) {
    tag.update("dimensions", |dimensions| {
        dimensions.map_values(|dimension| {
            dimension.update("generator", |generator| {
                generator.update("settings", |settings| {
                    settings.update("structures", |wrapped| {
                        let mut structures = wrapped.map_or_empty("structures");
                        structures.map_values(|entry| {
                            entry.set("type", "minecraft:random_spread".into())
                        });
                        if let Some(mut stronghold) = wrapped.remove("stronghold") {
                            stronghold.set("type", "minecraft:concentric_rings".into());
                            structures.set("minecraft:stronghold", stronghold);
                        }
                        *wrapped = structures;
                    });
                })
            });
        })
    });
}
