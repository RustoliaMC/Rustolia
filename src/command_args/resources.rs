//! Resource keys, registry holders, tags and resource globs.

use super::{Argument, Reader, Result, SyntaxError, basic::NbtTagArgument};
use crate::{nbt::Tag, registry::RegistrySnapshot};
use std::fmt::Display;

pub struct IdentifierArgument;

pub(crate) fn identifier_char(ch: char) -> bool {
    ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '_' | ':' | '/' | '.' | '-')
}

pub(crate) fn normalize_identifier(raw: &str) -> Option<String> {
    let (namespace, path) = raw.split_once(':').unwrap_or(("minecraft", raw));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    if namespace.contains('/')
        || path.contains(':')
        || namespace.len() + path.len() + 1 > 21_845
        || !namespace.chars().all(identifier_char)
        || !path.chars().all(identifier_char)
    {
        return None;
    }
    Some(format!("{namespace}:{path}"))
}

impl IdentifierArgument {
    pub(crate) fn read_nonempty(reader: &mut Reader<'_>) -> Result<String> {
        reader.skip_whitespace();
        let start = reader.offset();
        let id = Self.parse(reader)?;
        if reader.offset() == start {
            return Err(reader.error("argument.id.invalid", vec![]));
        }
        Ok(id)
    }
}

impl Argument for IdentifierArgument {
    type Output = String;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<String> {
        let start = reader.offset();
        let raw = reader.take_while(identifier_char);
        normalize_identifier(raw).ok_or_else(|| {
            reader.reset(start);
            reader.error("argument.id.invalid", vec![])
        })
    }
}

pub struct DimensionArgument;

impl Argument for DimensionArgument {
    type Output = String;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<String> {
        IdentifierArgument.parse(reader)
    }
}

impl DimensionArgument {
    pub fn resolve<T>(id: &str, lookup: impl FnOnce(&str) -> Option<T>) -> Result<T> {
        lookup(id).ok_or_else(|| SyntaxError::plain("argument.dimension.invalid", vec![id.into()]))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceKey {
    pub registry: String,
    pub id: String,
}

impl ResourceKey {
    pub fn cast(self, registry: &str) -> Result<Self> {
        if self.registry != registry {
            return Err(SyntaxError::plain(
                "argument.resource.invalid_type",
                vec![self.id, self.registry, registry.into()],
            ));
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceHolder {
    pub key: ResourceKey,
    pub raw_id: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResourceOrTagKey {
    Resource(ResourceKey),
    Tag(ResourceKey),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResourceOrTag {
    Resource(ResourceHolder),
    Tag { key: ResourceKey, members: Vec<u32> },
}

impl ResourceOrTag {
    pub fn matches(&self, registry: &str, raw_id: u32) -> bool {
        match self {
            Self::Resource(holder) => holder.key.registry == registry && holder.raw_id == raw_id,
            Self::Tag { key, members } => key.registry == registry && members.contains(&raw_id),
        }
    }
}

pub struct ResourceKeyArgument<'a> {
    pub registry: &'a str,
}

impl Argument for ResourceKeyArgument<'_> {
    type Output = ResourceKey;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ResourceKey> {
        Ok(ResourceKey {
            registry: self.registry.into(),
            id: IdentifierArgument.parse(reader)?,
        })
    }
}

pub struct ResourceArgument<'a> {
    pub registry: &'a str,
    pub snapshot: &'a RegistrySnapshot,
}

fn holder(
    reader: &Reader<'_>,
    snapshot: &RegistrySnapshot,
    key: ResourceKey,
    error: &'static str,
) -> Result<ResourceHolder> {
    let raw_id = snapshot
        .id(&key.registry, &key.id)
        .ok_or_else(|| reader.error(error, vec![key.id.clone(), key.registry.clone()]))?;
    Ok(ResourceHolder { key, raw_id })
}

impl Argument for ResourceArgument<'_> {
    type Output = ResourceHolder;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ResourceHolder> {
        let key = ResourceKeyArgument {
            registry: self.registry,
        }
        .parse(reader)?;
        holder(reader, self.snapshot, key, "argument.resource.not_found")
    }
}

pub struct ResourceOrTagKeyArgument<'a> {
    pub registry: &'a str,
}

impl Argument for ResourceOrTagKeyArgument<'_> {
    type Output = ResourceOrTagKey;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ResourceOrTagKey> {
        let start = reader.offset();
        let tag = reader.eat('#');
        let key = ResourceKeyArgument {
            registry: self.registry,
        }
        .parse(reader);
        if tag {
            key.map(ResourceOrTagKey::Tag)
                .inspect_err(|_| reader.reset(start))
        } else {
            key.map(ResourceOrTagKey::Resource)
        }
    }
}

pub struct ResourceOrTagArgument<'a> {
    pub registry: &'a str,
    pub snapshot: &'a RegistrySnapshot,
}

