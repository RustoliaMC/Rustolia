use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

use super::{IoSupplier, Resource, ResourceFilterSection};
use crate::packs::{Filter, PackHandle, PackType, ResourceId};

pub type ResourceMap = BTreeMap<ResourceId, Resource>;
pub type ResourceStacks = BTreeMap<ResourceId, Vec<Resource>>;
pub type Selector<'a> = dyn Fn(&ResourceId) -> bool + 'a;

pub trait ResourceProvider: Send + Sync {
    fn get_resource(&self, id: &ResourceId) -> Option<Resource>;

    fn get_resource_or_error(&self, id: &ResourceId) -> io::Result<Resource> {
        self.get_resource(id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, id.to_string()))
    }
    fn open(&self, id: &ResourceId) -> io::Result<Box<dyn io::Read + Send>> {
        self.get_resource_or_error(id)?.open()
    }
    fn open_as_reader(
        &self,
        id: &ResourceId,
    ) -> io::Result<io::BufReader<Box<dyn io::Read + Send>>> {
        self.get_resource_or_error(id)?.open_as_reader()
    }
}

impl ResourceProvider for BTreeMap<ResourceId, (PackHandle, IoSupplier)> {
    fn get_resource(&self, id: &ResourceId) -> Option<Resource> {
        let (source, data) = self.get(id)?;
        Some(Resource::new(source.clone(), data.clone(), None))
    }
}

pub trait ResourceManager: ResourceProvider {
    fn namespaces(&self) -> BTreeSet<String>;
    fn get_resource_stack(&self, id: &ResourceId) -> Vec<Resource>;
    fn list_resources(&self, directory: &str, selector: &Selector<'_>) -> io::Result<ResourceMap>;
    fn list_resource_stacks(
        &self,
        directory: &str,
        selector: &Selector<'_>,
    ) -> io::Result<ResourceStacks>;
    fn list_packs(&self) -> Vec<PackHandle>;
}

/// The empty resource manager and provider.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyResourceManager;

impl ResourceProvider for EmptyResourceManager {
    fn get_resource(&self, _id: &ResourceId) -> Option<Resource> {
        None
    }
}

impl ResourceManager for EmptyResourceManager {
    fn namespaces(&self) -> BTreeSet<String> {
        BTreeSet::new()
    }
    fn get_resource_stack(&self, _id: &ResourceId) -> Vec<Resource> {
        Vec::new()
    }
    fn list_resources(
        &self,
        _directory: &str,
        _selector: &Selector<'_>,
    ) -> io::Result<ResourceMap> {
        Ok(BTreeMap::new())
    }
    fn list_resource_stacks(
        &self,
        _directory: &str,
        _selector: &Selector<'_>,
    ) -> io::Result<ResourceStacks> {
        Ok(BTreeMap::new())
    }
    fn list_packs(&self) -> Vec<PackHandle> {
        Vec::new()
    }
}

pub trait CloseableResourceManager: ResourceManager {
    fn close(&self);
}

struct PackEntry {
    _name: String,
    pack: Option<PackHandle>,
    filter: Option<Filter>,
}

impl PackEntry {
    fn filters(&self, id: &ResourceId) -> bool {
        self.filter.as_ref().is_some_and(|filter| filter(id))
    }
}

pub struct FallbackResourceManager {
    entries: Vec<PackEntry>,
    kind: PackType,
    namespace: String,
}

impl FallbackResourceManager {
    pub fn new(kind: PackType, namespace: impl Into<String>) -> Self {
        Self {
            entries: Vec::new(),
            kind,
            namespace: namespace.into(),
        }
    }
    pub fn push(&mut self, pack: PackHandle, filter: Option<Filter>) {
        self.entries.push(PackEntry {
            _name: pack.pack_id().into(),
            pack: Some(pack),
            filter,
        });
    }
    pub fn push_filter_only(&mut self, name: impl Into<String>, filter: Filter) {
        self.entries.push(PackEntry {
            _name: name.into(),
            pack: None,
            filter: Some(filter),
        });
    }

