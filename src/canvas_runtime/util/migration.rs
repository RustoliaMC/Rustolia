//! Startup migration for Canvas saved data.

use crate::canvas_runtime::lock;
use crate::nbt::{self, Compound, Limits, Tag};
use flate2::{Compression, read::MultiGzDecoder, write::GzEncoder};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const PEARLS_FILE: &str = "pearls.dat";

/// The working directory is captured at startup, independently of the world root.
pub struct WorldMigrationContext {
    old_pearls: PathBuf,
    new_pearls: PathBuf,
}

impl WorldMigrationContext {
    pub fn new(level_root: &Path, working_directory: &Path) -> io::Result<Self> {
        Ok(Self {
            old_pearls: absolute_normalized(&working_directory.join(PEARLS_FILE))?,
            // LevelStorageAccess.getLevelPath(DATA) resolves against the level
            // root even when the context describes a non-overworld dimension.
            new_pearls: absolute_normalized(&level_root.join("data/canvas").join(PEARLS_FILE))?,
        })
    }

    pub fn from_paper(
        context: &crate::paper_server_runtime::world::WorldMigrationContext,
        working_directory: &Path,
    ) -> io::Result<Self> {
        Self::new(&context.base_root, working_directory)
    }

    pub fn old_pearls_path(&self) -> &Path {
        &self.old_pearls
    }

    pub fn new_pearls_path(&self) -> &Path {
        &self.new_pearls
    }
}

fn absolute_normalized(path: &Path) -> io::Result<PathBuf> {
    let mut result = PathBuf::new();
    for component in std::path::absolute(path)?.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            _ => result.push(component),
        }
    }
    Ok(result)
}

#[derive(Debug)]
pub struct MigrationError {
    message: &'static str,
    cause: io::Error,
}

impl MigrationError {
    fn wrap(message: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |cause| Self { message, cause }
    }
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.message)
    }
}

impl std::error::Error for MigrationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

pub trait Migration {
    fn conduct(&self, context: &WorldMigrationContext) -> Result<(), MigrationError>;
    fn has_old_data(&self, context: &WorldMigrationContext) -> Result<bool, MigrationError>;
    fn has_new_data(&self, context: &WorldMigrationContext) -> Result<bool, MigrationError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationLogLevel {
    Info,
    Warn,
}

pub trait MigrationHost {
    fn log(&mut self, level: MigrationLogLevel, message: &str);
    /// The host supplies the value of Paper's disableMigrationDelay option.
    fn migration_delay_disabled(&self) -> bool;

    /// Restores the host thread's interruption state after an interrupted wait.
    fn restore_interrupt(&mut self) {}

    fn wait_for_migration(&mut self, duration: Duration) -> io::Result<()> {
        std::thread::sleep(duration);
        Ok(())
    }
}

/// One coordinator serves all levels in the server process.
#[derive(Default)]
pub struct CanvasFileMigration {
    message_shown: AtomicBool,
    migration: Mutex<()>,
}

pub static FILE_MIGRATION: CanvasFileMigration = CanvasFileMigration {
    message_shown: AtomicBool::new(false),
    migration: Mutex::new(()),
};

impl CanvasFileMigration {
    pub fn init_migration(
        &self,
        context: &WorldMigrationContext,
        host: &mut impl MigrationHost,
    ) -> Result<(), MigrationError> {
        let _migration = lock(&self.migration);
        if PearlsMigration.has_old_data(context)? && !PearlsMigration.has_new_data(context)? {
            self.conduct_pearls(host, || PearlsMigration.conduct(context))?;
        }
        Ok(())
    }

    /// Run the same coordinator around an import into the live SavedData store.
    pub(crate) fn import_pearls<T>(
        &self,
        host: &mut impl MigrationHost,
        import: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        self.import_pearls_with_cleanup(host, LegacyPearlsCleanup::Keep, import)
    }

    pub fn import_pearls_with_cleanup<T>(
        &self,
        host: &mut impl MigrationHost,
        cleanup: LegacyPearlsCleanup<'_>,
        import: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let _migration = lock(&self.migration);
        self.conduct_pearls(host, || {
            PearlsMigration::write_then_cleanup(cleanup, import)
                .map_err(MigrationError::wrap("Couldn't conduct pearl migration"))
        })
        .map_err(|error| io::Error::new(error.cause.kind(), error))
    }

