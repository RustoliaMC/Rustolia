use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use serde_json::Value;
use std::{fmt, io, str::FromStr};

use crate::{
    nbt::Tag,
    phys::{BlockPos, Direction, Vec3},
};

use super::EnvironmentHolder;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TestId(String);

impl TestId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for TestId {
    type Err = io::Error;
    fn from_str(value: &str) -> io::Result<Self> {
        crate::command_args::resources::normalize_identifier(value)
            .map(Self)
            .ok_or_else(|| invalid(format!("Invalid identifier {value}")))
    }
}

impl Serialize for TestId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for TestId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}

pub(crate) fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    #[default]
    None,
    #[serde(rename = "clockwise_90")]
    Clockwise90,
    #[serde(rename = "180")]
    Clockwise180,
    #[serde(rename = "counterclockwise_90")]
    Counterclockwise90,
}

impl Rotation {
    pub const ALL: [Self; 4] = [
        Self::None,
        Self::Clockwise90,
        Self::Clockwise180,
        Self::Counterclockwise90,
    ];

    pub fn compose(self, other: Self) -> Self {
        Self::ALL[(self as usize + other as usize) % 4]
    }

    pub fn block(self, [x, y, z]: BlockPos) -> BlockPos {
        match self {
            Self::None => [x, y, z],
            Self::Clockwise90 => [z.wrapping_neg(), y, x],
            Self::Clockwise180 => [x.wrapping_neg(), y, z.wrapping_neg()],
            Self::Counterclockwise90 => [z, y, x.wrapping_neg()],
        }
    }

    pub fn vector(self, v: Vec3, pivot: Vec3) -> Vec3 {
        let Vec3 { x, y, z } = v - pivot;
        let rotated = match self {
            Self::None => return v,
            Self::Clockwise90 => Vec3::new(1.0 - z, y, x),
            Self::Clockwise180 => Vec3::new(1.0 - x, y, 1.0 - z),
            Self::Counterclockwise90 => Vec3::new(z, y, 1.0 - x),
        };
        pivot + rotated
    }

    pub fn direction(self, direction: Direction) -> Direction {
        let step = self.block(direction.step());
        Direction::ALL
            .into_iter()
            .find(|direction| direction.step() == step)
            .unwrap()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestData<E = EnvironmentHolder> {
    pub environment: E,
    #[serde(default = "overworld", skip_serializing_if = "is_overworld")]
    pub dimension: TestId,
    pub structure: TestId,
    #[serde(deserialize_with = "positive")]
    pub max_ticks: i32,
    #[serde(
        default,
        deserialize_with = "nonnegative",
        skip_serializing_if = "is_zero"
    )]
    pub setup_ticks: i32,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "is_none_rotation")]
    pub rotation: Rotation,
    #[serde(default, skip_serializing_if = "is_false")]
    pub manual_only: bool,
    #[serde(
        default = "one",
        deserialize_with = "positive",
        skip_serializing_if = "is_one"
    )]
    pub max_attempts: i32,
    #[serde(
        default = "one",
        deserialize_with = "positive",
        skip_serializing_if = "is_one"
    )]
    pub required_successes: i32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub sky_access: bool,
    #[serde(default, deserialize_with = "padding", skip_serializing_if = "is_zero")]
    pub padding: i32,
}

fn overworld() -> TestId {
    TestId("minecraft:overworld".into())
}
fn is_overworld(id: &TestId) -> bool {
    id.as_str() == "minecraft:overworld"
}
fn one() -> i32 {
    1
}
fn yes() -> bool {
    true
}
fn is_zero(n: &i32) -> bool {
    *n == 0
}
fn is_one(n: &i32) -> bool {
    *n == 1
}
fn is_true(b: &bool) -> bool {
    *b
}
fn is_false(b: &bool) -> bool {
    !b
}
fn is_none_rotation(r: &Rotation) -> bool {
    *r == Rotation::None
}

fn int_in<'de, D: Deserializer<'de>>(d: D, min: i32, max: i32) -> Result<i32, D::Error> {
    let n = i32::deserialize(d)?;
    if (min..=max).contains(&n) {
        Ok(n)
    } else {
        Err(D::Error::custom(format!("{n} outside {min}..={max}")))
    }
}
fn positive<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    int_in(d, 1, i32::MAX)
}
pub(crate) fn nonnegative<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    int_in(d, 0, i32::MAX)
}
fn padding<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    int_in(d, 0, 128)
}

impl<E> TestData<E> {
    pub fn new(
        environment: E,
        structure: TestId,
        max_ticks: i32,
        setup_ticks: i32,
        required: bool,
    ) -> Self {
        Self {
            environment,
            structure,
            max_ticks,
            setup_ticks,
            required,
            dimension: overworld(),
            rotation: Rotation::None,
            manual_only: false,
            max_attempts: 1,
            required_successes: 1,
            sky_access: false,
            padding: 0,
        }
    }