    fn metadata_from_layers(&self, id: &ResourceId, first: usize) -> Option<IoSupplier> {
        for layer in self.entries[first..].iter().rev() {
            if let Some(metadata) = layer
                .pack
                .as_ref()
                .and_then(|pack| pack.get_resource(self.kind, id))
            {
                return Some(metadata);
            }
            if layer.filters(id) {
                break;
            }
        }
        None
    }
}

impl ResourceProvider for FallbackResourceManager {
    fn get_resource(&self, id: &ResourceId) -> Option<Resource> {
        for (index, entry) in self.entries.iter().enumerate().rev() {
            if let Some(pack) = &entry.pack
                && let Some(data) = pack.get_resource(self.kind, id)
            {
                return Some(Resource::new(
                    pack.clone(),
                    data,
                    self.metadata_from_layers(&id.metadata_id(), index),
                ));
            }
            if entry.filters(id) {
                break;
            }
        }
        None
    }
}

struct Listed {
    pack: PackHandle,
    data: IoSupplier,
    layer: usize,
}

#[derive(Default)]
struct EntryStack {
    files: Vec<Listed>,
    metadata: Vec<(PackHandle, IoSupplier)>,
}

impl ResourceManager for FallbackResourceManager {
    fn namespaces(&self) -> BTreeSet<String> {
        BTreeSet::from([self.namespace.clone()])
    }

    fn get_resource_stack(&self, id: &ResourceId) -> Vec<Resource> {
        let meta_id = id.metadata_id();
        let mut metadata_filtered = false;
        let mut result = Vec::new();
        for entry in self.entries.iter().rev() {
            if let Some(pack) = &entry.pack
                && let Some(data) = pack.get_resource(self.kind, id)
            {
                let meta = if metadata_filtered {
                    None
                } else {
                    pack.get_resource(self.kind, &meta_id)
                };
                result.push(Resource::new(pack.clone(), data, meta));
            }
            if entry.filters(id) {
                break;
            }
            metadata_filtered |= entry.filters(&meta_id);
        }
        result.reverse();
        result
    }

    fn list_resources(&self, directory: &str, selector: &Selector<'_>) -> io::Result<ResourceMap> {
        let mut files = BTreeMap::new();
        let mut metadata = BTreeMap::new();
        for (layer, entry) in self.entries.iter().enumerate() {
            files.retain(|id, _| !entry.filters(id));
            metadata.retain(|id, _| !entry.filters(id));
            if let Some(pack) = &entry.pack {
                pack.list_resources(self.kind, &self.namespace, directory, &mut |id, data| {
                    let listed = Listed {
                        pack: pack.clone(),
                        data,
                        layer,
                    };
                    if let Some(file_id) = id.from_metadata_id() {
                        if selector(&file_id) {
                            metadata.insert(id, listed);
                        }
                    } else if selector(&id) {
                        files.insert(id, listed);
                    }
                });
            }
        }
        Ok(files
            .into_iter()
            .map(|(id, file)| {
                let meta = metadata
                    .remove(&id.metadata_id())
                    .filter(|meta| meta.layer >= file.layer)
                    .map(|meta| meta.data);
                (id, Resource::new(file.pack, file.data, meta))
            })
            .collect())
    }

    fn list_resource_stacks(
        &self,
        directory: &str,
        selector: &Selector<'_>,
    ) -> io::Result<ResourceStacks> {
        let mut stacks = BTreeMap::<ResourceId, EntryStack>::new();
        for (layer, entry) in self.entries.iter().enumerate() {
            for (id, stack) in &mut stacks {
                if entry.filters(id) {
                    stack.files.clear();
                } else if entry.filters(&id.metadata_id()) {
                    stack.metadata.clear();
                }
            }
            if let Some(pack) = &entry.pack {
                pack.list_resources(self.kind, &self.namespace, directory, &mut |id, data| {
                    if let Some(file_id) = id.from_metadata_id() {
                        if selector(&file_id) {
                            let metadata = &mut stacks.entry(file_id).or_default().metadata;
                            if let Some((_, existing)) = metadata
                                .iter_mut()
                                .find(|(source, _)| Arc::ptr_eq(source, pack))
                            {
                                *existing = data;
                            } else {
                                metadata.push((pack.clone(), data));
                            }
                        }
                    } else if selector(&id) {
                        stacks.entry(id).or_default().files.push(Listed {
                            pack: pack.clone(),
                            data,
                            layer,
                        });
                    }
                });
            }
        }
        Ok(stacks
            .into_iter()
            .filter(|(_, stack)| !stack.files.is_empty())
            .map(|(id, stack)| {
                let resources = stack
                    .files
                    .into_iter()
                    .map(|file| {
                        let metadata = stack
                            .metadata
                            .iter()
                            .find(|(source, _)| Arc::ptr_eq(source, &file.pack))
                            .map(|(_, data)| data.clone());
                        Resource::new(file.pack, file.data, metadata)
                    })
                    .collect();
                (id, resources)
            })
            .collect())
    }

