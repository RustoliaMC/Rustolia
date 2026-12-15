//! Built-in trim material and pattern bootstrap.
pub mod materials;
pub mod patterns;

pub fn description_id(kind: &str, id: &super::super::Identifier) -> String {
    format!("{kind}.{}", id.as_str().replace([':', '/'], "."))
}

use super::super::Identifier;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrimMaterial {
    pub palette_id: Identifier,
    pub description: Value,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrimPattern {
    pub asset_id: Identifier,
    pub description: Value,
    #[serde(default)]
    pub decal: bool,
}
