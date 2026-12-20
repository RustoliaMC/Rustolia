//! Minecraft world metadata, inspection, and offline save upgrades.

mod border;
pub use border::{BorderState, WorldBorder};
mod copy;
pub(crate) use copy::COPY_MARKER;
pub use copy::copy_world;
mod dimension;
mod lock;
mod metadata;
mod mounted;
pub(crate) use mounted::MountedJava;
pub(crate) mod saved;
pub(crate) mod upgrade;
pub(crate) use upgrade::upgrade_json_in_memory;
pub use upgrade::upgrade_world_save;
mod weather;
pub use weather::WeatherData;

pub use dimension::{BuiltinDimension, Dimension, dimension_path, discover_dimensions};
pub(crate) use lock::MarkerLock;
pub use lock::SessionLock;
pub use metadata::{
    Compatibility, LevelInfo, LevelMetadata, LevelOverrides, Spawn, WorldGenSettings,
};

use crate::nbt::{self, Compound, Limits};
use crate::storage::Compression;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

pub const ANVIL_VERSION: i32 = 19133;
pub const MCREGION_VERSION: i32 = 19132;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message.into())
}

pub(crate) fn has_level_data(path: &Path) -> io::Result<bool> {
    Ok(path.join("level.dat").try_exists()? || path.join("level.dat_old").try_exists()?)
}

pub(crate) fn check_directory(path: &Path) -> io::Result<()> {
    if !path.symlink_metadata()?.is_dir() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "expected a real world directory",
        ));
    }
    Ok(())
}

/// An uninitialized save directory may already contain configuration and data packs.
/// Check both paths even for existing saves before loading their settings.
pub fn fresh_world(directory: &Path) -> io::Result<bool> {
    check_directory(directory)?;
    const CONFIG: [&str; 2] = ["canvas-patch.yml", "paper-world.yml"];
    for name in CONFIG {
        match directory.join(name).symlink_metadata() {
            Ok(meta) if meta.is_file() => (),
            Ok(_) => return Err(invalid(format!("expected a regular file for {name}"))),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        match entry.file_name().to_str() {
            Some(name) if CONFIG.contains(&name) => {}
            Some("datapacks") if entry.file_type()?.is_dir() => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

pub(crate) fn open_regular(path: &Path, writable: bool) -> io::Result<File> {
    if !path.symlink_metadata()?.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("not a regular file: {}", path.display()),
        ));
    }
    let mut options = OpenOptions::new();
    options.read(true).write(writable);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    Ok(file)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelSource {
    Primary,
    Backup,
}

impl LevelSource {
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Primary => "level.dat",
            Self::Backup => "level.dat_old",
        }
    }
}

#[derive(Debug)]
pub struct LevelSave {
    pub metadata: LevelMetadata,
    pub source: LevelSource,
    pub primary_error: Option<String>,
    pub dimensions: Vec<Dimension>,
    pub locked: bool,
}

impl LevelSave {
    /// Read the primary or, on absence or corruption, the old copy. A newer
    /// primary, access error or unsafe path never silently selects an older save.
    pub fn inspect(directory: impl AsRef<Path>) -> io::Result<Self> {
        let directory = directory.as_ref();
        check_directory(directory)?;
        let locked = SessionLock::is_locked(directory)?;
        let (metadata, source, primary_error) =
            match LevelMetadata::read(directory.join("level.dat")) {
                Ok(data) => (data, LevelSource::Primary, None),
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::InvalidData | ErrorKind::NotFound | ErrorKind::UnexpectedEof
                    ) =>
                {
                    let backup =
                        LevelMetadata::read(directory.join("level.dat_old")).map_err(|other| {
                            let kind = if other.kind() == ErrorKind::NotFound {
                                error.kind()
                            } else {
                                other.kind()
                            };
                            io::Error::new(
                                kind,
                                format!("level.dat: {error}, level.dat_old: {other}"),
                            )
                        })?;
                    (backup, LevelSource::Backup, Some(error.to_string()))
                }
                Err(error) => return Err(error),
            };
        Ok(Self {
            metadata,
            source,
            primary_error,
            dimensions: discover_dimensions(directory)?,
            locked,
        })
    }
}

pub(crate) fn read_gzip(path: &Path) -> io::Result<Compound> {
    read_nbt_file(path, Limits::uncompressed(), true)
}