    fn conduct_pearls<T>(
        &self,
        host: &mut impl MigrationHost,
        conduct: impl FnOnce() -> Result<T, MigrationError>,
    ) -> Result<T, MigrationError> {
        use MigrationLogLevel::{Info, Warn};

        host.log(Info, "Beginning migration of Canvas filesave features");
        host.log(Info, "1 migration types awaiting conduction: [PEARLS]");
        if !self.message_shown.swap(true, Ordering::Relaxed) {
            host.log(
                Warn,
                "If you do not have a backup of these files, interrupt the server now.",
            );
            host.log(
                Warn,
                "Use Ctrl+C, your panel kill function, etc. Pausing for 8 seconds to wait",
            );
            if !host.migration_delay_disabled()
                && let Err(cause) = host.wait_for_migration(Duration::from_secs(8))
            {
                let message = if cause.kind() == io::ErrorKind::Interrupted {
                    host.restore_interrupt();
                    "Interrupted while waiting before startup Canvas file migration"
                } else {
                    "Couldn't wait before startup Canvas file migration"
                };
                return Err(MigrationError { message, cause });
            }
            host.log(Info, "Continuing with Canvas file migration, please wait");
        }

        host.log(Info, "Conducting PEARLS migration");
        let result = conduct()?;
        host.log(
            Info,
            "All Canvas features migrated successfully, continuing with startup",
        );
        Ok(result)
    }
}

/// The caller selects removal only when the import came from the legacy path.
#[derive(Clone, Copy)]
pub enum LegacyPearlsCleanup<'a> {
    Keep,
    DeleteAfterWrite(&'a WorldMigrationContext),
}

pub struct PearlsMigration;

impl PearlsMigration {
    pub fn is_modern_pearls_tag(tag: &Compound) -> bool {
        matches!(tag.get("data"), Some(Tag::Compound(_)))
    }

    pub fn migrate_pearls_tag(tag: &mut Compound) -> &mut Compound {
        if !Self::is_modern_pearls_tag(tag) {
            let version = tag.remove("DataVersion");
            let data = std::mem::take(tag);
            if let Some(version) = version {
                tag.insert("DataVersion", version);
            }
            tag.insert("data", Tag::Compound(data));
        }
        tag
    }

    pub fn needs_migration(path: &Path) -> Result<bool, MigrationError> {
        if !path.exists() {
            return Ok(false);
        }
        read_gzip(path)
            .map(|tag| !Self::is_modern_pearls_tag(&tag))
            .map_err(MigrationError::wrap(
                "Couldn't read pearl data for migration",
            ))
    }

    pub fn migrate_pearls_file(path: &Path) -> io::Result<()> {
        let mut tag = read_gzip(path)?;
        write_gzip(path, Self::migrate_pearls_tag(&mut tag))
    }

    /// Commits the destination before deleting the original legacy file.
    /// Deletion errors are returned after the destination has been written.
    pub fn write_then_cleanup<T>(
        cleanup: LegacyPearlsCleanup<'_>,
        write: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let result = write()?;
        if let LegacyPearlsCleanup::DeleteAfterWrite(context) = cleanup
            && context.old_pearls_path() != context.new_pearls_path()
        {
            fs::remove_file(context.old_pearls_path())?;
        }
        Ok(result)
    }

    fn conduct_io(context: &WorldMigrationContext) -> io::Result<()> {
        let target = context.new_pearls_path();
        fs::create_dir_all(target.parent().expect("pearl file has a parent"))?;

        if target.exists() {
            Self::migrate_pearls_file(target)
        } else {
            let mut tag = read_gzip(context.old_pearls_path())?;
            Self::write_then_cleanup(LegacyPearlsCleanup::DeleteAfterWrite(context), || {
                write_gzip(target, Self::migrate_pearls_tag(&mut tag))
            })
        }
    }
}

impl Migration for PearlsMigration {
    fn conduct(&self, context: &WorldMigrationContext) -> Result<(), MigrationError> {
        Self::conduct_io(context).map_err(MigrationError::wrap("Couldn't conduct pearl migration"))
    }

    fn has_old_data(&self, context: &WorldMigrationContext) -> Result<bool, MigrationError> {
        Ok(context.old_pearls_path().exists() || Self::needs_migration(context.new_pearls_path())?)
    }

    fn has_new_data(&self, context: &WorldMigrationContext) -> Result<bool, MigrationError> {
        let path = context.new_pearls_path();
        Ok(path.exists() && !Self::needs_migration(path)?)
    }
}

fn read_gzip(path: &Path) -> io::Result<Compound> {
    let mut bytes = Vec::new();
    MultiGzDecoder::new(File::open(path)?).read_to_end(&mut bytes)?;
    let limits = Limits {
        max_bytes: u64::MAX,
        max_tags: usize::MAX,
        ..Limits::default()
    };
    let root = match nbt::read_file(&bytes, limits) {
        // NbtIo consumes one root from the stream.
        Err(nbt::Error::TrailingData { offset }) => nbt::read_file(&bytes[..offset], limits),
        result => result,
    };
    root.map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn write_gzip(path: &Path, root: &Compound) -> io::Result<()> {
    let bytes = nbt::write_file_with_fallback(root)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut gzip = GzEncoder::new(File::create(path)?, Compression::default());
    gzip.write_all(&bytes)?;
    gzip.finish()?.sync_all()
}
