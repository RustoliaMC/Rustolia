//! Advancement predicates evaluated against server-owned world and entity views.

pub mod bounds;
pub mod collection;
pub mod damage;
pub mod entity;
pub mod item;
pub mod values;
pub mod world;

pub use bounds::{Doubles, FloatDegrees, Ints, MinMaxBounds};
pub use collection::{CollectionContentsPredicate, CollectionCountsPredicate, CollectionPredicate};
pub use damage::{DamagePredicate, DamageSourcePredicate};
pub use entity::EntityPredicate;
pub use item::{
    DataComponentMatchers, ItemPredicate, SingleComponentItemPredicate, SlotsPredicate,
};
pub use values::{
    DistancePredicate, EnchantmentPredicate, FoodPredicate, GameTypePredicate, InputPredicate,
    MobEffectsPredicate, NbtPredicate, TagPredicate,
};
pub use world::{
    BlockPredicate, FluidPredicate, LightPredicate, LocationPredicate, StatePropertiesPredicate,
};

use crate::components::{ComponentValueCodec, predicates::HolderSet};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::io;

type Fields = Map<String, Value>;

fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn decode<T: DeserializeOwned>(value: &Value) -> io::Result<T> {
    T::deserialize(value).map_err(invalid)
}

fn object(value: &Value) -> io::Result<&Fields> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected an object"))
}

fn array(value: &Value) -> io::Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("expected a list"))
}

fn string(value: &Value) -> io::Result<&str> {
    value.as_str().ok_or_else(|| invalid("expected a string"))
}

fn optional<T>(
    fields: &Fields,
    name: &str,
    parse: impl FnOnce(&Value) -> io::Result<T>,
) -> io::Result<Option<T>> {
    fields
        .get(name)
        .filter(|value| !value.is_null())
        .map(parse)
        .transpose()
}

fn required<'a>(fields: &'a Fields, name: &str) -> io::Result<&'a Value> {
    fields
        .get(name)
        .ok_or_else(|| invalid(format!("missing field {name}")))
}

fn identifier(value: &str) -> io::Result<String> {
    // HolderSet accepts both identifiers and tag references. This field
    // requires a single identifier.
    match HolderSet::from_json(&Value::String(value.to_owned()))? {
        HolderSet::Direct(mut entries) => Ok(entries.remove(0)),
        HolderSet::Tag(_) => Err(invalid("expected an identifier")),
    }
}

fn identifiers<T>(
    value: &Value,
    mut parse: impl FnMut(&str, &Value) -> io::Result<T>,
) -> io::Result<MapEntries<T>> {
    let mut entries = MapEntries::new();
    for (raw, value) in object(value)? {
        let id = identifier(raw)?;
        let value = parse(&id, value)?;
        if entries.insert(id.clone(), value).is_some() {
            return Err(invalid(format!("duplicate identifier {id}")));
        }
    }
    Ok(entries)
}

type MapEntries<T> = std::collections::BTreeMap<String, T>;

fn holder_set(
    value: &Value,
    registry: &str,
    codecs: &impl ComponentValueCodec,
) -> io::Result<HolderSet> {
    let set = HolderSet::from_json(value)?;
    match &set {
        HolderSet::Direct(ids) => {
            for id in ids {
                codecs.validate_holder(registry, id, false)?;
            }
        }
        HolderSet::Tag(id) => codecs.validate_holder(registry, id, true)?,
    }
    Ok(set)
}
