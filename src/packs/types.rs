use std::{
    collections::BTreeSet,
    fmt, io,
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};

use super::{
    metadata::{MetadataSectionType, pack::PackFormat},
    repository::{KnownPack, PackSource, Position},
    resources::{IoSupplier, ResourceMetadata},
};

pub const PACK_META: &str = "pack.mcmeta";
pub const METADATA_EXTENSION: &str = ".mcmeta";

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PackType {
    ClientResources,
    ServerData,
}

impl PackType {
    pub const ALL: [Self; 2] = [Self::ClientResources, Self::ServerData];

    pub const fn directory(self) -> &'static str {
        match self {
            Self::ClientResources => "assets",
            Self::ServerData => "data",
        }
    }

    pub const fn format(self) -> PackFormat {
        match self {
            Self::ClientResources => PackFormat::new(97, 1),
            Self::ServerData => PackFormat::new(121, 0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackLocationInfo {
    pub id: String,
    pub title: Value,
    pub source: PackSource,
    pub known_pack_info: Option<KnownPack>,
}

impl PackLocationInfo {
    pub fn chat_link(&self, enabled: bool, description: Value) -> Value {
        let insertion = if !self.id.is_empty()
            && self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-.+".contains(&c))
        {
            self.id.clone()
        } else {
            json!(self.id).to_string()
        };
        json!({
            "translate": "chat.square_brackets",
            "with": [self.source.decorate(json!(self.id))],
            "color": if enabled { "green" } else { "red" },
            "insertion": insertion,
            "hover_event": {"action": "show_text", "value": {
                "text": "", "extra": [self.title, "\n", description]
            }}
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackSelectionConfig {
    pub required: bool,
    pub default_position: Position,
    pub fixed_position: bool,
}

pub fn valid_namespace(value: &str) -> bool {
    value != ".." && value.bytes().all(identifier_byte)
}

fn identifier_byte(c: u8) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c)
}

pub(crate) fn valid_segment(value: &str) -> bool {
    !value.is_empty() && value != "." && valid_namespace(value)
}

pub(crate) fn valid_path(value: &str) -> bool {
    value.split('/').all(valid_segment)
}

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ResourceId {
    // Java Identifier sorts by path first.
    path: String,
    namespace: String,
}

impl ResourceId {
    pub fn new(namespace: impl Into<String>, path: impl Into<String>) -> io::Result<Self> {
        let (namespace, path) = (namespace.into(), path.into());
        if valid_namespace(&namespace) && path.bytes().all(|c| c == b'/' || identifier_byte(c)) {
            Ok(Self { path, namespace })
        } else {
            Err(invalid(format!("invalid identifier {namespace}:{path}")))
        }
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn metadata_id(&self) -> Self {
        Self {
            path: format!("{}{METADATA_EXTENSION}", self.path),
            namespace: self.namespace.clone(),
        }
    }

    pub fn from_metadata_id(&self) -> Option<Self> {
        Some(Self {
            path: self.path.strip_suffix(METADATA_EXTENSION)?.into(),
            namespace: self.namespace.clone(),
        })
    }
}

impl std::str::FromStr for ResourceId {
    type Err = io::Error;

    fn from_str(value: &str) -> io::Result<Self> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        Self::new(
            if namespace.is_empty() {
                "minecraft"
            } else {
                namespace
            },
            path,
        )
    }
}

impl fmt::Display for ResourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.path)
    }
}

pub type PackHandle = Arc<dyn PackResources>;
pub type ResourceOutput<'a> = dyn FnMut(ResourceId, IoSupplier) + 'a;
pub type Filter = Arc<dyn Fn(&ResourceId) -> bool + Send + Sync>;

pub trait PackMetadataResources: Send + Sync {
    fn location(&self) -> &PackLocationInfo;
    fn get_root_resource(&self, path: &[&str]) -> Option<IoSupplier>;

    fn metadata(&self) -> io::Result<ResourceMetadata> {
        AbstractPackMetadataResources::load_metadata(self)
    }

    fn get_metadata_section<T: Clone + Send + Sync + 'static>(
        &self,
        section: MetadataSectionType<T>,
    ) -> io::Result<Option<T>>
    where
        Self: Sized,
    {
        section.read(&self.metadata()?)
    }

    fn close(&self) {}
}

pub trait PackResources: PackMetadataResources {
    fn get_resource(&self, pack_type: PackType, id: &ResourceId) -> Option<IoSupplier>;
    fn list_resources(
        &self,
        pack_type: PackType,
        namespace: &str,
        directory: &str,
        output: &mut ResourceOutput<'_>,
    );
    fn namespaces(&self, pack_type: PackType) -> BTreeSet<String>;

    fn pack_id(&self) -> &str {
        &self.location().id
    }
    fn known_pack_info(&self) -> Option<&KnownPack> {
        self.location().known_pack_info.as_ref()
    }
}

pub struct AbstractPackMetadataResources {
    pub location: PackLocationInfo,
    metadata: Mutex<Option<ResourceMetadata>>,
}

impl AbstractPackMetadataResources {
    pub fn new(location: PackLocationInfo) -> Self {
        Self {
            location,
            metadata: Mutex::new(None),
        }
    }

    pub fn load_metadata(
        pack: &(impl PackMetadataResources + ?Sized),
    ) -> io::Result<ResourceMetadata> {
        match pack.get_root_resource(&[PACK_META]) {
            None => Ok(ResourceMetadata::default()),
            Some(supplier) => ResourceMetadata::from_reader(supplier.get()?),
        }
    }

    pub fn metadata(
        &self,
        pack: &(impl PackMetadataResources + ?Sized),
    ) -> io::Result<ResourceMetadata> {
        let mut cache = self.metadata.lock().expect("pack metadata lock");
        if let Some(metadata) = &*cache {
            return Ok(metadata.clone());
        }
        let metadata = Self::load_metadata(pack)?;
        *cache = Some(metadata.clone());
        Ok(metadata)
    }
}
