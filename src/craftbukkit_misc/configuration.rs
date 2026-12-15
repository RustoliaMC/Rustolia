use super::{
    Key, Uuid,
    persistence::{Compound, Tag},
    profile::parse_uuid,
    tag::TaggedRegistry,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    Missing(String),
    WrongType(String),
    InvalidUuid(String),
    InvalidHolderSet,
}

pub fn get_object<'a, T>(
    map: &'a Compound,
    key: &str,
    nullable: bool,
    cast: impl FnOnce(&'a Tag) -> Option<T>,
) -> Result<Option<T>, ConfigError> {
    match map.get(key) {
        Some(value) => cast(value)
            .map(Some)
            .ok_or_else(|| ConfigError::WrongType(key.into())),
        None if nullable => Ok(None),
        None => Err(ConfigError::Missing(key.into())),
    }
}

pub fn get_string<'a>(
    map: &'a Compound,
    key: &str,
    nullable: bool,
) -> Result<Option<&'a str>, ConfigError> {
    get_object(map, key, nullable, |tag| match tag {
        Tag::String(text) => text.as_str(),
        _ => None,
    })
}

pub fn get_uuid(map: &Compound, key: &str, nullable: bool) -> Result<Option<Uuid>, ConfigError> {
    get_string(map, key, nullable)?
        .map(|value| parse_uuid(value).ok_or_else(|| ConfigError::InvalidUuid(value.into())))
        .transpose()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HolderSet {
    Tag(Key),
    Direct(Vec<Key>),
}

impl HolderSet {
    pub fn serialize(&self) -> Tag {
        match self {
            Self::Tag(key) => Tag::String(format!("#{key}").into()),
            Self::Direct(keys) => Tag::List(
                keys.iter()
                    .map(|key| Tag::String(key.to_string().into()))
                    .collect(),
            ),
        }
    }

    pub fn deserialize<T>(value: &Tag, registry: &TaggedRegistry<T>) -> Result<Self, ConfigError> {
        match value {
            Tag::String(value) => {
                let tag = value
                    .as_str()
                    .and_then(|value| value.strip_prefix('#'))
                    .ok_or(ConfigError::InvalidHolderSet)?;
                let key = tag
                    .parse()
                    .ok()
                    .filter(|key| registry.members(key).is_some());
                Ok(key.map_or_else(|| Self::Direct(Vec::new()), Self::Tag))
            }
            Tag::List(values) => Ok(Self::Direct(
                values
                    .iter()
                    .filter_map(|value| {
                        let Tag::String(value) = value else {
                            return None;
                        };
                        value
                            .as_str()?
                            .parse()
                            .ok()
                            .filter(|key| registry.get(key).is_some())
                    })
                    .collect(),
            )),
            _ => Err(ConfigError::InvalidHolderSet),
        }
    }
}
