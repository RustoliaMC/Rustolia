//! Layered resource lookup, metadata and reload coordination.

mod manager;
mod pattern;
mod reload;

pub use manager::*;
pub use pattern::FilterPattern;
pub use reload::*;

use serde_json::{Map, Value};
use std::{
    any::{Any, TypeId},
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use super::{
    PackHandle, invalid,
    metadata::{MetadataSectionType, WithValue, object},
};

#[derive(Clone)]
pub struct IoSupplier(Arc<dyn Fn() -> io::Result<Box<dyn Read + Send>> + Send + Sync>);

impl IoSupplier {
    pub fn new(
        open: impl Fn() -> io::Result<Box<dyn Read + Send>> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(open))
    }
    pub fn from_path(path: PathBuf) -> Self {
        Self::new(move || Ok(Box::new(File::open(&path)?)))
    }
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Self {
        let bytes = bytes.into();
        Self::new(move || Ok(Box::new(io::Cursor::new(bytes.clone()))))
    }
    pub fn get(&self) -> io::Result<Box<dyn Read + Send>> {
        (self.0)()
    }
}

type SectionKey = (&'static str, u8, TypeId);
type TypedSections = HashMap<SectionKey, Arc<dyn Any + Send + Sync>>;

#[derive(Clone, Default)]
pub struct ResourceMetadata {
    json: Option<Arc<Map<String, Value>>>,
    typed: TypedSections,
    fallback: Option<Arc<Self>>,
}

impl ResourceMetadata {
    pub fn from_reader(reader: impl Read) -> io::Result<Self> {
        let json: Map<String, Value> =
            serde_json::from_reader(BufReader::new(reader)).map_err(io::Error::from)?;
        Ok(Self {
            json: Some(Arc::new(json)),
            ..Self::default()
        })
    }

    pub fn from_json(value: Value) -> io::Result<Self> {
        match value {
            Value::Object(map) => Ok(Self {
                json: Some(Arc::new(map)),
                ..Self::default()
            }),
            _ => Err(invalid("resource metadata must be a JSON object")),
        }
    }

    pub fn of<T: Clone + Send + Sync + 'static>(section: MetadataSectionType<T>, value: T) -> Self {
        let mut metadata = Self::default();
        metadata.insert(section, value);
        metadata
    }

    pub fn insert<T: Clone + Send + Sync + 'static>(
        &mut self,
        section: MetadataSectionType<T>,
        value: T,
    ) {
        self.typed.insert(
            (section.name, section.variant, TypeId::of::<T>()),
            Arc::new(value),
        );
    }

    pub fn with_fallback(mut self, fallback: Self) -> Self {
        self.fallback = Some(Arc::new(fallback));
        self
    }

    pub fn get_section<T: Clone + Send + Sync + 'static>(
        &self,
        section: MetadataSectionType<T>,
    ) -> io::Result<Option<T>> {
        if let Some(value) = self
            .typed
            .get(&(section.name, section.variant, TypeId::of::<T>()))
        {
            return Ok(value.downcast_ref::<T>().cloned());
        }
        let decoded = self
            .json
            .as_ref()
            .and_then(|fields| fields.get(section.name))
            .map(section.decode)
            .transpose();
        match (&self.fallback, decoded) {
            (Some(fallback), Ok(None) | Err(_)) => fallback.get_section(section),
            (_, result) => result,
        }
    }

    pub fn get_typed_section<T: Clone + Send + Sync + 'static>(
        &self,
        section: MetadataSectionType<T>,
    ) -> io::Result<Option<WithValue<T>>> {
        Ok(self
            .get_section(section)?
            .map(|value| section.with_value(value)))
    }
}

pub struct Resource {
    source: PackHandle,
    data: IoSupplier,
    metadata_source: Option<IoSupplier>,
    metadata: Mutex<Option<ResourceMetadata>>,
}

impl Resource {
    pub fn new(source: PackHandle, data: IoSupplier, metadata_source: Option<IoSupplier>) -> Self {
        Self {
            source,
            data,
            metadata_source,
            metadata: Mutex::new(None),
        }
    }
    pub fn source(&self) -> &PackHandle {
        &self.source
    }
    pub fn source_pack_id(&self) -> &str {
        self.source.pack_id()
    }
    pub fn known_pack_info(&self) -> Option<&super::repository::KnownPack> {
        self.source.known_pack_info()
    }
    pub fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        self.data.get()
    }
    pub fn open_as_reader(&self) -> io::Result<BufReader<Box<dyn Read + Send>>> {
        Ok(BufReader::new(self.open()?))
    }

    pub fn read_all_as_string(&self) -> io::Result<String> {
        let mut content = String::new();
        self.open_as_reader()?.read_to_string(&mut content)?;
        Ok(content)
    }

    pub fn metadata(&self) -> io::Result<ResourceMetadata> {
        let mut cache = self.metadata.lock().expect("resource metadata lock");
        if let Some(metadata) = &*cache {
            return Ok(metadata.clone());
        }
        let metadata = match &self.metadata_source {
            Some(supplier) => ResourceMetadata::from_reader(supplier.get()?)?,
            None => ResourceMetadata::default(),
        };
        *cache = Some(metadata.clone());
        Ok(metadata)
    }
}

#[derive(Clone, Debug)]
pub struct IdentifierPattern {
    pub namespace: Option<FilterPattern>,
    pub path: Option<FilterPattern>,
}

#[derive(Clone, Debug, Default)]
pub struct ResourceFilterSection {
    pub block: Vec<IdentifierPattern>,
}

impl ResourceFilterSection {
    pub const TYPE: MetadataSectionType<Self> = MetadataSectionType::new("filter", Self::parse);

    pub fn parse(value: &Value) -> io::Result<Self> {
        let entries = object(value)?
            .get("block")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("missing filter.block array"))?;
        let block = entries
            .iter()
            .map(|entry| {
                let fields = object(entry)?;
                let compile = |key| {
                    fields
                        .get(key)
                        .map(|value| {
                            FilterPattern::new(
                                value
                                    .as_str()
                                    .ok_or_else(|| invalid("filter pattern must be a string"))?,
                            )
                        })
                        .transpose()
                };
                Ok(IdentifierPattern {
                    namespace: compile("namespace")?,
                    path: compile("path")?,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { block })
    }

    // Canvas evaluates namespace and path predicates independently across the block list.
    pub fn is_namespace_filtered(&self, namespace: &str) -> bool {
        self.block.iter().any(|item| {
            item.namespace
                .as_ref()
                .is_none_or(|pattern| pattern.is_match(namespace))
        })
    }

    pub fn is_path_filtered(&self, path: &str) -> bool {
        self.block.iter().any(|item| {
            item.path
                .as_ref()
                .is_none_or(|pattern| pattern.is_match(path))
        })
    }
}
