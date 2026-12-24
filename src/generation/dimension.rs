//! Additional dimensions of a disposable generated world. Bind each
//! directory to the Overworld seed and to its original placement profile.
use super::{BiomePreset, Generator, Stage};
use crate::level::{self, BuiltinDimension, Dimension};
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::Path;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

fn seed_record(directory: &Path) -> io::Result<Vec<u8>> {
    if level::saved::lab_is_copy(directory)? || directory.join("rustolia.flat").try_exists()? {
        return Err(invalid("expected a generated disposable world"));
    }
    let mut bytes = Vec::new();
    level::open_regular(&directory.join("terrain.seed"), false)?
        .take(super::PROFILE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Never create a directory for an unrecognized parent save or traverse a
/// symbolic link between the world directory and the dimension root.
pub(crate) fn directory(
    root: &Path,
    id: BuiltinDimension,
    create_for_seed: Option<i64>,
) -> io::Result<(Dimension, i64)> {
    directory_by_key(root, id.id(), create_for_seed)
}

pub(crate) fn directory_by_key(
    root: &Path,
    id: &str,
    create_for_seed: Option<i64>,
) -> io::Result<(Dimension, i64)> {
    if id == BuiltinDimension::Overworld.id() {
        return Err(invalid("expected an additional generated dimension"));
    }
    let seed = super::preview_seed(&seed_record(root)?)?;
    if create_for_seed.is_some_and(|requested| seed != requested) {
        return Err(invalid("dimension seed differs from overworld"));
    }
    let path = level::dimension_path(root, id)?;
    let mut dir = root.to_owned();
    for part in path.strip_prefix(root).unwrap() {
        dir.push(part);
        if create_for_seed.is_some() {
            match fs::create_dir(&dir) {
                Ok(()) => continue,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e),
            }
        }
        level::check_directory(&dir)?;
    }
    Ok((
        Dimension {
            path,
            id: id.to_owned(),
        },
        seed,
    ))
}

fn profile(id: BuiltinDimension, structures: bool) -> (BiomePreset, Stage) {
    match (id, structures) {
        (BuiltinDimension::Nether, true) => (BiomePreset::Nether, Stage::Bastions),
        (BuiltinDimension::Nether, false) => (BiomePreset::Nether, Stage::NetherTerrain),
        (BuiltinDimension::End, true) => (BiomePreset::End, Stage::EndCities),
        (BuiltinDimension::End, false) => (BiomePreset::End, Stage::EndFeatures),
        (BuiltinDimension::Overworld, _) => unreachable!(),
    }
}

pub(crate) fn read_profile(path: &Path, id: BuiltinDimension, seed: i64) -> io::Result<bool> {
    let record = seed_record(path)?;
    for structures in [false, true] {
        let (preset, stage) = profile(id, structures);
        if stage.metadata_for(preset, seed).as_bytes() == record {
            return Ok(structures);
        }
    }
    Err(invalid("incompatible dimension seed or generator profile"))
}

impl Generator {
    pub(crate) fn dimension_profile(self, structures: bool) -> io::Result<Self> {
        let (_, stage) = profile(self.dimension(), structures);
        self.with_stage(stage)
    }

    pub(crate) fn dimension_registry(&self) -> &crate::registry::RegistrySnapshot {
        &self.registry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_roots_require_matching_terrain_and_real_directories() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let id = BuiltinDimension::Nether;
        let open = |seed| directory(root, id, Some(seed));
        assert!(open(1).is_err());
        fs::write(root.join("rustolia.terrain"), super::super::MARKER)?;
        fs::write(root.join("terrain.seed"), Stage::Treasure.metadata(1))?;
        assert!(open(2).is_err());
        assert!(!root.join("dimensions").exists());
        #[cfg(unix)]
        {
            let other = tempfile::tempdir()?;
            std::os::unix::fs::symlink(other.path(), root.join("dimensions"))?;
            assert!(open(1).is_err());
            assert!(fs::read_dir(other.path())?.next().is_none());
            fs::remove_file(root.join("dimensions"))?;
        }
        let (dimension, _) = open(1)?;
        let path = dimension.path;
        assert_eq!(path, root.join("dimensions/minecraft/the_nether"));
        fs::write(path.join("rustolia.terrain"), super::super::MARKER)?;
        fs::write(
            path.join("terrain.seed"),
            Stage::Bastions.metadata_for(BiomePreset::Nether, 1),
        )?;
        assert!(read_profile(&path, id, 1)?);
        assert!(read_profile(&path, id, 2).is_err());
        assert!(read_profile(&path, BuiltinDimension::End, 1).is_err());
        Ok(())
    }
}
