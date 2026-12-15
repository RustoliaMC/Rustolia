use super::codec::{decode, invalid, java_pow, kind, required};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Debug, PartialEq)]
pub enum LevelBasedValue {
    Constant(f32),
    Linear {
        base: f32,
        per_level_above_first: f32,
    },
    Clamped {
        value: Box<Self>,
        min: f32,
        max: f32,
    },
    Fraction {
        numerator: Box<Self>,
        denominator: Box<Self>,
    },
    Exponent {
        base: Box<Self>,
        power: Box<Self>,
    },
    LevelsSquared {
        added: f32,
    },
    Lookup {
        values: Vec<f32>,
        fallback: Box<Self>,
    },
}

impl LevelBasedValue {
    pub const TYPE_IDS: &'static [&'static str] = &[
        "minecraft:clamped",
        "minecraft:fraction",
        "minecraft:levels_squared",
        "minecraft:linear",
        "minecraft:exponent",
        "minecraft:lookup",
    ];

    pub fn from_json(value: &Value) -> io::Result<Self> {
        if value.is_number() {
            return decode(value).map(Self::Constant);
        }
        let field = |name| required(value, name);
        let number = |name| decode::<f32>(field(name)?);
        let nested = |name| Self::from_json(field(name)?).map(Box::new);
        Ok(match kind(value)?.as_str() {
            "minecraft:linear" => Self::Linear {
                base: number("base")?,
                per_level_above_first: number("per_level_above_first")?,
            },
            "minecraft:clamped" => {
                let min = number("min")?;
                let max = number("max")?;
                if max <= min {
                    return Err(invalid("max must be larger than min"));
                }
                Self::Clamped {
                    value: nested("value")?,
                    min,
                    max,
                }
            }
            "minecraft:fraction" => Self::Fraction {
                numerator: nested("numerator")?,
                denominator: nested("denominator")?,
            },
            "minecraft:exponent" => Self::Exponent {
                base: nested("base")?,
                power: nested("power")?,
            },
            "minecraft:levels_squared" => Self::LevelsSquared {
                added: number("added")?,
            },
            "minecraft:lookup" => Self::Lookup {
                values: decode(field("values")?)?,
                fallback: nested("fallback")?,
            },
            id => return Err(invalid(format!("unknown level-based value type {id}"))),
        })
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Constant(value) => json!(value),
            Self::Linear {
                base,
                per_level_above_first,
            } => {
                json!({"type": "minecraft:linear", "base": base, "per_level_above_first": per_level_above_first})
            }
            Self::Clamped { value, min, max } => {
                json!({"type": "minecraft:clamped", "value": value.to_json(), "min": min, "max": max})
            }
            Self::Fraction {
                numerator,
                denominator,
            } => {
                json!({"type": "minecraft:fraction", "numerator": numerator.to_json(), "denominator": denominator.to_json()})
            }
            Self::Exponent { base, power } => {
                json!({"type": "minecraft:exponent", "base": base.to_json(), "power": power.to_json()})
            }
            Self::LevelsSquared { added } => {
                json!({"type": "minecraft:levels_squared", "added": added})
            }
            Self::Lookup { values, fallback } => {
                json!({"type": "minecraft:lookup", "values": values, "fallback": fallback.to_json()})
            }
        }
    }

    pub fn calculate(&self, level: i32) -> f32 {
        match self {
            Self::Constant(value) => *value,
            Self::Linear {
                base,
                per_level_above_first,
            } => base + per_level_above_first * level.wrapping_sub(1) as f32,
            Self::Clamped { value, min, max } => value.calculate(level).clamp(*min, *max),
            Self::Fraction {
                numerator,
                denominator,
            } => {
                let denominator = denominator.calculate(level);
                if denominator == 0.0 {
                    0.0
                } else {
                    numerator.calculate(level) / denominator
                }
            }
            Self::Exponent { base, power } => {
                java_pow(base.calculate(level), power.calculate(level)) as f32
            }
            Self::LevelsSquared { added } => level.wrapping_mul(level) as f32 + added,
            Self::Lookup { values, fallback } => {
                if level >= 1 && (level as usize) <= values.len() {
                    values[(level - 1) as usize]
                } else {
                    fallback.calculate(level)
                }
            }
        }
    }
}

impl Serialize for LevelBasedValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for LevelBasedValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_json(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}
