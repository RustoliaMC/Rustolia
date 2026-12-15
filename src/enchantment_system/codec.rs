use crate::components::{
    ComponentValueCodec,
    predicates::{BoundNumber, HolderSet, PredicateContext},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;
use std::io;

pub(super) fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

pub(super) fn decode<T: DeserializeOwned>(value: &Value) -> io::Result<T> {
    serde_json::from_value(value.clone()).map_err(invalid)
}

pub(super) fn integer(value: &Value) -> io::Result<i32> {
    i32::decode_bound(value)
}

pub(super) fn deserialize_int<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    integer(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

pub(super) fn object(value: &Value) -> io::Result<&serde_json::Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected an object"))
}

pub(super) fn required<'a>(value: &'a Value, field: &str) -> io::Result<&'a Value> {
    object(value)?
        .get(field)
        .ok_or_else(|| invalid(format!("missing {field}")))
}

pub(super) fn identifier(value: &str) -> io::Result<String> {
    let HolderSet::Direct(mut ids) = HolderSet::from_json(&Value::String(value.to_owned()))? else {
        return Err(invalid("expected an identifier"));
    };
    Ok(ids.remove(0))
}

pub(super) fn id(value: &Value) -> io::Result<String> {
    identifier(
        value
            .as_str()
            .ok_or_else(|| invalid("expected an identifier"))?,
    )
}

pub(super) fn kind(value: &Value) -> io::Result<String> {
    id(required(value, "type")?)
}

pub(super) fn holder_json(set: &HolderSet) -> Value {
    match set {
        HolderSet::Direct(ids) if ids.len() == 1 => Value::String(ids[0].clone()),
        HolderSet::Direct(ids) => Value::Array(ids.iter().cloned().map(Value::String).collect()),
        HolderSet::Tag(tag) => Value::String(format!("#{tag}")),
    }
}

pub(super) fn validate_set(
    set: &HolderSet,
    registry: &str,
    codecs: &impl ComponentValueCodec,
) -> io::Result<()> {
    match set {
        HolderSet::Direct(ids) => {
            for id in ids {
                codecs.validate_holder(registry, id, false)?;
            }
            Ok(())
        }
        HolderSet::Tag(tag) => codecs.validate_holder(registry, tag, true),
    }
}

pub(super) fn members(set: &HolderSet, registry: &str, tags: &impl HolderLookup) -> Vec<String> {
    match set {
        HolderSet::Direct(ids) => ids.clone(),
        HolderSet::Tag(tag) => tags.members(registry, tag),
    }
}

/// Registry tags in their datapack order.
pub trait HolderLookup: PredicateContext {
    fn members(&self, registry: &str, tag: &str) -> Vec<String>;
}

impl HolderLookup for crate::components::predicates::RegistryContext<'_> {
    fn members(&self, registry: &str, tag: &str) -> Vec<String> {
        self.registry
            .tag_ids(registry, tag)
            .ok()
            .flatten()
            .into_iter()
            .flatten()
            .filter_map(|id| self.registry.name(registry, id).map(str::to_owned))
            .collect()
    }
}

impl HolderLookup for crate::components::predicates::EmptyContext {
    fn members(&self, _: &str, _: &str) -> Vec<String> {
        Vec::new()
    }
}

pub(super) mod holders {
    use super::*;

    pub fn serialize<S: Serializer>(set: &HolderSet, serializer: S) -> Result<S::Ok, S::Error> {
        holder_json(set).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<HolderSet, D::Error> {
        HolderSet::from_json(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

pub(super) fn deserialize_id<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    id(&Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

pub(super) fn java_round(value: f32) -> i32 {
    let floor = value.floor();
    (floor + if value - floor >= 0.5 { 1.0 } else { 0.0 }) as i32
}

pub(super) fn java_pow(base: f32, exponent: f32) -> f64 {
    if exponent.is_nan() || base.abs() == 1.0 && exponent.is_infinite() {
        return f64::NAN;
    }
    f64::from(base).powf(f64::from(exponent))
}

macro_rules! dispatch {
    ($(#[$meta:meta])* pub enum $name:ident { $($variant:ident($ty:ty) => $id:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, serde::Serialize)]
        #[serde(tag = "type")]
        pub enum $name {
            $(#[serde(rename = $id)] $variant($ty)),+
        }

        impl $name {
            pub const TYPE_IDS: &'static [&'static str] = &[$($id),+];

            pub fn from_json(value: &serde_json::Value) -> std::io::Result<Self> {
                match $crate::enchantment_system::codec::kind(value)?.as_str() {
                    $($id => $crate::enchantment_system::codec::decode(value).map(Self::$variant),)+
                    id => Err($crate::enchantment_system::codec::invalid(format!("unknown {} type {id}", stringify!($name)))),
                }
            }

            pub fn to_json(&self) -> serde_json::Value {
                serde_json::to_value(self).expect("serializable enchantment codec")
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = <serde_json::Value as serde::Deserialize>::deserialize(deserializer)?;
                Self::from_json(&value).map_err(serde::de::Error::custom)
            }
        }
    };
}

pub(super) use dispatch;
