use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    AbstractPackMetadataResources, PackHandle, PackLocationInfo, PackMetadataResources,
    PackResources, PackType, ResourceId, ResourceOutput,
    linkfs::LinkFSPath,
    resources::{IoSupplier, ResourceMetadata},
    valid_namespace, valid_path, valid_segment,
};

/// A resource root backed by the host filesystem or by LinkFS.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackPath {
    Host(PathBuf),
    Link(LinkFSPath),
}

impl From<PathBuf> for PackPath {
    fn from(path: PathBuf) -> Self {
        Self::Host(path)
    }
}
impl From<&Path> for PackPath {
    fn from(path: &Path) -> Self {
        Self::Host(path.into())
    }
}
impl From<LinkFSPath> for PackPath {
    fn from(path: LinkFSPath) -> Self {
        Self::Link(path.to_absolute_path())
    }
}

impl PackPath {
    pub fn join(&self, path: &str) -> Option<Self> {
        match self {
            Self::Host(root) => Some(Self::Host(root.join(path))),
            Self::Link(root) => root.join(path).ok().map(Self::Link),
        }
    }

    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Host(path) => path.parent().map(Self::from),
            Self::Link(path) => path.parent().map(Self::Link),
        }
    }

    pub fn file_name(&self) -> Option<&str> {
        match self {
            Self::Host(path) => path.file_name()?.to_str(),
            Self::Link(path) => path.file_name(),
        }
    }

    pub fn exists(&self) -> bool {
        match self {
            Self::Host(path) => path.exists(),
            Self::Link(path) => path.exists(),
        }
    }
    pub fn is_dir(&self) -> bool {
        match self {
            Self::Host(path) => path.is_dir(),
            Self::Link(path) => path.is_dir(),
        }
    }
    pub fn is_file(&self) -> bool {
        match self {
            Self::Host(path) => path.is_file(),
            Self::Link(path) => path.target_path().is_some(),
        }
    }
    pub fn read_dir(&self) -> io::Result<Vec<Self>> {
        match self {
            Self::Host(path) => Ok(fs::read_dir(path)?
                .filter_map(Result::ok)
                .map(|entry| Self::Host(entry.path()))
                .collect()),
            Self::Link(path) => Ok(path
                .file_system()
                .provider()
                .read_dir(path)?
                .into_iter()
                .map(Self::Link)
                .collect()),
        }
    }
    pub fn io_path(&self) -> Option<&Path> {
        match self {
            Self::Host(path) => Some(path),
            Self::Link(path) => path.target_path(),
        }
    }
    fn file_type_without_links(&self) -> (bool, bool) {
        match self {
            Self::Host(path) => fs::symlink_metadata(path)
                .map_or((false, false), |meta| (meta.is_dir(), meta.is_file())),
            Self::Link(_) => (self.is_dir(), self.is_file()),
        }
    }
    fn supplier(&self) -> Option<IoSupplier> {
        Some(IoSupplier::from_path(self.io_path()?.to_path_buf()))
    }
}

fn root_resource(root: &PackPath, path: &[&str]) -> Option<IoSupplier> {
    if path.is_empty() || !path.iter().all(|segment| valid_segment(segment)) {
        return None;
    }
    let file = root.join(&path.join("/"))?;
    file.exists().then(|| file.supplier()).flatten()
}

fn resource(root: &PackPath, id: &ResourceId) -> Option<IoSupplier> {
    if !valid_path(id.path()) {
        return None;
    }
    let file = root.join(id.namespace())?.join(id.path())?;
    file.exists().then(|| file.supplier()).flatten()
}

fn list_path(root: &PackPath, namespace: &str, directory: &str, output: &mut ResourceOutput<'_>) {
    if !valid_namespace(namespace) || !valid_path(directory) {
        return;
    }
    let Some(target) = root.join(namespace).and_then(|root| root.join(directory)) else {
        return;
    };
    let mut pending = vec![(target, directory.to_owned())];
    while let Some((path, relative)) = pending.pop() {
        let (is_dir, is_file) = path.file_type_without_links();
        if is_dir {
            for child in path.read_dir().into_iter().flatten() {
                if let Some(name) = child.file_name().filter(|name| valid_segment(name)) {
                    let relative = format!("{relative}/{name}");
                    pending.push((child, relative));
                }
            }
        } else if is_file
            && let (Ok(id), Some(supplier)) =
                (ResourceId::new(namespace, relative), path.supplier())
        {
            output(id, supplier);
        }
    }
}

pub struct PathPackResources {
    base: AbstractPackMetadataResources,
    root: PackPath,
}

impl PathPackResources {
    pub fn new(location: PackLocationInfo, root: impl Into<PackPath>) -> Self {
        Self {
            base: AbstractPackMetadataResources::new(location),
            root: root.into(),
        }
    }
}

impl PackMetadataResources for PathPackResources {
    fn location(&self) -> &PackLocationInfo {
        &self.base.location
    }
    fn get_root_resource(&self, path: &[&str]) -> Option<IoSupplier> {
        root_resource(&self.root, path)
    }
    fn metadata(&self) -> io::Result<ResourceMetadata> {
        self.base.metadata(self)
    }
}

