//! Select the dedicated world's save mode without creating or changing files.
//! Save checks the marker contents and terrain metadata under its writer lock.
use crate::climate::BiomePreset;
use crate::generation;
use crate::properties::ServerProperties;
use std::fs::FileType;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message)
}

fn kind(path: &Path) -> io::Result<Option<FileType>> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(Some(meta.file_type())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn marker(path: &Path) -> io::Result<bool> {
    match kind(path)? {
        None => Ok(false),
        Some(file) if file.is_file() => Ok(true),
        _ => Err(invalid("expected a regular Rustolia world marker")),
    }
}

fn saved_seed(path: &Path, preset: Option<BiomePreset>) -> io::Result<i64> {
    let file = crate::level::open_regular(path, false)?;
    let mut bytes = Vec::new();
    file.take(generation::PROFILE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if preset.is_none() && !generation::is_superflat(&bytes) {
        return Err(invalid("flat level-type conflicts with existing terrain"));
    }
    generation::preview_seed_for(&bytes, preset.unwrap_or(BiomePreset::Overworld))
}

/// A validated server directory and the properties used to select its save.
/// Keep these together so library callers cannot accidentally open a fresh
/// flat world by omitting the terrain seed from PlaySettings.
pub struct DedicatedWorld<'a> {
    pub(super) root: &'a Path,
    pub(super) properties: &'a ServerProperties,
    pub(super) directory: PathBuf,
    pub(super) seed: Option<i64>,
    pub(super) java: bool,
}

impl<'a> DedicatedWorld<'a> {
    pub fn resolve(root: &'a Path, properties: &'a ServerProperties) -> io::Result<Self> {
        let root = if root.as_os_str().is_empty() {
            Path::new(".")
        } else {
            root
        };
        crate::level::check_directory(root)?;
        properties.port()?;
        let directory = directory(root, properties)?;
        let java = crate::level::has_level_data(&directory)?
            && !marker(&directory.join("rustolia.copy"))?
            && !marker(&directory.join("rustolia.terrain"))?
            && !marker(&directory.join("rustolia.flat"))?;
        let seed = if java {
            crate::level::check_directory(&directory)?;
            None
        } else {
            select(&directory, properties)?
        };
        Ok(Self {
            root,
            properties,
            directory,
            seed,
            java,
        })
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }
}

fn directory(root: &Path, properties: &ServerProperties) -> io::Result<PathBuf> {
    let name = properties.level_name.as_str();
    if name.trim().is_empty()
        || Path::new(name).file_name() != Some(name.as_ref())
        || name.contains(['\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err(invalid("level-name must be a single safe directory name"));
    }
    Ok(root.join(name))
}

fn select(directory: &Path, properties: &ServerProperties) -> io::Result<Option<i64>> {
    let preset = match properties.level_type.as_str() {
        "minecraft:flat" | "flat" => None,
        name => Some(generation::terrain_preset(name)?),
    };
    if preset.is_some() && !properties.generator_settings.is_empty() {
        return Err(invalid("custom generator-settings are unsupported"));
    }
    if kind(directory)?.is_none() || crate::level::fresh_world(directory)? {
        return Ok(Some(properties.world_seed));
    }
    for java in ["level.dat", "level.dat_old", "session.lock"] {
        if kind(&directory.join(java))?.is_some() {
            return Err(invalid(
                "Java metadata conflicts with Rustolia world markers",
            ));
        }
    }
    let metadata = directory.join("terrain.seed");
    let seed = match (
        marker(&directory.join("rustolia.flat"))?,
        marker(&directory.join("rustolia.copy"))?,
        marker(&directory.join("rustolia.terrain"))?,
        marker(&metadata)?,
        marker(&directory.join("terrain.spawn"))?,
    ) {
        (true, false, false, false, false) | (false, true, false, false, false) => {
            if matches!(
                preset,
                Some(BiomePreset::Amplified | BiomePreset::LargeBiomes)
            ) {
                return Err(invalid(
                    "terrain level-type conflicts with a flat world or staged copy",
                ));
            }
            None
        }
        (false, false, true, true, _) => {
            let saved = saved_seed(&metadata, preset)?;
            // Match ServerProperties' Java String.trim handling. Its random
            // fallback for a blank level-seed applies only to fresh terrain.
            if properties
                .get("level-seed")
                .is_some_and(|s| !s.trim_matches(|c| c <= ' ').is_empty())
                && saved != properties.world_seed
            {
                return Err(invalid("level-seed conflicts with terrain.seed"));
            }
            Some(saved)
        }
        _ => return Err(invalid("missing or conflicting Rustolia world markers")),
    };
    Ok(seed)
}