    pub fn map<T>(self, mapper: impl FnOnce(E) -> T) -> TestData<T> {
        TestData {
            environment: mapper(self.environment),
            dimension: self.dimension,
            structure: self.structure,
            max_ticks: self.max_ticks,
            setup_ticks: self.setup_ticks,
            required: self.required,
            rotation: self.rotation,
            manual_only: self.manual_only,
            max_attempts: self.max_attempts,
            required_successes: self.required_successes,
            sky_access: self.sky_access,
            padding: self.padding,
        }
    }
}

macro_rules! map_codec {
    ($type:ty) => {
        impl $type {
            pub fn from_json(value: serde_json::Value) -> std::io::Result<Self> {
                serde_json::from_value(value).map_err(super::data::invalid)
            }

            pub fn to_json(&self) -> std::io::Result<serde_json::Value> {
                let value = serde_json::to_value(self).map_err(super::data::invalid)?;
                Self::from_json(value.clone())?;
                Ok(value)
            }

            pub fn from_nbt(value: &crate::nbt::Compound) -> std::io::Result<Self> {
                Self::from_json(super::data::nbt_to_json(&crate::nbt::Tag::Compound(
                    value.clone(),
                ))?)
            }

            pub fn to_nbt(&self) -> std::io::Result<crate::nbt::Compound> {
                match super::data::json_to_nbt(self.to_json()?)? {
                    crate::nbt::Tag::Compound(value) => Ok(value),
                    _ => Err(super::data::invalid("Expected a compound")),
                }
            }
        }
    };
}
pub(crate) use map_codec;
map_codec!(TestData);

pub(crate) fn json_to_nbt(value: Value) -> io::Result<Tag> {
    Ok(match value {
        Value::Bool(b) => Tag::Byte(i8::from(b)),
        Value::Number(number) => Tag::Int(
            number
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| invalid("Expected an NBT int"))?,
        ),
        Value::String(s) => Tag::String(s.into()),
        Value::Array(values) => Tag::List(
            values
                .into_iter()
                .map(json_to_nbt)
                .collect::<io::Result<_>>()?,
        ),
        Value::Object(fields) => Tag::Compound(
            fields
                .into_iter()
                .map(|(key, value)| Ok((key, json_to_nbt(value)?)))
                .collect::<io::Result<_>>()?,
        ),
        Value::Null => return Err(invalid("NBT has no null value")),
    })
}

pub(crate) fn nbt_to_json(tag: &Tag) -> io::Result<Value> {
    convert_nbt(tag, false, false)
}

fn convert_nbt(tag: &Tag, boolean: bool, rules: bool) -> io::Result<Value> {
    Ok(match tag {
        Tag::Byte(n) if boolean => Value::Bool(*n != 0),
        Tag::Byte(n) => Value::from(*n),
        Tag::Short(n) if boolean => Value::Bool(*n != 0),
        Tag::Int(n) if boolean => Value::Bool(*n != 0),
        Tag::Long(n) if boolean => Value::Bool(*n != 0),
        Tag::Float(n) if boolean => Value::Bool(f32::from_bits(*n) != 0.0),
        Tag::Double(n) if boolean => Value::Bool(f64::from_bits(*n) != 0.0),
        Tag::Short(n) => Value::from(*n),
        Tag::Int(n) => Value::from(*n),
        Tag::Long(n) => Value::from(*n as i32),
        Tag::Float(n) => Value::from(f32::from_bits(*n) as i32),
        Tag::Double(n) => Value::from(f64::from_bits(*n) as i32),
        Tag::String(s) => Value::String(s.to_string_lossy()),
        Tag::List(tags) => Value::Array(tags.iter().map(nbt_to_json).collect::<io::Result<_>>()?),
        Tag::Compound(compound) => Value::Object(
            compound
                .iter()
                .map(|(key, tag)| {
                    let key = key.to_string_lossy();
                    let boolean = matches!(key.as_str(), "required" | "manual_only" | "sky_access")
                        || (rules && super::GameRuleOverrides::is_boolean(&key));
                    let child = convert_nbt(tag, boolean, key == "rules")?;
                    Ok((key, child))
                })
                .collect::<io::Result<_>>()?,
        ),
        _ => return Err(invalid("Unexpected game test NBT tag")),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryOptions {
    pub number_of_tries: i32,
    pub halt_on_failure: bool,
}

impl Default for RetryOptions {
    fn default() -> Self {
        Self::NO_RETRIES
    }
}

impl RetryOptions {
    pub const NO_RETRIES: Self = Self {
        number_of_tries: 1,
        halt_on_failure: true,
    };

    pub fn unlimited_tries(self) -> bool {
        self.number_of_tries < 1
    }
    pub fn has_retries(self) -> bool {
        self.number_of_tries != 1
    }

    pub fn has_tries_left(self, attempts: i32, successes: i32) -> bool {
        (self.unlimited_tries() || attempts < self.number_of_tries)
            && (attempts == successes || !self.halt_on_failure)
    }
}
