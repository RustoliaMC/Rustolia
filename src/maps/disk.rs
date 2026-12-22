//! SavedDataStorage's map namespace. Validate all directory components
//! before opening a nested file, including after a cache eviction.
use crate::level::{check_directory, read_nbt_file, saved::lab_is_copy};
use crate::nbt::{Compound, Limits, checked_gzip};
use crate::protocol::invalid;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

pub(super) const INDEX: &str = "last_id.dat";

fn directory(root: &Path, create: bool) -> io::Result<PathBuf> {
    check_directory(root)?;
    let mut path = root.to_owned();
    for name in ["data", "minecraft", "maps"] {
        path.push(name);
        if create {
            match fs::create_dir(&path) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
        }
        check_directory(&path)?;
    }
    Ok(path)
}

// Reserve ids even when the corresponding map is malformed. Reading all
// saved pixel arrays at startup would be costly for large copied worlds.
pub(super) fn scan(root: &Path, mut found: impl FnMut(i32)) -> io::Result<()> {
    let dir = match directory(root, false) {
        Ok(dir) => dir,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for file in fs::read_dir(dir)? {
        let file = file?;
        let name = file.file_name();
        let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(".dat")) else {
            continue;
        };
        if let Ok(id) = stem.parse::<i32>()
            && stem == id.to_string()
        {
            if !file.file_type()?.is_file() {
                return Err(invalid("expected a regular saved map file"));
            }
            found(id);
        }
    }
    Ok(())
}

pub(super) fn read(root: &Path, name: &str) -> io::Result<Option<Compound>> {
    let read = || {
        let path = directory(root, false)?.join(name);
        read_nbt_file(&path, Limits::default(), false)
    };
    match read() {
        Ok(root) => Ok(Some(root)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Current data for decoding, with the original document when conversion was needed.
pub(super) fn read_upgraded(
    root: &Path,
    name: &str,
) -> io::Result<Option<(Compound, Option<Compound>)>> {
    let Some(raw) = read(root, name)? else {
        return Ok(None);
    };
    if raw.get("DataVersion") == Some(&crate::nbt::Tag::Int(crate::chunk::DATA_VERSION)) {
        return Ok(Some((raw, None)));
    }
    let current = crate::level::upgrade::upgrade_saved_in_memory(
        &root.join("data/minecraft/maps").join(name),
        raw.clone(),
    )?;
    Ok(Some((current, Some(raw))))
}

// The caller serializes all writes and holds the session lock. Verify the
// live file still matches the last successful save before replacing it.
pub(super) fn write(
    root: &Path,
    name: &str,
    previous: Option<&Compound>,
    next: &Compound,
) -> io::Result<()> {
    lab_is_copy(root)?;
    let dir = directory(root, true)?;
    let bytes = checked_gzip(next, Limits::default())?;
    let mut stage = NamedTempFile::new_in(&dir)?;
    stage.write_all(&bytes)?;
    stage.as_file().sync_all()?;
    let current = read(root, name)?;
    let path = dir.join(name);
    if current.as_ref() == previous {
        if previous.is_some() {
            stage.persist(path)?;
        } else {
            stage.persist_noclobber(path)?;
        }
    } else if current.as_ref() != Some(next) {
        return Err(invalid("saved map changed during play"));
    }
    // A retry after a failed directory sync may find next already installed.
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}
