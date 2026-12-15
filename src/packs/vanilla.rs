use std::{collections::BTreeSet, io, sync::Arc};

use super::{
    FixedPathPackResources, PackHandle, PackLocationInfo, PackType, ResourceId,
    path_pack::{FixedPathPackResourcesBuilder, PackPath},
    repository::{PackMetadata, ResourcesSupplier},
    resources::{FallbackResourceManager, ResourceMetadata},
};

#[derive(Clone)]
pub struct VanillaPackResources {
    full: Arc<FixedPathPackResources>,
    layers: Vec<PackHandle>,
}

impl VanillaPackResources {
    pub fn list_raw_paths(&self, kind: PackType, resource: &ResourceId) -> Vec<PackPath> {
        self.full.list_raw_paths(kind, resource)
    }
    pub fn full_resources(&self) -> PackHandle {
        self.full.clone()
    }
    pub fn as_resources_supplier(&self) -> Arc<dyn ResourcesSupplier> {
        Arc::new(self.clone())
    }
    pub fn as_resource_manager(&self) -> FallbackResourceManager {
        let mut manager = FallbackResourceManager::new(PackType::ClientResources, "minecraft");
        manager.push(self.full_resources(), None);
        manager
    }
}

impl ResourcesSupplier for VanillaPackResources {
    fn open_metadata(&self, _location: &PackLocationInfo) -> io::Result<PackHandle> {
        Ok(self.full_resources())
    }
    fn open_resources(
        &self,
        _location: &PackLocationInfo,
        _metadata: &PackMetadata,
    ) -> io::Result<Vec<PackHandle>> {
        Ok(self.layers.clone())
    }
}

pub struct VanillaPackResourcesBuilder {
    full: FixedPathPackResourcesBuilder,
    layers: Vec<FixedPathPackResourcesBuilder>,
    namespaces: BTreeSet<String>,
    metadata: ResourceMetadata,
}

impl Default for VanillaPackResourcesBuilder {
    fn default() -> Self {
        Self {
            full: FixedPathPackResourcesBuilder::default(),
            layers: vec![FixedPathPackResourcesBuilder::default()],
            namespaces: BTreeSet::new(),
            metadata: ResourceMetadata::default(),
        }
    }
}

impl VanillaPackResourcesBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_root_path(&mut self, path: impl Into<PackPath>) -> io::Result<&mut Self> {
        let path = path.into();
        self.full.push_root_path(path.clone())?;
        self.layers
            .last_mut()
            .expect("vanilla layer")
            .push_root_path(path)?;
        Ok(self)
    }

    pub fn push_path_for_type(
        &mut self,
        kind: PackType,
        path: impl Into<PackPath>,
    ) -> io::Result<&mut Self> {
        let path = path.into();
        self.full.push_path_for_type(kind, path.clone())?;
        self.layers
            .last_mut()
            .expect("vanilla layer")
            .push_path_for_type(kind, path)?;
        Ok(self)
    }

    pub fn push_universal_path(&mut self, path: impl Into<PackPath>) -> io::Result<&mut Self> {
        let path = path.into();
        self.push_root_path(path.clone())?;
        for kind in PackType::ALL {
            if let Some(path) = path.join(kind.directory()) {
                self.push_path_for_type(kind, path)?;
            }
        }
        Ok(self)
    }

    pub fn push_asset_path(
        &mut self,
        kind: PackType,
        path: impl Into<PackPath>,
    ) -> io::Result<&mut Self> {
        let path = path.into();
        self.push_root_path(path.clone())?
            .push_path_for_type(kind, path)
    }

    /// Register resolved classpath roots. A jar mounted as LinkFS uses the same interface.
    pub fn push_classpath_resources(
        &mut self,
        kind: PackType,
        roots: impl IntoIterator<Item = PackPath>,
    ) -> io::Result<&mut Self> {
        for root in roots {
            if let Some(parent) = root.parent() {
                self.push_root_path(parent)?;
            }
            self.push_path_for_type(kind, root)?;
        }
        Ok(self)
    }

    /// Register jar roots selected by their .mcassetsroot probes.
    pub fn push_jar_resources(
        &mut self,
        roots: impl IntoIterator<Item = (PackType, PackPath)>,
    ) -> io::Result<&mut Self> {
        for (kind, root) in roots {
            if root
                .join(".mcassetsroot")
                .is_some_and(|probe| probe.exists())
            {
                self.push_classpath_resources(kind, [root])?;
            }
        }
        Ok(self)
    }

    pub fn apply_development_config(&mut self, configure: impl FnOnce(&mut Self)) -> &mut Self {
        configure(self);
        self
    }

    pub fn set_metadata(&mut self, metadata: ResourceMetadata) -> &mut Self {
        self.metadata = metadata.clone();
        self.full.set_metadata(metadata.clone());
        for layer in &mut self.layers {
            layer.set_metadata(metadata.clone());
        }
        self
    }

    pub fn expose_namespaces(
        &mut self,
        namespaces: impl IntoIterator<Item = impl Into<String>>,
    ) -> &mut Self {
        let namespaces: Vec<_> = namespaces.into_iter().map(Into::into).collect();
        self.namespaces.extend(namespaces.iter().cloned());
        self.full.expose_namespaces(namespaces.iter().cloned());
        for layer in &mut self.layers {
            layer.expose_namespaces(namespaces.iter().cloned());
        }
        self
    }

    pub fn push_layer(&mut self) -> &mut Self {
        let mut layer = FixedPathPackResourcesBuilder::default();
        layer.set_metadata(self.metadata.clone());
        layer.expose_namespaces(self.namespaces.iter().cloned());
        self.layers.push(layer);
        self
    }

    pub fn build(self, location: PackLocationInfo) -> VanillaPackResources {
        VanillaPackResources {
            full: Arc::new(self.full.build(location.clone())),
            layers: self
                .layers
                .into_iter()
                .map(|layer| Arc::new(layer.build(location.clone())) as PackHandle)
                .collect(),
        }
    }
}
