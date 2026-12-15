use crate::{
    components::{ComponentValueCodec, NbtValues},
    nbt::Tag,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::io;

pub(super) fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

pub(super) fn decode<T: DeserializeOwned>(value: &Value) -> io::Result<T> {
    T::deserialize(value).map_err(invalid)
}

pub(super) fn string(value: &Value) -> io::Result<&str> {
    value.as_str().ok_or_else(|| invalid("expected a string"))
}

pub(super) fn id(value: &str) -> io::Result<String> {
    let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let valid =
        |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.');
    if !namespace.bytes().all(valid) || !path.bytes().all(|b| valid(b) || b == b'/') {
        return Err(invalid(format!("invalid identifier {value:?}")));
    }
    Ok(format!("{namespace}:{path}"))
}

pub(super) fn holder(
    value: &Value,
    registry: &str,
    codecs: &impl ComponentValueCodec,
) -> io::Result<String> {
    let key = id(string(value)?)?;
    codecs.validate_holder(registry, &key, false)?;
    Ok(key)
}

pub(super) fn list<T>(
    value: &Value,
    element: impl Fn(&Value) -> io::Result<T>,
) -> io::Result<Vec<T>> {
    value
        .as_array()
        .ok_or_else(|| invalid("expected an array"))?
        .iter()
        .map(element)
        .collect()
}

pub(super) fn tag(value: &Value) -> io::Result<Tag> {
    // Use the shared JsonOps-to-NBT conversion through a component with a compound payload.
    let Tag::Compound(mut wrapper) = NbtValues.decode_json(
        "minecraft:custom_data",
        &serde_json::json!({"value": value}),
    )?
    else {
        return Err(invalid("expected a compound"));
    };
    wrapper
        .remove("value")
        .ok_or_else(|| invalid("missing NBT value"))
}

#[derive(Clone, Debug)]
pub(super) enum RegistrySet<T> {
    Direct(Vec<T>),
    Tag(String),
}

impl<T> RegistrySet<T> {
    pub fn from_json(
        value: &Value,
        registry: &str,
        codecs: &impl ComponentValueCodec,
        element: impl Fn(&Value) -> io::Result<T>,
    ) -> io::Result<Self> {
        if let Some(tag) = value.as_str().and_then(|v| v.strip_prefix('#')) {
            let tag = id(tag)?;
            codecs.validate_holder(registry, &tag, true)?;
            return Ok(Self::Tag(tag));
        }
        if let Some(list) = value.as_array() {
            if let Some(first) = list.first() {
                if list.iter().any(|v| v.is_string() != first.is_string()) {
                    return Err(invalid("mixed inline and referenced holders"));
                }
            }
            return list
                .iter()
                .map(element)
                .collect::<io::Result<_>>()
                .map(Self::Direct);
        }
        Ok(Self::Direct(vec![element(value)?]))
    }
}

pub(super) struct Fields<'a>(pub &'a Map<String, Value>);

impl<'a> Fields<'a> {
    pub fn new(value: &'a Value) -> io::Result<Self> {
        value
            .as_object()
            .map(Self)
            .ok_or_else(|| invalid("expected an object"))
    }

    pub fn required(&self, key: &str) -> io::Result<&'a Value> {
        self.0
            .get(key)
            .ok_or_else(|| invalid(format!("missing {key}")))
    }

    pub fn optional<T>(
        &self,
        key: &str,
        parse: impl FnOnce(&Value) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        self.0.get(key).map(parse).transpose()
    }

    pub fn default<T: DeserializeOwned>(&self, key: &str, default: T) -> io::Result<T> {
        Ok(self.optional(key, decode)?.unwrap_or(default))
    }

    pub fn kind(&self) -> io::Result<String> {
        id(string(self.required("type")?)?)
    }
}
