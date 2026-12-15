//! Saved-data identities and map decoration holders.

use crate::core_math::core::{normalize_identifier, read_var, write_var};
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use std::{
    fmt,
    hash::{Hash, Hasher},
    io,
};

pub struct SavedDataType<T> {
    pub id: &'static str,
    pub constructor: fn() -> T,
    pub encode: fn(&T) -> io::Result<Compound>,
    pub decode: fn(&Compound) -> io::Result<T>,
    pub data_fix_type: &'static str,
}

impl<T, U> PartialEq<SavedDataType<U>> for SavedDataType<T> {
    fn eq(&self, other: &SavedDataType<U>) -> bool {
        self.id == other.id
    }
}

impl<T> Eq for SavedDataType<T> {}

impl<T> Hash for SavedDataType<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T> fmt::Display for SavedDataType<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "SavedDataType[{}]", self.id)
    }
}

pub mod maps {
    //! Map decoration values and their registry-backed codecs.

    use super::*;

    const REGISTRY: &str = "minecraft:map_decoration_type";

    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct MapDecorationType {
        pub asset_id: String,
        pub show_on_item_frame: bool,
        pub track_count: bool,
    }

    impl MapDecorationType {
        pub fn encode_holder(name: &str, registry: &RegistrySnapshot) -> Option<Tag> {
            let name = normalize_identifier(name)?;
            registry.id(REGISTRY, &name)?;
            Some(Tag::String(name.into()))
        }

        pub fn decode_holder(tag: &Tag, registry: &RegistrySnapshot) -> Option<String> {
            let Tag::String(name) = tag else { return None };
            let name = normalize_identifier(&name.to_string_lossy())?;
            registry.id(REGISTRY, &name)?;
            Some(name)
        }

        pub fn write_holder(
            name: &str,
            registry: &RegistrySnapshot,
            output: &mut Vec<u8>,
        ) -> io::Result<()> {
            let id = normalize_identifier(name)
                .and_then(|name| registry.id(REGISTRY, &name))
                .ok_or_else(|| super::super::invalid_data("unknown map decoration type"))?;
            write_var(u64::from(id), output);
            Ok(())
        }

        pub fn read_holder<'a>(
            input: &mut impl io::Read,
            registry: &'a RegistrySnapshot,
        ) -> io::Result<&'a str> {
            let id = read_var(input, 5)?;
            u32::try_from(id)
                .ok()
                .and_then(|id| registry.name(REGISTRY, id))
                .ok_or_else(|| super::super::invalid_data("unknown map decoration type"))
        }
    }
}

pub use maps::MapDecorationType;