impl PackResources for PathPackResources {
    fn get_resource(&self, pack_type: PackType, id: &ResourceId) -> Option<IoSupplier> {
        resource(&self.root.join(pack_type.directory())?, id)
    }
    fn list_resources(
        &self,
        pack_type: PackType,
        namespace: &str,
        directory: &str,
        output: &mut ResourceOutput<'_>,
    ) {
        if let Some(root) = self.root.join(pack_type.directory()) {
            list_path(&root, namespace, directory, output);
        }
    }
    fn namespaces(&self, pack_type: PackType) -> BTreeSet<String> {
        self.root
            .join(pack_type.directory())
            .and_then(|path| path.read_dir().ok())
            .into_iter()
            .flatten()
            .filter(PackPath::is_dir)
            .filter_map(|path| {
                path.file_name()
                    .filter(|name| valid_namespace(name))
                    .map(str::to_owned)
            })
            .collect()
    }
}

#[derive(Clone, Default)]
pub struct FixedPathPackResourcesBuilder {
    roots: Vec<PackPath>,
    paths: BTreeMap<PackType, Vec<PackPath>>,
    namespaces: BTreeSet<String>,
    metadata: ResourceMetadata,
}

impl FixedPathPackResourcesBuilder {
    pub fn push_root_path(&mut self, path: impl Into<PackPath>) -> io::Result<()> {
        Self::push(&mut self.roots, path.into())
    }

    pub fn push_path_for_type(
        &mut self,
        kind: PackType,
        path: impl Into<PackPath>,
    ) -> io::Result<()> {
        Self::push(self.paths.entry(kind).or_default(), path.into())
    }

    fn push(paths: &mut Vec<PackPath>, path: PackPath) -> io::Result<()> {
        if path.exists() {
            if !path.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::NotADirectory,
                    "invalid fixed pack root",
                ));
            }
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        Ok(())
    }

    pub fn expose_namespaces(&mut self, namespaces: impl IntoIterator<Item = String>) {
        self.namespaces
            .extend(namespaces.into_iter().filter(|name| valid_namespace(name)));
    }
    pub fn set_metadata(&mut self, metadata: ResourceMetadata) {
        self.metadata = metadata;
    }
    pub fn build(self, location: PackLocationInfo) -> FixedPathPackResources {
        FixedPathPackResources {
            base: AbstractPackMetadataResources::new(location),
            config: self,
        }
    }
}

pub struct FixedPathPackResources {
    base: AbstractPackMetadataResources,
    config: FixedPathPackResourcesBuilder,
}

impl FixedPathPackResources {
    pub fn list_raw_paths(&self, kind: PackType, id: &ResourceId) -> Vec<PackPath> {
        if !valid_path(id.path()) {
            return Vec::new();
        }
        self.config
            .paths
            .get(&kind)
            .into_iter()
            .flatten()
            .rev()
            .filter_map(|path| path.join(id.namespace())?.join(id.path()))
            .collect()
    }
}

impl PackMetadataResources for FixedPathPackResources {
    fn location(&self) -> &PackLocationInfo {
        &self.base.location
    }
    fn get_root_resource(&self, path: &[&str]) -> Option<IoSupplier> {
        self.config
            .roots
            .iter()
            .rev()
            .find_map(|root| root_resource(root, path))
    }
    fn metadata(&self) -> io::Result<ResourceMetadata> {
        let file = self.base.metadata(self).unwrap_or_default();
        Ok(file.with_fallback(self.config.metadata.clone()))
    }
}

impl PackResources for FixedPathPackResources {
    fn get_resource(&self, kind: PackType, id: &ResourceId) -> Option<IoSupplier> {
        self.config
            .paths
            .get(&kind)?
            .iter()
            .rev()
            .find_map(|root| resource(root, id))
    }
    fn list_resources(
        &self,
        kind: PackType,
        namespace: &str,
        directory: &str,
        output: &mut ResourceOutput<'_>,
    ) {
        let mut resources = BTreeMap::new();
        for root in self.config.paths.get(&kind).into_iter().flatten().rev() {
            list_path(root, namespace, directory, &mut |id, supplier| {
                resources.entry(id).or_insert(supplier);
            });
        }
        resources
            .into_iter()
            .for_each(|(id, supplier)| output(id, supplier));
    }
    fn namespaces(&self, _kind: PackType) -> BTreeSet<String> {
        self.config.namespaces.clone()
    }
}

pub struct PathResourcesSupplier(pub PackPath);

impl super::repository::ResourcesSupplier for PathResourcesSupplier {
    fn open_metadata(&self, location: &PackLocationInfo) -> io::Result<PackHandle> {
        Ok(Arc::new(PathPackResources::new(
            location.clone(),
            self.0.clone(),
        )))
    }

    fn open_resources(
        &self,
        location: &PackLocationInfo,
        metadata: &super::repository::PackMetadata,
    ) -> io::Result<Vec<PackHandle>> {
        let primary = self.open_metadata(location)?;
        let overlays = metadata
            .overlays
            .iter()
            .filter(|name| super::metadata::valid_overlay_directory(name))
            .filter_map(|overlay| self.0.join(overlay))
            .map(|root| Arc::new(PathPackResources::new(location.clone(), root)) as PackHandle)
            .collect();
        Ok(vec![super::overlay::with_overlays(primary, overlays)])
    }
}
