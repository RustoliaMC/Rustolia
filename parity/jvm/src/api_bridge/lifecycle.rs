//! Descriptor validation and dependency ordering before Java class loading.

use std::{collections::HashMap, path::PathBuf};

use rustolia::bukkit_api_core::plugin::{InvalidDescriptionException, PluginDescriptionFile};
use rustolia::paper_plugin_lifecycle::{
    dependency::{self, CyclePolicy, DependencyCycle, LoadPlan, LoadingStrategy},
    host::{PluginHost, ProviderId},
    metadata::{DependencyPhase, EnablePhase, MetadataError, PluginKind, PluginMeta},
    source::PluginSource,
    storage::{EnterReport, Entrypoint, Failure, PluginRegistry, RegistryError},
};

#[derive(Debug)]
pub enum ManifestError {
    Metadata(MetadataError),
    Bukkit(InvalidDescriptionException),
}

#[derive(Debug)]
pub struct Manifest {
    meta: PluginMeta,
    bukkit: Option<PluginDescriptionFile>,
}

impl Manifest {
    pub fn read(paper: Option<&str>, bukkit: Option<&str>) -> Result<Self, ManifestError> {
        let meta = PluginMeta::from_descriptors(paper, bukkit).map_err(ManifestError::Metadata)?;
        meta.validate_for_canvas()
            .map_err(ManifestError::Metadata)?;
        let bukkit = match (meta.kind(), bukkit) {
            (PluginKind::Spigot, Some(yaml)) => {
                let descriptor =
                    PluginDescriptionFile::from_yaml(yaml).map_err(ManifestError::Bukkit)?;
                if !descriptor.folia_supported {
                    return Err(ManifestError::Metadata(MetadataError::UnsupportedFolia(
                        meta.name().to_owned(),
                    )));
                }
                Some(descriptor)
            }
            _ => None,
        };
        Ok(Self { meta, bukkit })
    }

    pub fn metadata(&self) -> &PluginMeta {
        &self.meta
    }

    pub fn bukkit_description(&self) -> Option<&PluginDescriptionFile> {
        self.bukkit.as_ref()
    }
}

pub fn resolve_legacy_dependency_names(candidates: &mut [Manifest]) {
    if !candidates
        .iter()
        .all(|manifest| manifest.meta.kind() == PluginKind::Spigot)
    {
        return;
    }
    // PluginSet looks up Bukkit dependencies by name or alias, ignoring case.
    let names: HashMap<_, _> = candidates
        .iter()
        .flat_map(|manifest| {
            let meta = &manifest.meta;
            std::iter::once(meta.name()).chain(meta.provides.iter().map(String::as_str))
        })
        .map(|name| (name.to_lowercase(), name.to_owned()))
        .collect();
    for manifest in candidates {
        manifest
            .meta
            .resolve_server_dependency_names(|name| names.get(&name.to_lowercase()).cloned());
    }
}

pub fn load_plan<'a>(
    candidates: &'a [Manifest],
    existing: &[Manifest],
    phase: DependencyPhase,
) -> Result<LoadPlan<'a>, DependencyCycle> {
    dependency::resolve(
        &candidates
            .iter()
            .map(Manifest::metadata)
            .collect::<Vec<_>>(),
        &existing.iter().map(Manifest::metadata).collect::<Vec<_>>(),
        phase,
        if candidates
            .iter()
            .chain(existing)
            .all(|manifest| manifest.metadata().kind() == PluginKind::Spigot)
        {
            LoadingStrategy::Legacy
        } else {
            LoadingStrategy::Modern
        },
        CyclePolicy::Reject,
    )
}

/// The launcher owns this lifecycle on its startup thread. It passes the JVM
/// adapter directly to each phase, so callbacks run outside the session lock.
pub struct Lifecycle {
    registry: PluginRegistry,
}

impl Lifecycle {
    pub fn new(directory: impl Into<PathBuf>, strategy: LoadingStrategy) -> Self {
        Self {
            registry: PluginRegistry::new(directory)
                .with_loading_policy(strategy, CyclePolicy::Reject),
        }
    }

    pub fn register(
        &mut self,
        source: PathBuf,
        manifest: Manifest,
    ) -> Result<ProviderId, RegistryError> {
        self.registry.register(PluginSource {
            path: source,
            meta: manifest.meta,
        })
    }

    pub fn enter(
        &mut self,
        phase: Entrypoint,
        host: &mut impl PluginHost,
    ) -> Result<EnterReport, RegistryError> {
        self.registry.enter(phase, host)
    }

    pub fn enable(&mut self, phase: EnablePhase, host: &mut impl PluginHost) -> Vec<Failure> {
        self.registry.enable_phase(phase, host)
    }

    pub fn shutdown(&mut self, host: &mut impl PluginHost, stopping: bool) -> Vec<Failure> {
        self.registry.shutdown(host, stopping)
    }
}
