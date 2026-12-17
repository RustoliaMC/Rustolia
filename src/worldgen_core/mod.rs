//! Canvas 26.3 world-generation settings, terrain helpers, features and structure core.
//!
//! Registry-backed generation receives its world, sampling and storage context from the caller.

pub mod aquifer;
pub mod features;
pub mod heightmap;
pub mod pieces;
pub mod random;
pub mod registries;
pub mod retrogen;
pub mod settings;
pub mod state_providers;
pub mod structure_check;
pub mod structures;

use crate::registry::BlockState;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

fn identifier(id: &str) -> Option<String> {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b);
    (!namespace.is_empty()
        && !path.is_empty()
        && namespace.bytes().all(valid)
        && path.bytes().all(|b| valid(b) || b == b'/'))
    .then(|| format!("{namespace}:{path}"))
}

pub(super) fn canonical_id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    identifier(&String::deserialize(d)?)
        .ok_or_else(|| serde::de::Error::custom("invalid identifier"))
}

pub(crate) mod block_codec {
    use super::*;

    #[derive(Serialize)]
    struct Encoded<'a> {
        #[serde(rename = "id")]
        name: &'a str,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        properties: BTreeMap<&'a str, &'a str>,
    }

    #[derive(Deserialize)]
    struct Decoded {
        #[serde(rename = "id", alias = "Name", deserialize_with = "canonical_id")]
        name: String,
        #[serde(alias = "Properties", default)]
        properties: BTreeMap<String, String>,
    }

    pub fn serialize<S: Serializer>(state: &BlockState, s: S) -> Result<S::Ok, S::Error> {
        if state.properties.is_empty() {
            return s.serialize_str(&state.name);
        }
        Encoded {
            name: &state.name,
            properties: state.pairs().collect(),
        }
        .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BlockState, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Input {
            Name(#[serde(deserialize_with = "canonical_id")] String),
            State(Decoded),
        }
        let Decoded { name, properties } = match Input::deserialize(d)? {
            Input::Name(name) => return Ok(default_block(&name)),
            Input::State(state) => state,
        };
        Ok(BlockState {
            name,
            properties: properties.into_iter().collect(),
        })
    }
}

fn default_block(name: &str) -> BlockState {
    BlockState {
        name: name.into(),
        properties: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
