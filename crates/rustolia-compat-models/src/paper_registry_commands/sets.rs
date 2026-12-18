//! Registry keys, reference and inlined holders, and named and direct sets.

use super::catalog::{RegistryId, by_api_key, by_game_key};
use super::data::EntryData;
use super::registry::{EntryHandle, PaperRegistryAccess, RegistryError};
use std::fmt;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Key(String);

impl Key {
    pub fn parse(value: &str) -> Result<Self, RegistryError> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        let common = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c);
        if namespace.is_empty()
            || path.is_empty()
            || !namespace.bytes().all(common)
            || !path.bytes().all(|c| common(c) || c == b'/')
        {
            return Err(RegistryError::InvalidKey(value.into()));
        }
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TypedKey {
    pub registry: RegistryId,
    pub key: Key,
}

impl TypedKey {
    pub fn new(registry: RegistryId, key: &str) -> Result<Self, RegistryError> {
        Ok(Self {
            registry,
            key: Key::parse(key)?,
        })
    }

    pub fn from_api(registry: &str, key: &str) -> Result<Self, RegistryError> {
        let id = by_api_key(Key::parse(registry)?.as_str())
            .ok_or_else(|| RegistryError::UnknownRegistry(registry.into()))?;
        Self::new(id, key)
    }

    pub fn from_game(registry: &str, key: &str) -> Result<Self, RegistryError> {
        let id = by_game_key(Key::parse(registry)?.as_str())
            .ok_or_else(|| RegistryError::UnknownRegistry(registry.into()))?;
        Self::new(id, key)
    }

