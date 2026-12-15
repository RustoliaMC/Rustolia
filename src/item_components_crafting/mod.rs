//! Item components, placement and recipes for Minecraft 26.3 (protocol 777).
#![forbid(unsafe_code)]

pub mod alchemy;
pub mod component;
pub mod consume_effects;
pub mod context;
pub mod crafting;
pub mod equipment;
pub mod trading;
pub mod wire;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, fmt};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError(pub &'static str);

impl fmt::Display for CodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for CodecError {}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Identifier(String);

impl Identifier {
    pub fn parse(value: &str) -> Result<Self, CodecError> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        let valid =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte);
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        if namespace == ".."
            || !namespace.bytes().all(valid)
            || !path.bytes().all(|byte| byte == b'/' || valid(byte))
        {
            return Err(CodecError("invalid resource identifier"));
        }
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Identifier {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(source)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HolderSet {
    Tag(Identifier),
    Direct(Vec<Identifier>),
}

impl HolderSet {
    pub fn contains(
        &self,
        id: &Identifier,
        tags: &impl Fn(&Identifier) -> Vec<Identifier>,
    ) -> bool {
        match self {
            Self::Tag(tag) => tags(tag).contains(id),
            Self::Direct(items) => items.contains(id),
        }
    }
}

impl Serialize for HolderSet {
    fn serialize<S: serde::Serializer>(&self, encoder: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Tag(tag) => encoder.serialize_str(&format!("#{tag}")),
            Self::Direct(items) => match items.as_slice() {
                [one] => one.serialize(encoder),
                _ => items.serialize(encoder),
            },
        }
    }
}

impl<'de> Deserialize<'de> for HolderSet {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Form {
            Name(String),
            List(Vec<Identifier>),
        }
        match Form::deserialize(source)? {
            Form::Name(name) => {
                let (tag, name) = name
                    .strip_prefix('#')
                    .map_or((false, name.as_str()), |name| (true, name));
                let id = Identifier::parse(name).map_err(serde::de::Error::custom)?;
                Ok(if tag {
                    Self::Tag(id)
                } else {
                    Self::Direct(vec![id])
                })
            }
            Form::List(items) => Ok(Self::Direct(items)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ItemTemplateData")]
pub struct ItemTemplate {
    pub id: Identifier,
    #[serde(skip_serializing_if = "is_one")]
    pub count: i32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub components: ComponentPatch,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ItemTemplateData {
    Item(Identifier),
    Full {
        id: Identifier,
        #[serde(default = "one", deserialize_with = "item_count")]
        count: i32,
        #[serde(default, deserialize_with = "component_patch")]
        components: ComponentPatch,
    },
}

impl TryFrom<ItemTemplateData> for ItemTemplate {
    type Error = CodecError;
    fn try_from(value: ItemTemplateData) -> Result<Self, Self::Error> {
        let result = match value {
            ItemTemplateData::Item(id) => Self::new(id),
            ItemTemplateData::Full {
                id,
                count,
                components,
            } => Self {
                id,
                count,
                components,
            },
        };
        if result.id.as_str() == "minecraft:air" {
            return Err(CodecError("item must not be air"));
        }
        Ok(result)
    }
}

pub type ComponentPatch = BTreeMap<String, Value>;
pub type ItemStack = Option<ItemTemplate>;

pub(crate) fn component_patch<'de, D: Deserializer<'de>>(
    source: D,
) -> Result<ComponentPatch, D::Error> {
    let fields = serde_json::Map::<String, Value>::deserialize(source)?;
    let mut patch = ComponentPatch::new();
    for (key, value) in fields {
        let (remove, key) = key
            .strip_prefix('!')
            .map_or((false, key.as_str()), |key| (true, key));
        let id = Identifier::parse(key).map_err(serde::de::Error::custom)?;
        if remove {
            if !value.is_object() {
                return Err(serde::de::Error::custom("component removal must be a map"));
            }
            patch.remove(id.as_str());
            patch.insert(format!("!{id}"), Value::Object(Default::default()));
        } else {
            patch.remove(&format!("!{id}"));
            patch.insert(id.to_string(), value);
        }
    }
    Ok(patch)
}

impl ItemTemplate {
    pub fn new(id: Identifier) -> Self {
        Self {
            id,
            count: 1,
            components: BTreeMap::new(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.count <= 0 || self.id.as_str() == "minecraft:air"
    }
    pub fn same_item_and_components(&self, other: &Self) -> bool {
        self.id == other.id && self.components == other.components
    }
}

pub(crate) fn is_one(value: &i32) -> bool {
    *value == 1
}
pub(crate) fn one() -> i32 {
    1
}
pub(crate) fn yes() -> bool {
    true
}
pub(crate) fn is_true(value: &bool) -> bool {
    *value
}
pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

fn item_count<'de, D: Deserializer<'de>>(source: D) -> Result<i32, D::Error> {
    let value = i32::deserialize(source)?;
    if (1..=99).contains(&value) {
        Ok(value)
    } else {
        Err(serde::de::Error::custom("item count outside 1..=99"))
    }
}

pub(crate) fn with_default_component(
    item: ItemTemplate,
    component: &str,
    value: Value,
) -> ItemTemplate {
    let mut item = item;
    item.components.remove(&format!("!{component}"));
    item.components.insert(component.into(), value);
    item
}

pub(crate) fn vanilla_id(path: &str) -> Identifier {
    Identifier(format!("minecraft:{path}"))
}

macro_rules! identifiers {
    ($($name:ident => $path:literal),* $(,)?) => {
        $(pub const $name: &str = concat!("minecraft:", $path);)*
        pub const IDS: &[&str] = &[$($name),*];
    };
}

pub(crate) use identifiers;

#[cfg(test)]
mod tests;
