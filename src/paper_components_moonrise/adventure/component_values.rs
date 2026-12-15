//! Adventure's native data-component value provider.

use super::{AdventureError, BinaryTagHolder, Key, tag_as_json};
use crate::{
    components::{ComponentValueCodec, DataComponentPatch, PatchEntry},
    nbt::Tag,
};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum AdventureDataValue {
    Removed,
    Json(Value),
    Binary(BinaryTagHolder),
}

pub struct DataComponentValueConverter;

impl DataComponentValueConverter {
    pub const ID: &'static str = "adventure:platform/paper";

    pub fn from_native(
        patch: &DataComponentPatch,
        codec: &impl ComponentValueCodec,
    ) -> Result<BTreeMap<Key, AdventureDataValue>, AdventureError> {
        let mut result = BTreeMap::new();
        for (key, entry) in patch.iter() {
            let ty = codec
                .component_type(key)
                .ok_or_else(|| AdventureError(format!("unknown component {key}")))?;
            if !ty.persistent {
                continue;
            }
            let value = match entry {
                PatchEntry::Set(value) => AdventureDataValue::Binary(BinaryTagHolder::from_tag(
                    &codec.encode_persistent(key, value)?,
                )?),
                PatchEntry::Remove(_) => AdventureDataValue::Removed,
            };
            let key = Key::parse(key).map_err(|error| AdventureError(error.to_string()))?;
            result.insert(key, value);
        }
        Ok(result)
    }

    pub fn to_native(
        values: &BTreeMap<Key, AdventureDataValue>,
        codec: &impl ComponentValueCodec,
    ) -> Result<DataComponentPatch, AdventureError> {
        let mut result = DataComponentPatch::default();
        for (key, value) in values {
            let key = key.as_str();
            if codec.component_type(key).is_none() {
                return Err(AdventureError(format!("unknown component {key}")));
            }
            match value {
                AdventureDataValue::Removed => {
                    result.remove(key);
                }
                _ => {
                    result.set(key, Self::decode(key, value, codec)?);
                }
            }
        }
        Ok(result)
    }

    pub fn to_json(value: &AdventureDataValue) -> Result<Option<Value>, AdventureError> {
        match value {
            AdventureDataValue::Binary(holder) => Ok(Some(tag_as_json(&holder.get()?))),
            AdventureDataValue::Json(value) => Ok(Some(value.clone())),
            AdventureDataValue::Removed => Ok(None),
        }
    }

    pub fn decode(
        key: &str,
        value: &AdventureDataValue,
        codec: &impl ComponentValueCodec,
    ) -> Result<Tag, AdventureError> {
        match value {
            AdventureDataValue::Binary(holder) => Ok(codec.decode_persistent(key, &holder.get()?)?),
            AdventureDataValue::Json(value) => Ok(codec.decode_json(key, value)?),
            AdventureDataValue::Removed => {
                Err(AdventureError("removed component has no payload".into()))
            }
        }
    }
}
