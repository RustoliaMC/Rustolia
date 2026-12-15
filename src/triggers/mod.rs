//! Canvas advancement criterion codecs, event matching and per-player listeners.
//!
//! Predicate views borrow the state owned by the triggering player's tick.
//! Advancement progress remains owned by the caller.

use crate::components::{ComponentValueCodec, predicates::HolderSet};
use serde_json::{Map, Value};
use std::io;

fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn object(value: &Value) -> io::Result<&Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected an object"))
}

fn list<T>(value: &Value, parse: impl Fn(&Value) -> io::Result<T>) -> io::Result<Vec<T>> {
    value
        .as_array()
        .ok_or_else(|| invalid("expected a list"))?
        .iter()
        .map(parse)
        .collect()
}

fn id(value: &Value) -> io::Result<String> {
    let raw = value
        .as_str()
        .ok_or_else(|| invalid("expected an identifier"))?;
    match HolderSet::from_json(value)? {
        HolderSet::Direct(mut entries) => Ok(entries.remove(0)),
        HolderSet::Tag(_) => Err(invalid(format!("expected an identifier, got {raw}"))),
    }
}

fn holders(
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

macro_rules! condition {
    ($name:ident { $($field:ident: $ty:ty = $parse:expr),* $(,)? }) => {
        #[derive(Clone, Debug)]
        pub struct $name {
            pub player: Option<crate::triggers::loot::LootCondition>,
            $(pub $field: $ty,)*
        }

        impl crate::triggers::registry::CriterionTrigger for $name {
            fn from_json(
                value: &serde_json::Value,
                codecs: &impl crate::components::ComponentValueCodec,
            ) -> std::io::Result<Self> {
                let fields = crate::triggers::simple::Fields::new(value, codecs)?;
                Ok(Self {
                    player: fields.loot("player")?,
                    $($field: ($parse)(&fields, stringify!($field))?,)*
                })
            }

            fn player(&self) -> Option<&crate::triggers::loot::LootCondition> {
                self.player.as_ref()
            }
        }
    };
}

pub mod combat;
pub mod entities;
pub mod items;
pub mod loot;
pub mod registry;
pub mod simple;
pub mod world;

pub use registry::{CriteriaTriggers, Criterion, CriterionTrigger, TriggerEvent, TriggerId};
pub use simple::{ListenerKey, SimpleCriterionTrigger, TriggerContext};
