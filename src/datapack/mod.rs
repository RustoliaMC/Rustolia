//! Load world data packs using the pinned server data format and pack order.

mod archive;
mod overlay;

pub use overlay::DataPackOverlay;

use crate::packs::{
    FilePackResources, PackHandle, PackLocationInfo, PackType, PathPackResources,
    metadata::pack::PackMetadataSection, repository::PackSource,
};
use overlay::Layer;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::Path,
    sync::Arc,
};

const KIND: PackType = PackType::ServerData;
pub const MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PACK_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OVERLAY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_RESOURCES: usize = 65_535;
const RESOURCE_DIRECTORIES: [&str; 5] = ["recipe", "loot_table", "tags", "function", "predicate"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackDiagnosticKind {
    Missing,
    InvalidArchive,
    InvalidMetadata,
    IncompatibleFormat,
    InvalidResource,
}

#[derive(Debug)]
pub struct PackDiagnostic {
    pub pack_id: String,
    pub kind: PackDiagnosticKind,
    pub resource: Option<String>,
    pub error: io::Error,
}

#[derive(Debug)]
pub struct DataPackLoad {
    pub overlay: DataPackOverlay,
    /// Low to high priority, using the IDs stored in the world's data pack settings.
    pub enabled: Vec<String>,
    pub diagnostics: Vec<PackDiagnostic>,
}

impl DataPackLoad {
    pub(crate) fn summary(&self) -> String {
        let mut message = format!(
            "Enabled data packs ({}): {}\nOverlay: {}",
            self.enabled.len(),
            self.enabled.join(", "),
            self.overlay.summary()
        );
        for diagnostic in &self.diagnostics {
            use std::fmt::Write;
            let resource = diagnostic.resource.as_deref().unwrap_or("pack");
            let _ = write!(
                message,
                "\nRejected {:?} ({:?}, {resource}): {}",
                diagnostic.pack_id, diagnostic.kind, diagnostic.error
            );
        }
        message
    }
}

impl DataPackOverlay {
    /// Load the built-in pack first, then the selected packs in order. Newly
    /// discovered world packs follow in ID order unless listed as disabled.
    /// Disabled takes precedence if the same ID appears in both lists.
    pub fn discover(
        world: impl AsRef<Path>,
        enabled: &[String],
        disabled: &[String],
    ) -> io::Result<DataPackLoad> {
        let mut overlay = Self::vanilla();
        let mut available = BTreeMap::new();
        let directory = world.as_ref().join("datapacks");
        match fs::read_dir(&directory) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    let kind = entry.file_type()?;
                    let name = entry.file_name();
                    let Some(name) = name.to_str() else { continue };
                    if kind.is_dir() || (kind.is_file() && name.ends_with(".zip")) {
                        available.insert(format!("file/{name}"), (entry.path(), kind.is_file()));
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        let canonical = |id: &str| {
            if id == "vanilla" || id.starts_with("file/") {
                id.to_owned()
            } else {
                format!("file/{id}")
            }
        };
        let disabled = disabled
            .iter()
            .map(|id| canonical(id))
            .collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::from(["vanilla".to_owned()]);
        let mut selected = vec!["vanilla".to_owned()];
        let mut diagnostics = Vec::new();
        let mut remaining = MAX_OVERLAY_BYTES;
        for id in enabled
            .iter()
            .map(|id| canonical(id))
            .chain(available.keys().cloned())
        {
            if disabled.contains(&id) || !seen.insert(id.clone()) {
                continue;
            }
            let result = if let Some((path, zip)) = available.get(&id) {
                read_pack(&id, path, *zip, remaining)
            } else {
                Err(diagnostic(
                    &id,
                    PackDiagnosticKind::Missing,
                    None,
                    io::Error::new(io::ErrorKind::NotFound, "enabled data pack was not found"),
                ))
            };
            match result {
                Ok((layer, bytes)) => {
                    remaining -= bytes;
                    overlay.apply(layer);
                    selected.push(id);
                }
                Err(error) => diagnostics.push(error),
            }
        }
        Ok(DataPackLoad {
            overlay,
            enabled: selected,
            diagnostics,
        })
    }
}

fn read_pack(
    id: &str,
    path: &Path,
    zip: bool,
    budget: u64,
) -> Result<(Layer, u64), PackDiagnostic> {
    let location = PackLocationInfo {
        id: id.to_owned(),
        title: Value::String(id.to_owned()),
        source: PackSource::World,
        known_pack_info: None,
    };
    let pack: PackHandle = if zip {
        let result = archive::audit(path).and_then(|()| FilePackResources::new(location, path));
        Arc::new(
            result
                .map_err(|error| diagnostic(id, PackDiagnosticKind::InvalidArchive, None, error))?,
        )
    } else {
        let check = || {
            if !path.join("pack.mcmeta").symlink_metadata()?.is_file() {
                return Err(invalid("pack.mcmeta must be a regular file"));
            }
            Ok(())
        };
        check().map_err(|error| {
            diagnostic(
                id,
                PackDiagnosticKind::InvalidMetadata,
                Some("pack.mcmeta".into()),
                error,
            )
        })?;
        check_data_directory(path).map_err(|error| {
            diagnostic(
                id,
                PackDiagnosticKind::InvalidResource,
                Some("data".into()),
                error,
            )
        })?;
        Arc::new(PathPackResources::new(location, path.to_owned()))
    };

    let limit = budget.min(MAX_PACK_BYTES);
    let metadata = || {
        let supplier = pack
            .get_root_resource(&["pack.mcmeta"])
            .ok_or_else(|| invalid("missing pack.mcmeta"))?;
        let bytes = read_bounded(supplier.get()?, limit.min(MAX_ENTRY_BYTES))?;
        let value: Value = serde_json::from_slice(&bytes)?;
        let section = PackMetadataSection::parse(&value["pack"], KIND)?;
        Ok((section, bytes.len() as u64))
    };
    let (metadata, mut bytes) = metadata().map_err(|error| {
        diagnostic(
            id,
            PackDiagnosticKind::InvalidMetadata,
            Some("pack.mcmeta".into()),
            error,
        )
    })?;
    if !metadata.supported_formats.contains(KIND.format()) {
        return Err(diagnostic(
            id,
            PackDiagnosticKind::IncompatibleFormat,
            Some("pack.mcmeta".into()),
            invalid(format!(
                "pack format {} is outside {} through {}",
                KIND.format(),
                metadata.supported_formats.min,
                metadata.supported_formats.max
            )),
        ));
    }

    let mut layer = Layer::default();
    let mut count = 0;
    for namespace in pack.namespaces(KIND) {
        for directory in RESOURCE_DIRECTORIES {
            let mut result = Ok(());
            pack.list_resources(KIND, &namespace, directory, &mut |resource, supplier| {
                if result.is_err() {
                    return;
                }
                let path = resource.path();
                let extension = if directory == "function" {
                    ".mcfunction"
                } else {
                    ".json"
                };
                if !path.ends_with(extension) {
                    return;
                }
                count += 1;
                let mut load = || {
                    if count > MAX_RESOURCES {
                        return Err(invalid("too many resources in data pack"));
                    }
                    let data = read_bounded(supplier.get()?, MAX_ENTRY_BYTES.min(limit - bytes))?;
                    bytes += data.len() as u64;
                    layer.insert(resource.namespace(), path, &data)
                };
                result = load().map_err(|error| {
                    diagnostic(
                        id,
                        PackDiagnosticKind::InvalidResource,
                        Some(resource.to_string()),
                        error,
                    )
                });
            });
            result?;
        }
    }
    Ok((layer, bytes))
}

fn check_data_directory(root: &Path) -> io::Result<()> {
    let data = root.join(KIND.directory());
    match data.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(invalid("pack data must be a regular directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(data)? {
        if entry?.file_type()?.is_symlink() {
            return Err(invalid("symlink in pack namespace directory"));
        }
    }
    Ok(())
}

fn read_bounded(reader: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("data pack decompressed size limit exceeded"));
    }
    Ok(bytes)
}

fn diagnostic(
    pack_id: &str,
    kind: PackDiagnosticKind,
    resource: Option<String>,
    error: io::Error,
) -> PackDiagnostic {
    PackDiagnostic {
        pack_id: pack_id.to_owned(),
        kind,
        resource,
        error,
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_reads_probe_one_byte_beyond_the_limit() {
        assert_eq!(read_bounded(&b"abc"[..], 3).unwrap(), b"abc");
        assert!(read_bounded(&b"abcd"[..], 3).is_err());
    }
}
