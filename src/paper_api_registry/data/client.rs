//! Client texture identifiers and paths.

use super::super::{Key, Result};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientTextureAsset {
    pub identifier: Key,
    pub texture_path: Key,
}

impl ClientTextureAsset {
    pub fn new(identifier: Key, texture_path: Key) -> Self {
        Self {
            identifier,
            texture_path,
        }
    }

    pub fn from_identifier(identifier: Key) -> Result<Self> {
        let value = format!("textures/{}.png", identifier.value());
        let texture_path = Key::new(identifier.namespace(), &value)?;
        Ok(Self::new(identifier, texture_path))
    }
}

impl std::str::FromStr for ClientTextureAsset {
    type Err = super::super::RegistryError;

    fn from_str(value: &str) -> Result<Self> {
        Self::from_identifier(value.parse()?)
    }
}
