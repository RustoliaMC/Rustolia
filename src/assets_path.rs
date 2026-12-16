//! Locate runtime snapshots from either a distribution or a developer checkout.
use std::path::{Path, PathBuf};

pub(crate) fn executable_directory() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// Resolve a snapshot named by its checkout path (target/registry/...).
/// A packaged directory may contain snapshots directly or under registry/.
pub fn resolve(snapshot: &str) -> PathBuf {
    let relative = Path::new(snapshot)
        .strip_prefix("target")
        .expect("snapshot path under target");
    let filename = relative.file_name().expect("snapshot filename");
    let executable = executable_directory();
    let installed = [
        std::env::var_os("RUSTOLIA_DATA_DIR").map(PathBuf::from),
        executable.as_ref().map(|dir| dir.join("data")),
        executable.as_ref().map(|dir| dir.join("target")),
    ];
    installed
        .into_iter()
        .flatten()
        .flat_map(|dir| [dir.join(filename), dir.join(relative)])
        .chain([PathBuf::from(snapshot)])
        .find(|path| path.is_file())
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join(snapshot))
}
