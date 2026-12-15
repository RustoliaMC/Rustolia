use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

use super::{
    PackHandle, PackLocationInfo, PackMetadataResources, PackResources, PackType, ResourceId,
    ResourceOutput,
    resources::{IoSupplier, ResourceMetadata},
};

pub struct OverlayedPackResources {
    primary: PackHandle,
    stack: Vec<PackHandle>,
}

impl OverlayedPackResources {
    pub fn new(primary: PackHandle, mut overlays: Vec<PackHandle>) -> Self {
        overlays.reverse();
        overlays.push(primary.clone());
        Self {
            primary,
            stack: overlays,
        }
    }
}

pub(crate) fn with_overlays(primary: PackHandle, overlays: Vec<PackHandle>) -> PackHandle {
    if overlays.is_empty() {
        primary
    } else {
        Arc::new(OverlayedPackResources::new(primary, overlays))
    }
}

impl PackMetadataResources for OverlayedPackResources {
    fn location(&self) -> &PackLocationInfo {
        self.primary.location()
    }
    fn metadata(&self) -> io::Result<ResourceMetadata> {
        self.primary.metadata()
    }
    fn get_root_resource(&self, path: &[&str]) -> Option<IoSupplier> {
        self.primary.get_root_resource(path)
    }
    fn close(&self) {
        self.stack.iter().for_each(|pack| pack.close());
    }
}

impl PackResources for OverlayedPackResources {
    fn get_resource(&self, kind: PackType, id: &ResourceId) -> Option<IoSupplier> {
        self.stack
            .iter()
            .find_map(|pack| pack.get_resource(kind, id))
    }
    fn list_resources(
        &self,
        kind: PackType,
        namespace: &str,
        directory: &str,
        output: &mut ResourceOutput<'_>,
    ) {
        let mut files = BTreeMap::new();
        for pack in &self.stack {
            pack.list_resources(kind, namespace, directory, &mut |id, supplier| {
                files.entry(id).or_insert(supplier);
            });
        }
        files
            .into_iter()
            .for_each(|(id, supplier)| output(id, supplier));
    }
    fn namespaces(&self, kind: PackType) -> BTreeSet<String> {
        self.stack
            .iter()
            .flat_map(|pack| pack.namespaces(kind))
            .collect()
    }
}