    pub fn game_key(&self) -> (&'static str, &Key) {
        (self.registry.entry().game_key, &self.key)
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TagKey {
    pub registry: RegistryId,
    pub key: Key,
}

impl TagKey {
    pub fn new(registry: RegistryId, key: &str) -> Result<Self, RegistryError> {
        Ok(Self {
            registry,
            key: Key::parse(key)?,
        })
    }

    pub fn from_game(registry: &str, key: &str) -> Result<Self, RegistryError> {
        let TypedKey { registry, key } = TypedKey::from_game(registry, key)?;
        Ok(Self { registry, key })
    }

    pub fn game_key(&self) -> (&'static str, &Key) {
        (self.registry.entry().game_key, &self.key)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RegistryHolder {
    Reference(TypedKey),
    Unbound(TypedKey),
    Inlined(EntryData),
}

impl RegistryHolder {
    pub fn registry(&self) -> RegistryId {
        match self {
            Self::Reference(key) | Self::Unbound(key) => key.registry,
            Self::Inlined(data) => data.registry(),
        }
    }

    pub fn resolve<'a>(
        &'a self,
        access: &'a PaperRegistryAccess,
    ) -> Result<&'a EntryData, RegistryError> {
        match self {
            Self::Reference(key) => Ok(&access.get(key)?.data),
            Self::Unbound(key) => Err(RegistryError::MissingKey(key.clone())),
            Self::Inlined(data) => Ok(data),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RegistrySet {
    Keys {
        registry: RegistryId,
        keys: Vec<TypedKey>,
    },
    Named(TagKey),
    Values {
        registry: RegistryId,
        values: Vec<RegistryHolder>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedHolder<'a> {
    Reference(EntryHandle),
    Inlined(&'a EntryData),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedSet<'a> {
    Named {
        tag: &'a TagKey,
        handles: Vec<EntryHandle>,
    },
    Direct(Vec<ResolvedHolder<'a>>),
}

impl RegistrySet {
    pub fn registry(&self) -> RegistryId {
        match self {
            Self::Keys { registry, .. } | Self::Values { registry, .. } => *registry,
            Self::Named(tag) => tag.registry,
        }
    }

    pub fn key_set(&self, access: &PaperRegistryAccess) -> Result<Vec<TypedKey>, RegistryError> {
        match self {
            Self::Keys { registry, keys } => {
                for key in keys {
                    check_registry(*registry, key.registry)?;
                }
                Ok(keys.clone())
            }
            Self::Named(tag) => access.tag_keys(tag),
            Self::Values { .. } => Err(RegistryError::DirectHolder),
        }
    }

    pub fn resolve<'a>(
        &'a self,
        access: &PaperRegistryAccess,
    ) -> Result<ResolvedSet<'a>, RegistryError> {
        Ok(match self {
            Self::Named(tag) => ResolvedSet::Named {
                tag,
                handles: access.tag(tag)?.handles,
            },
            Self::Keys { .. } => ResolvedSet::Direct(
                self.key_set(access)?
                    .iter()
                    .map(|key| Ok(ResolvedHolder::Reference(access.get(key)?.handle)))
                    .collect::<Result<_, RegistryError>>()?,
            ),
            Self::Values { registry, values } => ResolvedSet::Direct(
                values
                    .iter()
                    .map(|holder| {
                        check_registry(*registry, holder.registry())?;
                        match holder {
                            RegistryHolder::Reference(key) => {
                                Ok(ResolvedHolder::Reference(access.get(key)?.handle))
                            }
                            RegistryHolder::Inlined(data) => Ok(ResolvedHolder::Inlined(data)),
                            RegistryHolder::Unbound(key) => {
                                Err(RegistryError::MissingKey(key.clone()))
                            }
                        }
                    })
                    .collect::<Result<_, RegistryError>>()?,
            ),
        })
    }

    pub fn from_resolved(
        registry: RegistryId,
        set: &ResolvedSet<'_>,
        access: &PaperRegistryAccess,
        allow_direct: bool,
    ) -> Result<Self, RegistryError> {
        match set {
            ResolvedSet::Named { tag, .. } => {
                check_registry(registry, tag.registry)?;
                Ok(Self::Named((*tag).clone()))
            }
            ResolvedSet::Direct(holders) => {
                if matches!(holders.first(), Some(ResolvedHolder::Inlined(_))) {
                    if !allow_direct {
                        return Err(RegistryError::DirectHolder);
                    }
                    let values = holders
                        .iter()
                        .map(|holder| {
                            let value = match holder {
                                ResolvedHolder::Reference(handle) => RegistryHolder::Reference(
                                    access.by_handle(*handle)?.key.clone(),
                                ),
                                ResolvedHolder::Inlined(data) => {
                                    RegistryHolder::Inlined((*data).clone())
                                }
                            };
                            check_registry(registry, value.registry())?;
                            Ok(value)
                        })
                        .collect::<Result<_, RegistryError>>()?;
                    Ok(Self::Values { registry, values })
                } else {
                    let keys = holders
                        .iter()
                        .map(|holder| match holder {
                            ResolvedHolder::Reference(handle) => {
                                check_registry(registry, handle.registry())?;
                                Ok(access.by_handle(*handle)?.key.clone())
                            }
                            ResolvedHolder::Inlined(_) if allow_direct => {
                                Err(RegistryError::MixedHolders)
                            }
                            ResolvedHolder::Inlined(_) => Err(RegistryError::DirectHolder),
                        })
                        .collect::<Result<_, RegistryError>>()?;
                    Ok(Self::Keys { registry, keys })
                }
            }
        }
    }
}

pub(crate) fn check_registry(
    expected: RegistryId,
    actual: RegistryId,
) -> Result<(), RegistryError> {
    if expected == actual {
        Ok(())
    } else {
        Err(RegistryError::WrongRegistry { expected, actual })
    }
}

pub struct RegistryValueSetBuilder {
    registry: RegistryId,
    values: Vec<RegistryHolder>,
}

impl RegistryValueSetBuilder {
    pub fn new(registry: RegistryId) -> Self {
        Self {
            registry,
            values: Vec::new(),
        }
    }

    pub fn add(
        &mut self,
        access: &PaperRegistryAccess,
        configure: impl FnOnce(
            &mut super::data::PaperRegistryBuilderFactory<'_>,
        ) -> Result<(), RegistryError>,
    ) -> Result<(), RegistryError> {
        self.values
            .push(access.build_inlined(self.registry, configure)?);
        Ok(())
    }

    pub fn build(self) -> RegistrySet {
        RegistrySet::Values {
            registry: self.registry,
            values: self.values,
        }
    }
}
