//! Registry dispatch for the built-in world carver codecs.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldCarverType {
    #[serde(rename = "minecraft:cave", alias = "cave")]
    Cave,
    #[serde(rename = "minecraft:canyon", alias = "canyon")]
    Canyon,
}

pub struct WorldCarverTypes;

impl WorldCarverTypes {
    pub const CAVE: &'static str = "minecraft:cave";
    pub const CANYON: &'static str = "minecraft:canyon";

    pub fn bootstrap() -> [(&'static str, WorldCarverType); 2] {
        [
            (Self::CAVE, WorldCarverType::Cave),
            (Self::CANYON, WorldCarverType::Canyon),
        ]
    }

    pub fn lookup(id: &str) -> Option<WorldCarverType> {
        match id {
            "cave" | Self::CAVE => Some(WorldCarverType::Cave),
            "canyon" | Self::CANYON => Some(WorldCarverType::Canyon),
            _ => None,
        }
    }
}

use crate::value_providers::{FloatProvider, FloatProviders, IntProvider, IntProviders};
use crate::worldgen_placement::HeightProvider;
use serde_json::Value;
use std::io;

#[derive(Debug, Clone, PartialEq)]
pub enum WorldCarverConfig {
    Cave(CaveConfig),
    Canyon(CanyonConfig),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaveConfig {
    pub probability: f32,
    pub y: HeightProvider,
    pub count: IntProvider,
    pub thickness: FloatProvider,
    pub weird_thickness_bias: bool,
    pub room_vertical_radius_multiplier: FloatProvider,
    pub horizontal_radius_multiplier: FloatProvider,
    pub vertical_radius_multiplier: FloatProvider,
    pub start_vertical_radius_multiplier: FloatProvider,
    pub floor_level: FloatProvider,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CanyonConfig {
    pub probability: f32,
    pub y: HeightProvider,
    pub vertical_rotation: FloatProvider,
    pub shape: CanyonShape,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CanyonShape {
    pub distance_factor: FloatProvider,
    pub thickness: FloatProvider,
    pub width_smoothness: i32,
    pub horizontal_radius_factor: FloatProvider,
    pub vertical_radius_default_factor: f32,
    pub vertical_radius_center_factor: f32,
    pub y_scale: FloatProvider,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn field<'a>(value: &'a Value, name: &str) -> io::Result<&'a Value> {
    value
        .get(name)
        .ok_or_else(|| invalid(format!("missing carver field {name}")))
}

fn number(value: &Value, name: &str) -> io::Result<f32> {
    field(value, name)?
        .as_f64()
        .map(|v| v as f32)
        .filter(|v| v.is_finite())
        .ok_or_else(|| invalid(format!("invalid carver number {name}")))
}

impl WorldCarverTypes {
    pub fn decode(value: &Value) -> io::Result<WorldCarverConfig> {
        let kind = field(value, "type")?
            .as_str()
            .and_then(Self::lookup)
            .ok_or_else(|| invalid("unknown carver type"))?;
        let probability = number(value, "probability")?;
        if !(0.0..=1.0).contains(&probability) {
            return Err(invalid("invalid carver probability"));
        }
        let y = HeightProvider::from_json(field(value, "y")?)?;
        let float = |object, name| FloatProviders::from_json(field(object, name)?);
        match kind {
            WorldCarverType::Cave => Ok(WorldCarverConfig::Cave(CaveConfig {
                probability,
                y,
                count: IntProviders::from_json_non_negative(field(value, "count")?)?,
                thickness: FloatProviders::from_json_min(field(value, "thickness")?, 0.)?,
                weird_thickness_bias: value.get("weird_thickness_bias").map_or(Ok(false), |v| {
                    v.as_bool()
                        .ok_or_else(|| invalid("invalid weird_thickness_bias"))
                })?,
                room_vertical_radius_multiplier: float(value, "room_vertical_radius_multiplier")?,
                horizontal_radius_multiplier: float(value, "horizontal_radius_multiplier")?,
                vertical_radius_multiplier: float(value, "vertical_radius_multiplier")?,
                start_vertical_radius_multiplier: match value
                    .get("start_vertical_radius_multiplier")
                {
                    Some(v) => FloatProviders::from_json(v)?,
                    None => FloatProviders::from_json(&Value::from(1.0))?,
                },
                floor_level: FloatProviders::from_json_in_range(
                    field(value, "floor_level")?,
                    -1.,
                    1.,
                )?,
            })),
            WorldCarverType::Canyon => {
                let shape = field(value, "shape")?;
                let width_smoothness = field(shape, "width_smoothness")?
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .filter(|&v| v > 0)
                    .ok_or_else(|| invalid("invalid canyon width_smoothness"))?;
                Ok(WorldCarverConfig::Canyon(CanyonConfig {
                    probability,
                    y,
                    vertical_rotation: float(value, "vertical_rotation")?,
                    shape: CanyonShape {
                        distance_factor: float(shape, "distance_factor")?,
                        thickness: float(shape, "thickness")?,
                        width_smoothness,
                        horizontal_radius_factor: float(shape, "horizontal_radius_factor")?,
                        vertical_radius_default_factor: number(
                            shape,
                            "vertical_radius_default_factor",
                        )?,
                        vertical_radius_center_factor: number(
                            shape,
                            "vertical_radius_center_factor",
                        )?,
                        y_scale: float(shape, "y_scale")?,
                    },
                }))
            }
        }
    }
}

impl WorldCarverConfig {
    pub fn to_json(&self) -> Value {
        use serde_json::json;
        match self {
            Self::Cave(config) => {
                let mut value = json!({
                    "type":WorldCarverTypes::CAVE,
                    "probability":config.probability,
                    "y":config.y.to_json(),
                    "count":IntProviders::to_json(&config.count),
                    "thickness":FloatProviders::to_json(config.thickness),
                    "room_vertical_radius_multiplier":FloatProviders::to_json(config.room_vertical_radius_multiplier),
                    "horizontal_radius_multiplier":FloatProviders::to_json(config.horizontal_radius_multiplier),
                    "vertical_radius_multiplier":FloatProviders::to_json(config.vertical_radius_multiplier),
                    "floor_level":FloatProviders::to_json(config.floor_level),
                });
                if config.weird_thickness_bias {
                    value["weird_thickness_bias"] = Value::Bool(true);
                }
                let start = FloatProviders::to_json(config.start_vertical_radius_multiplier);
                if start.as_f64() != Some(1.) {
                    value["start_vertical_radius_multiplier"] = start;
                }
                value
            }
            Self::Canyon(config) => {
                let s = &config.shape;
                json!({
                    "type":WorldCarverTypes::CANYON,
                    "probability":config.probability,
                    "y":config.y.to_json(),
                    "vertical_rotation":FloatProviders::to_json(config.vertical_rotation),
                    "shape":{
                        "distance_factor":FloatProviders::to_json(s.distance_factor),
                        "thickness":FloatProviders::to_json(s.thickness),
                        "width_smoothness":s.width_smoothness,
                        "horizontal_radius_factor":FloatProviders::to_json(s.horizontal_radius_factor),
                        "vertical_radius_default_factor":s.vertical_radius_default_factor,
                        "vertical_radius_center_factor":s.vertical_radius_center_factor,
                        "y_scale":FloatProviders::to_json(s.y_scale),
                    },
                })
            }
        }
    }
}
