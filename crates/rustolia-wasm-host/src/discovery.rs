// SPDX-License-Identifier: GPL-3.0-only
//! Sidecars are operator-owned siblings, never read from guest-writable data.
use crate::{
    Host, abi,
    host_state::{child, validate},
};
use rustolia_plugin_api::PluginMeta;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use wasmtime::{
    Result, Store,
    component::{Component, Linker},
    ensure, format_err,
};

pub struct Candidate {
    pub(crate) metadata: PluginMeta,
    pub(crate) bytes: Vec<u8>,
}
impl Candidate {
    pub fn metadata(&self) -> &PluginMeta {
        &self.metadata
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar {
    name: String,
    version: String,
    api_version: String,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    depend: Vec<String>,
    #[serde(default)]
    soft_depend: Vec<String>,
    #[serde(default)]
    load_before: Vec<String>,
    folia_supported: bool,
}
macro_rules! metadata {
    ($ty:ty) => {
        impl From<$ty> for PluginMeta {
            fn from(m: $ty) -> Self {
                Self {
                    name: m.name,
                    version: m.version,
                    api_version: m.api_version,
                    authors: m.authors,
                    description: m.description,
                    depend: m.depend,
                    soft_depend: m.soft_depend,
                    load_before: m.load_before,
                    folia_supported: m.folia_supported,
                }
            }
        }
    };
}
metadata!(Sidecar);
metadata!(abi::types::PluginMeta);

impl Host {
    fn probe(&self, bytes: &[u8]) -> Result<PluginMeta> {
        let component = Component::from_binary(&self.0, bytes)?;
        let mut store = Store::new(&self.0, crate::HostState::probe());
        store.limiter(|state| &mut state.limits);
        store.set_fuel(crate::FUEL)?;
        let mut linker = Linker::new(&self.0);
        crate::link_wasi(&mut linker)?;
        linker.define_unknown_imports_as_traps(&component)?;
        let instance = linker.instantiate(&mut store, &component)?;
        let export =
            instance.get_typed_func::<(), (abi::types::PluginMeta,)>(&mut store, "metadata")?;
        let (metadata,) = export.call(&mut store, ())?;
        Ok(metadata.into())
    }

    /// Returns a deterministic activation order. A single component may use
    /// plugins/plugin.toml. For multiple components use <stem>.plugin.toml.
    pub fn discover(&self, root: &Path) -> Result<Vec<Candidate>> {
        let folder = child(&root.canonicalize()?, "plugins")?;
        let mut files = Vec::new();
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|e| e == "wasm")
            {
                files.push(entry.path())
            }
        }
        files.sort();
        let mut candidates = Vec::new();
        for path in &files {
            let bytes = fs::read(path)?;
            let mut sidecar = path.with_extension("plugin.toml");
            if !sidecar.try_exists()? && files.len() == 1 {
                sidecar = folder.join("plugin.toml")
            }
            let metadata: PluginMeta = if sidecar.try_exists()? {
                ensure!(sidecar.symlink_metadata()?.is_file(), "invalid sidecar");
                toml::from_str::<Sidecar>(&fs::read_to_string(sidecar)?)?.into()
            } else {
                self.probe(&bytes)?
            };
            ensure!(
                metadata.folia_supported,
                "{} does not declare Folia support",
                metadata.name
            );
            candidates.push(Candidate { metadata, bytes });
        }
        let order = resolve(candidates.iter().map(|c| &c.metadata))?;
        let mut by_name: BTreeMap<_, _> = candidates
            .into_iter()
            .map(|c| (c.metadata.name.clone(), c))
            .collect();
        order
            .into_iter()
            .map(|name| {
                by_name
                    .remove(&name)
                    .ok_or_else(|| format_err!("missing candidate {name}"))
            })
            .collect()
    }
}

/// Sort mandatory dependencies and all ordering constraints between installed
/// plugins. A missing optional peer contributes no edge.
pub fn resolve<'a>(plugins: impl IntoIterator<Item = &'a PluginMeta>) -> Result<Vec<String>> {
    let mut pending = BTreeMap::new();
    let mut names = BTreeSet::new();
    for m in plugins {
        validate(&m.name)?;
        ensure!(
            names.insert(m.name.to_ascii_lowercase()),
            "duplicate plugin {}",
            m.name
        );
        pending.insert(m.name.as_str(), m);
    }
    for m in pending.values() {
        for dep in &m.depend {
            ensure!(
                pending.contains_key(dep.as_str()),
                "{} missing dependency {dep}",
                m.name
            )
        }
    }
    let mut order = Vec::new();
    while !pending.is_empty() {
        let selected = pending
            .values()
            .copied()
            .find(|m| {
                m.depend
                    .iter()
                    .chain(&m.soft_depend)
                    .all(|dependency| !pending.contains_key(dependency.as_str()))
                    && pending
                        .values()
                        .all(|other| !other.load_before.contains(&m.name))
            })
            .ok_or_else(|| format_err!("circular dependency among {:?}", pending.keys()))?;
        pending.remove(selected.name.as_str());
        order.push(selected.name.clone());
    }
    Ok(order)
}
