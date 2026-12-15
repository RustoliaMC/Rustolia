//! Named pack and resource metadata sections.

pub mod pack;

use super::{PackType, ResourceId, invalid, resources::ResourceMetadata};
use pack::{InclusiveRange, IntermediaryFormat, PackFormat};
use serde_json::{Map, Value};
use std::{collections::BTreeSet, io};

pub struct MetadataSectionType<T> {
    pub name: &'static str,
    pub(crate) variant: u8,
    pub(crate) decode: fn(&Value) -> io::Result<T>,
}

impl<T> Copy for MetadataSectionType<T> {}
impl<T> Clone for MetadataSectionType<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + Send + Sync + 'static> MetadataSectionType<T> {
    pub const fn new(name: &'static str, decode: fn(&Value) -> io::Result<T>) -> Self {
        Self {
            name,
            decode,
            variant: 0,
        }
    }

    pub const fn with_variant(mut self, variant: u8) -> Self {
        self.variant = variant;
        self
    }

    pub fn read(self, metadata: &ResourceMetadata) -> io::Result<Option<T>> {
        metadata.get_section(self)
    }

    pub fn with_value(self, value: T) -> WithValue<T> {
        WithValue {
            section_type: self,
            value,
        }
    }
}

pub struct WithValue<T> {
    pub section_type: MetadataSectionType<T>,
    pub value: T,
}

pub(crate) fn object(value: &Value) -> io::Result<&Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected a metadata object"))
}

pub(crate) fn integer(value: &Value) -> io::Result<i32> {
    value
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| invalid("expected a 32-bit integer"))
}

pub(crate) fn component(value: &Value) -> io::Result<Value> {
    crate::chat::ComponentSerialization::from_json(value)
        .map_err(|error| invalid(error.to_string()))?;
    Ok(value.clone())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverlayEntry {
    pub format: InclusiveRange<PackFormat>,
    pub directory: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OverlayMetadataSection {
    pub overlays: Vec<OverlayEntry>,
}

impl OverlayMetadataSection {
    pub const CLIENT_TYPE: MetadataSectionType<Self> =
        MetadataSectionType::new("overlays", |v| Self::parse(v, PackType::ClientResources));
    pub const SERVER_TYPE: MetadataSectionType<Self> =
        MetadataSectionType::new("overlays", |v| Self::parse(v, PackType::ServerData))
            .with_variant(1);

    pub const fn for_pack_type(pack_type: PackType) -> MetadataSectionType<Self> {
        match pack_type {
            PackType::ClientResources => Self::CLIENT_TYPE,
            PackType::ServerData => Self::SERVER_TYPE,
        }
    }

    pub fn parse(value: &Value, pack_type: PackType) -> io::Result<Self> {
        let entries = object(value)?
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("missing overlays.entries array"))?;
        let parsed = entries
            .iter()
            .map(|entry| {
                let directory = object(entry)?
                    .get("directory")
                    .and_then(Value::as_str)
                    .filter(|s| valid_overlay_directory(s))
                    .ok_or_else(|| invalid("invalid overlay directory"))?;
                Ok((IntermediaryFormat::from_json(entry, true)?, directory))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let cutoff = PackFormat::last_pre_minor_version(pack_type);
        let require_old = parsed
            .iter()
            .any(|(format, _)| format.effective_min_major_version() <= cutoff);
        let overlays = parsed
            .into_iter()
            .filter(|(format, _)| *format != IntermediaryFormat::default())
            .map(|(format, directory)| {
                Ok(OverlayEntry {
                    format: format.validate(cutoff, false, require_old)?,
                    directory: directory.into(),
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { overlays })
    }

    pub fn overlays_for_version(&self, version: PackFormat) -> Vec<String> {
        self.overlays
            .iter()
            .filter(|entry| entry.format.contains(version))
            .map(|entry| entry.directory.clone())
            .collect()
    }
}

pub(crate) fn valid_overlay_directory(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FeatureFlagsMetadataSection {
    pub flags: BTreeSet<ResourceId>,
}

impl FeatureFlagsMetadataSection {
    pub const TYPE: MetadataSectionType<Self> = MetadataSectionType::new("features", Self::parse);

    pub fn parse(value: &Value) -> io::Result<Self> {
        let entries = object(value)?
            .get("enabled")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("missing features.enabled array"))?;
        let flags = entries
            .iter()
            .map(|entry| {
                let id: ResourceId = entry
                    .as_str()
                    .ok_or_else(|| invalid("invalid feature flag"))?
                    .parse()?;
                match (id.namespace(), id.path()) {
                    (
                        "minecraft",
                        "vanilla"
                        | "trade_rebalance"
                        | "redstone_experiments"
                        | "minecart_improvements",
                    ) => Ok(id),
                    _ => Err(invalid(format!("unknown feature flag {id}"))),
                }
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { flags })
    }
}