impl Argument for ResourceOrTagArgument<'_> {
    type Output = ResourceOrTag;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ResourceOrTag> {
        let start = reader.offset();
        match (ResourceOrTagKeyArgument {
            registry: self.registry,
        })
        .parse(reader)?
        {
            ResourceOrTagKey::Resource(key) => {
                holder(reader, self.snapshot, key, "argument.resource.not_found")
                    .map(ResourceOrTag::Resource)
            }
            ResourceOrTagKey::Tag(key) => {
                let members = self.snapshot.tag_ids(&key.registry, &key.id).ok().flatten();
                if let Some(members) = members {
                    Ok(ResourceOrTag::Tag { key, members })
                } else {
                    let error = reader.error(
                        "argument.resource_tag.not_found",
                        vec![key.id, key.registry],
                    );
                    reader.reset(start);
                    Err(error)
                }
            }
        }
    }
}

pub struct ResourceSelectorArgument<'a> {
    pub registry: &'a str,
    pub snapshot: &'a RegistrySnapshot,
}

impl Argument for ResourceSelectorArgument<'_> {
    type Output = Vec<ResourceHolder>;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Vec<ResourceHolder>> {
        let raw = reader.take_while(|ch| identifier_char(ch) || matches!(ch, '*' | '?'));
        let pattern = if raw.contains(':') {
            raw.into()
        } else {
            format!("minecraft:{raw}")
        };
        let results = self
            .snapshot
            .entries(self.registry)
            .unwrap_or_default()
            .iter()
            .enumerate()
            .filter(|(_, id)| wildcard(&pattern, id))
            .map(|(raw_id, id)| ResourceHolder {
                key: ResourceKey {
                    registry: self.registry.into(),
                    id: id.clone(),
                },
                raw_id: raw_id as u32,
            })
            .collect::<Vec<_>>();
        if results.is_empty() {
            return Err(reader.error(
                "argument.resource_selector.not_found",
                vec![pattern, self.registry.into()],
            ));
        }
        Ok(results)
    }
}

fn wildcard(pattern: &str, value: &str) -> bool {
    let pattern = pattern.as_bytes();
    let value = value.as_bytes();
    let (mut p, mut v) = (0, 0);
    let mut retry = None;
    while v < value.len() {
        match pattern.get(p).copied() {
            Some(b'*') => {
                p += 1;
                retry = Some((p, v));
            }
            Some(ch) if ch == b'?' || ch == value[v] => {
                p += 1;
                v += 1;
            }
            _ => {
                let Some((after_star, consumed)) = retry else {
                    return false;
                };
                p = after_star;
                v = consumed + 1;
                retry = Some((p, v));
            }
        }
    }
    pattern[p..].iter().all(|&ch| ch == b'*')
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResourceOrId<T> {
    Reference(T),
    Inline(T),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InlineRegistry {
    LootTable,
    LootPredicate,
    LootModifier,
    ContextFloatProvider,
    ContextIntProvider,
    SlotSource,
    Dialog,
    Feature,
}

impl InlineRegistry {
    pub fn registry(self) -> &'static str {
        match self {
            Self::LootTable => "minecraft:loot_table",
            Self::LootPredicate => "minecraft:predicate",
            Self::LootModifier => "minecraft:item_modifier",
            Self::ContextFloatProvider => "minecraft:context_float_provider",
            Self::ContextIntProvider => "minecraft:context_int_provider",
            Self::SlotSource => "minecraft:slot_source",
            Self::Dialog => "minecraft:dialog",
            Self::Feature => "minecraft:worldgen/feature",
        }
    }
}

/// The owner of a data-driven registry supplies its reference lookup and direct codec.
pub struct ResourceOrIdArgument<R, D> {
    pub kind: InlineRegistry,
    pub lookup: Option<R>,
    pub decode: D,
}

impl<T, E: Display, R: Fn(&str) -> Option<T>, D: Fn(&Tag) -> std::result::Result<T, E>> Argument
    for ResourceOrIdArgument<R, D>
{
    type Output = Option<ResourceOrId<T>>;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Self::Output> {
        let start = reader.offset();
        if let Ok(id) = IdentifierArgument::read_nonempty(reader) {
            let Some(lookup) = &self.lookup else {
                return Ok(None);
            };
            return lookup(&id)
                .map(ResourceOrId::Reference)
                .map(Some)
                .ok_or_else(|| {
                    reader.error(
                        "argument.resource_or_id.no_such_element",
                        vec![id, self.kind.registry().into()],
                    )
                });
        }
        reader.reset(start);
        let value = NbtTagArgument.parse(reader)?;
        let Some(_) = &self.lookup else {
            return Ok(None);
        };
        (self.decode)(&value)
            .map(ResourceOrId::Inline)
            .map(Some)
            .map_err(|error| {
                reader.error(
                    "argument.resource_or_id.failed_to_parse",
                    vec![error.to_string()],
                )
            })
    }
}
