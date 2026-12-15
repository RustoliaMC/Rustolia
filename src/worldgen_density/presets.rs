//! World preset dimensions and vanilla bootstrap.
use super::flat::FlatSettings;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const OVERWORLD: &str = "minecraft:overworld";
pub const NETHER: &str = "minecraft:the_nether";
pub const END: &str = "minecraft:the_end";
const BUILTIN_ORDER: [&str; 3] = [OVERWORLD, NETHER, END];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldPreset {
    #[serde(deserialize_with = "dimensions")]
    pub dimensions: BTreeMap<String, LevelStem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LevelStem {
    #[serde(rename = "type")]
    pub dimension_type: Value,
    pub generator: ChunkGenerator,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ChunkGenerator {
    #[serde(rename = "minecraft:noise", alias = "noise")]
    Noise {
        biome_source: Value,
        settings: Value,
    },
    #[serde(rename = "minecraft:flat", alias = "flat")]
    Flat { settings: FlatSettings },
    #[serde(rename = "minecraft:debug", alias = "debug")]
    Debug,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorldPresetHolder {
    Reference(#[serde(deserialize_with = "super::deserialize_identifier")] String),
    Inline(WorldPreset),
}

fn dimensions<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, LevelStem>, D::Error> {
    let raw = BTreeMap::<String, LevelStem>::deserialize(d)?;
    let mut dimensions = BTreeMap::new();
    for (id, mut stem) in raw {
        if !super::valid_identifier(&id) {
            return Err(serde::de::Error::custom("invalid dimension key"));
        }
        if let Value::String(value) = &mut stem.dimension_type {
            *value = super::identifier(value);
        }
        dimensions.insert(super::identifier(&id), stem);
    }
    if !dimensions.contains_key(OVERWORLD) {
        return Err(serde::de::Error::custom("Missing overworld dimension"));
    }
    Ok(dimensions)
}

impl WorldPreset {
    pub fn overworld(&self) -> Option<&LevelStem> {
        self.dimensions.get(OVERWORLD)
    }
    pub fn create_world_dimensions(&self) -> Vec<(&str, &LevelStem)> {
        BUILTIN_ORDER
            .into_iter()
            .filter_map(|id| self.dimensions.get(id).map(|stem| (id, stem)))
            .chain(
                self.dimensions
                    .iter()
                    .filter(|(id, _)| !BUILTIN_ORDER.contains(&id.as_str()))
                    .map(|(id, stem)| (id.as_str(), stem)),
            )
            .collect()
    }
}

pub struct WorldPresets;

impl WorldPresets {
    pub const NORMAL: &'static str = "minecraft:normal";
    pub const FLAT: &'static str = "minecraft:flat";
    pub const FLAT_ALL_DIMENSIONS: &'static str = "minecraft:flat_all_dimensions";
    pub const LARGE_BIOMES: &'static str = "minecraft:large_biomes";
    pub const AMPLIFIED: &'static str = "minecraft:amplified";
    pub const SINGLE_BIOME_SURFACE: &'static str = "minecraft:single_biome_surface";
    pub const DEBUG: &'static str = "minecraft:debug_all_block_states";

    pub fn from_settings(preset: &WorldPreset) -> Option<&'static str> {
        Some(match preset.overworld()?.generator {
            ChunkGenerator::Flat { .. } => Self::FLAT,
            ChunkGenerator::Debug => Self::DEBUG,
            ChunkGenerator::Noise { .. } => Self::NORMAL,
        })
    }

    pub fn bootstrap() -> BTreeMap<&'static str, WorldPreset> {
        let stem = |id, generator| LevelStem {
            dimension_type: json!(id),
            generator,
        };
        let noise = |settings, biome_source| ChunkGenerator::Noise {
            settings: json!(settings),
            biome_source,
        };
        let multi = |preset| json!({"type":"minecraft:multi_noise","preset":preset});
        let nether = stem(NETHER, noise("minecraft:nether", multi("minecraft:nether")));
        let end = stem(
            END,
            noise("minecraft:end", json!({"type":"minecraft:the_end"})),
        );
        let make = |overworld| WorldPreset {
            dimensions: [
                (OVERWORLD.to_owned(), stem(OVERWORLD, overworld)),
                (NETHER.to_owned(), nether.clone()),
                (END.to_owned(), end.clone()),
            ]
            .into_iter()
            .collect(),
        };
        let flat =
            |biome, structures: Option<&[&str]>, layers: &[(u32, &str)]| ChunkGenerator::Flat {
                settings: FlatSettings::new(biome, structures, false, false, layers),
            };
        let all_flat = WorldPreset {
            dimensions: [
                (
                    OVERWORLD.to_owned(),
                    stem(
                        OVERWORLD,
                        flat("desert", None, &[(1, "bedrock"), (67, "sandstone")]),
                    ),
                ),
                (
                    NETHER.to_owned(),
                    stem(
                        NETHER,
                        flat("basalt_deltas", None, &[(1, "bedrock"), (3, "basalt")]),
                    ),
                ),
                (
                    END.to_owned(),
                    stem(
                        END,
                        flat("the_end", None, &[(1, "bedrock"), (3, "end_stone")]),
                    ),
                ),
            ]
            .into_iter()
            .collect(),
        };
        [
            (Self::NORMAL, make(noise(OVERWORLD, multi(OVERWORLD)))),
            (
                Self::LARGE_BIOMES,
                make(noise("minecraft:large_biomes", multi(OVERWORLD))),
            ),
            (
                Self::AMPLIFIED,
                make(noise("minecraft:amplified", multi(OVERWORLD))),
            ),
            (
                Self::SINGLE_BIOME_SURFACE,
                make(noise(
                    OVERWORLD,
                    json!({"type":"minecraft:fixed","biome":"minecraft:plains"}),
                )),
            ),
            (
                Self::FLAT,
                make(flat(
                    "plains",
                    Some(&["strongholds", "villages"]),
                    &[(1, "bedrock"), (2, "dirt"), (1, "grass_block")],
                )),
            ),
            (Self::FLAT_ALL_DIMENSIONS, all_flat),
            (Self::DEBUG, make(ChunkGenerator::Debug)),
        ]
        .into_iter()
        .collect()
    }

    pub fn create_normal_world_dimensions() -> WorldPreset {
        Self::bootstrap().remove(Self::NORMAL).unwrap()
    }
    pub fn get_normal_overworld() -> LevelStem {
        Self::create_normal_world_dimensions()
            .dimensions
            .remove(OVERWORLD)
            .unwrap()
    }
    pub fn create_test_world_dimensions() -> WorldPreset {
        Self::bootstrap().remove(Self::FLAT_ALL_DIMENSIONS).unwrap()
    }
}