pub(crate) fn read_nbt_file(path: &Path, limits: Limits, gzip_only: bool) -> io::Result<Compound> {
    // Bound both sides of the gzip stream, including a file that grows
    // between metadata inspection and reading it.
    let file = open_regular(path, false)?;
    let mut bytes = Vec::new();
    file.take(limits.max_bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limits.max_bytes {
        return Err(invalid("compressed level metadata exceeds the byte limit"));
    }
    // SavedDataStorage detects gzip by its two-byte magic. A broken gzip
    // stream never gets a second attempt as raw NBT. Player and level
    // metadata callers still require compressed input.
    if gzip_only || bytes.starts_with(&[0x1f, 0x8b]) {
        bytes = Compression::Gzip
            .decode(&bytes, limits.max_bytes as usize)
            .map_err(|e| invalid(format!("invalid gzip metadata: {e}")))?;
    }
    nbt::read_file(&bytes, limits).map_err(|e| invalid(e.to_string()))
}

impl LevelMetadata {
    pub fn read(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_nbt(read_gzip(path.as_ref())?)
    }

    /// Write an independent gzip-compressed metadata file. Never replace or
    /// rotate level.dat or its backup. This does not copy the world's chunks.
    pub fn write_new(&self, path: impl AsRef<Path>) -> io::Result<()> {
        self.require_current()?;
        let path = path.as_ref();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        check_directory(parent)?;
        let _guard = match path.file_name().and_then(|s| s.to_str()) {
            Some("level.dat" | "level.dat_old") => guard_fresh_target(parent)?,
            _ => None,
        };
        let raw = nbt::write_file(self.as_nbt()).map_err(|e| invalid(e.to_string()))?;
        let bytes = Compression::Gzip.encode(&raw)?;
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
        let name = format!(".level-{:032x}.tmp", u128::from_le_bytes(random));
        let stage = parent.join(name);
        let mut file = File::create_new(&stage)?;
        let cleanup = TempFile(stage);
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        // Link from the same directory for atomic publication with no clobber.
        fs::hard_link(&cleanup.0, path)?;
        drop(cleanup);
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}

// Refuse to add a missing primary or backup to an existing save. If a
// session marker is present, retain the guard throughout publication.
fn guard_fresh_target(parent: &Path) -> io::Result<Option<SessionLock>> {
    let guard = match SessionLock::try_existing(parent) {
        Ok(guard) => Some(guard),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    for source in [LevelSource::Primary, LevelSource::Backup] {
        match parent.join(source.file_name()).symlink_metadata() {
            Ok(_) => {
                return Err(io::Error::new(
                    ErrorKind::AlreadyExists,
                    "level metadata or backup already exists",
                ));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(guard)
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::DATA_VERSION;
    use crate::nbt::Tag;

    #[test]
    fn level_dat_round_trip_preserves_vanilla_fields_and_unknown_tags() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("level.dat");
        let double = |value: f64| Tag::Double(value.to_bits());
        let version = [("Id", Tag::Int(DATA_VERSION))].into_iter().collect();
        let data = [
            ("version", Tag::Int(ANVIL_VERSION)),
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("Version", Tag::Compound(version)),
            ("Time", Tag::Long(5_000_000_001)),
            ("DayTime", Tag::Long(-25_001)),
            ("raining", Tag::Byte(1)),
            ("rainTime", Tag::Int(900)),
            ("thundering", Tag::Byte(0)),
            ("thunderTime", Tag::Int(125)),
            ("GameType", Tag::Int(2)),
            ("BorderCenterX", double(-0.0)),
            ("BorderCenterZ", double(-322.75)),
            ("BorderSize", double(820.125)),
            ("BorderDamagePerBlock", double(0.3)),
            ("BorderSafeZone", double(9.25)),
            ("BorderWarningBlocks", double(11.0)),
            ("BorderWarningTime", double(17.0)),
            ("clearWeatherTime", Tag::Int(407)),
            ("custom:data", Tag::Double(0x7ff8_0000_0000_0042)),
        ]
        .into_iter()
        .collect();
        let root: Compound = [
            ("Data", Tag::Compound(data)),
            ("custom:root", Tag::IntArray(vec![1, -2, 3])),
        ]
        .into_iter()
        .collect();
        let metadata = LevelMetadata::from_nbt(root.clone())?;
        assert_eq!(metadata.game_time, 5_000_000_001);
        assert_eq!(metadata.game_type, 2);
        metadata.write_new(&path)?;
        let reread = LevelSave::inspect(dir.path())?;
        assert_eq!(reread.metadata.into_nbt(), root);
        Ok(())
    }
}