    fn list_packs(&self) -> Vec<PackHandle> {
        self.entries
            .iter()
            .filter_map(|entry| entry.pack.clone())
            .collect()
    }
}

pub struct MultiPackResourceManager {
    managers: BTreeMap<String, FallbackResourceManager>,
    packs: Vec<PackHandle>,
}

impl MultiPackResourceManager {
    pub fn new(kind: PackType, packs: Vec<PackHandle>) -> Self {
        let provided: Vec<_> = packs.iter().map(|pack| pack.namespaces(kind)).collect();
        let namespaces: BTreeSet<_> = provided.iter().flatten().cloned().collect();
        let mut managers = BTreeMap::<String, FallbackResourceManager>::new();
        for (pack, provided) in packs.iter().zip(provided) {
            let section = pack
                .metadata()
                .and_then(|meta| ResourceFilterSection::TYPE.read(&meta))
                .ok()
                .flatten()
                .map(Arc::new);
            for namespace in &namespaces {
                let filter = section
                    .as_ref()
                    .filter(|section| section.is_namespace_filtered(namespace))
                    .map(|section| {
                        let section = section.clone();
                        Arc::new(move |id: &ResourceId| section.is_path_filtered(id.path()))
                            as Filter
                    });
                if provided.contains(namespace) || filter.is_some() {
                    let manager = managers
                        .entry(namespace.clone())
                        .or_insert_with(|| FallbackResourceManager::new(kind, namespace.clone()));
                    if provided.contains(namespace) {
                        manager.push(pack.clone(), filter);
                    } else if let Some(filter) = filter {
                        manager.push_filter_only(pack.pack_id(), filter);
                    }
                }
            }
        }
        Self { managers, packs }
    }
}

impl ResourceProvider for MultiPackResourceManager {
    fn get_resource(&self, id: &ResourceId) -> Option<Resource> {
        self.managers.get(id.namespace())?.get_resource(id)
    }
}

fn check_directory(directory: &str) -> io::Result<()> {
    if directory.ends_with('/') {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("trailing slash in resource directory {directory}"),
        ))
    } else {
        Ok(())
    }
}

impl ResourceManager for MultiPackResourceManager {
    fn namespaces(&self) -> BTreeSet<String> {
        self.managers.keys().cloned().collect()
    }
    fn get_resource_stack(&self, id: &ResourceId) -> Vec<Resource> {
        self.managers
            .get(id.namespace())
            .map_or_else(Vec::new, |manager| manager.get_resource_stack(id))
    }
    fn list_resources(&self, directory: &str, selector: &Selector<'_>) -> io::Result<ResourceMap> {
        check_directory(directory)?;
        let mut result = BTreeMap::new();
        for manager in self.managers.values() {
            result.extend(manager.list_resources(directory, selector)?);
        }
        Ok(result)
    }
    fn list_resource_stacks(
        &self,
        directory: &str,
        selector: &Selector<'_>,
    ) -> io::Result<ResourceStacks> {
        check_directory(directory)?;
        let mut result = BTreeMap::new();
        for manager in self.managers.values() {
            result.extend(manager.list_resource_stacks(directory, selector)?);
        }
        Ok(result)
    }
    fn list_packs(&self) -> Vec<PackHandle> {
        self.packs.clone()
    }
}

impl CloseableResourceManager for MultiPackResourceManager {
    fn close(&self) {
        self.packs.iter().for_each(|pack| pack.close());
    }
}
