//! Registry presets for the flat level generator.
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlatLevelGeneratorPreset {
    #[serde(rename = "display", deserialize_with = "super::deserialize_identifier")]
    pub display_item: String,
    pub settings: FlatSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlatLayer {
    pub height: u32,
    #[serde(deserialize_with = "super::deserialize_identifier")]
    pub block: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlatSettings {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_structures"
    )]
    pub structure_overrides: Option<Value>,
    #[serde(deserialize_with = "layers")]
    pub layers: Vec<FlatLayer>,
    #[serde(default)]
    pub lakes: bool,
    #[serde(default)]
    pub features: bool,
    #[serde(default = "plains", deserialize_with = "lenient_biome")]
    pub biome: Value,
}

fn plains() -> Value {
    json!("minecraft:plains")
}
fn lenient_biome<'de, D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(id) if super::valid_identifier(&id) => Value::String(super::identifier(&id)),
        value @ Value::Object(_) => value,
        _ => plains(),
    })
}
fn lenient_structures<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    let value = Value::deserialize(d)?;
    let normalize = |id: &str| {
        let (tag, key) = id.strip_prefix('#').map_or(("", id), |key| ("#", key));
        super::valid_identifier(key)
            .then(|| Value::String(format!("{tag}{}", super::identifier(key))))
    };
    Ok(match value {
        Value::String(id) => normalize(&id),
        Value::Array(ids) => ids
            .iter()
            .map(|id| normalize(id.as_str()?))
            .collect::<Option<Vec<_>>>()
            .map(Value::Array),
        _ => None,
    })
}
fn layers<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<FlatLayer>, D::Error> {
    let layers = Vec::<FlatLayer>::deserialize(d)?;
    if layers
        .iter()
        .map(|layer| u64::from(layer.height))
        .sum::<u64>()
        > 4064
    {
        return Err(serde::de::Error::custom(
            "flat layers exceed maximum generation height",
        ));
    }
    Ok(layers)
}

impl FlatSettings {
    pub(crate) fn new(
        biome: &str,
        structures: Option<&[&str]>,
        features: bool,
        lakes: bool,
        layers: &[(u32, &str)],
    ) -> Self {
        Self {
            biome: json!(super::identifier(biome)),
            structure_overrides: structures.map(|ids| match ids {
                [id] => json!(super::identifier(id)),
                _ => json!(
                    ids.iter()
                        .map(|id| super::identifier(id))
                        .collect::<Vec<_>>()
                ),
            }),
            features,
            lakes,
            layers: layers
                .iter()
                .map(|(height, block)| FlatLayer {
                    height: *height,
                    block: super::identifier(block),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FlatPresetHolder {
    Reference(#[serde(deserialize_with = "super::deserialize_identifier")] String),
    Inline(FlatLevelGeneratorPreset),
}

pub struct FlatLevelGeneratorPresets;

impl FlatLevelGeneratorPresets {
    pub const CLASSIC_FLAT: &'static str = "minecraft:classic_flat";
    pub const TUNNELERS_DREAM: &'static str = "minecraft:tunnelers_dream";
    pub const WATER_WORLD: &'static str = "minecraft:water_world";
    pub const OVERWORLD: &'static str = "minecraft:overworld";
    pub const SNOWY_KINGDOM: &'static str = "minecraft:snowy_kingdom";
    pub const BOTTOMLESS_PIT: &'static str = "minecraft:bottomless_pit";
    pub const DESERT: &'static str = "minecraft:desert";
    pub const REDSTONE_READY: &'static str = "minecraft:redstone_ready";
    pub const TEST_WORLD: &'static str = "minecraft:test_world";
    pub const THE_VOID: &'static str = "minecraft:the_void";

    pub fn bootstrap() -> BTreeMap<&'static str, FlatLevelGeneratorPreset> {
        let mut presets = BTreeMap::new();
        let mut register = |key,
                            display,
                            biome,
                            structures: &[&str],
                            features,
                            lakes,
                            layers: &[(u32, &str)]| {
            presets.insert(
                key,
                FlatLevelGeneratorPreset {
                    display_item: super::identifier(display),
                    settings: FlatSettings::new(biome, Some(structures), features, lakes, layers),
                },
            );
        };
        register(
            Self::CLASSIC_FLAT,
            "grass_block",
            "plains",
            &["villages"],
            false,
            false,
            &[(1, "bedrock"), (2, "dirt"), (1, "grass_block")],
        );
        register(
            Self::TUNNELERS_DREAM,
            "stone",
            "windswept_hills",
            &["mineshafts", "strongholds"],
            true,
            false,
            &[
                (1, "bedrock"),
                (230, "stone"),
                (5, "dirt"),
                (1, "grass_block"),
            ],
        );
        register(
            Self::WATER_WORLD,
            "water_bucket",
            "deep_ocean",
            &["ocean_ruins", "shipwrecks", "ocean_monuments"],
            false,
            false,
            &[
                (1, "bedrock"),
                (64, "deepslate"),
                (5, "stone"),
                (5, "dirt"),
                (5, "gravel"),
                (90, "water"),
            ],
        );
        register(
            Self::OVERWORLD,
            "short_grass",
            "plains",
            &[
                "villages",
                "mineshafts",
                "pillager_outposts",
                "ruined_portals",
                "strongholds",
            ],
            true,
            true,
            &[
                (1, "bedrock"),
                (59, "stone"),
                (3, "dirt"),
                (1, "grass_block"),
            ],
        );
        register(
            Self::SNOWY_KINGDOM,
            "snow",
            "snowy_plains",
            &["villages", "igloos"],
            false,
            false,
            &[
                (1, "bedrock"),
                (59, "stone"),
                (3, "dirt"),
                (1, "grass_block"),
                (1, "snow"),
            ],
        );
        register(
            Self::BOTTOMLESS_PIT,
            "feather",
            "plains",
            &["villages"],
            false,
            false,
            &[(2, "cobblestone"), (3, "dirt"), (1, "grass_block")],
        );
        register(
            Self::DESERT,
            "sand",
            "desert",
            &["villages", "desert_pyramids", "mineshafts", "strongholds"],
            true,
            false,
            &[(1, "bedrock"), (3, "stone"), (52, "sandstone"), (8, "sand")],
        );
        register(
            Self::REDSTONE_READY,
            "redstone",
            "desert",
            &[],
            false,
            false,
            &[(1, "bedrock"), (3, "stone"), (116, "sandstone")],
        );
        register(
            Self::THE_VOID,
            "barrier",
            "the_void",
            &[],
            true,
            false,
            &[(1, "air")],
        );
        presets
    }
}
