use super::access::{
    CompressedNbt, DataFixer, DataType, MissingSeverity, as_compound, data_version, field, update,
};
use super::errors::FileFixException;
use super::operations::{FileFixOperation, ModifyContent, Operation};
use super::vfs::{
    CopyOnWriteFileSystem, FileMove, FileSystemCapabilities, hard_link_files,
    move_files_with_retry, try_revert_moves,
};
use crate::chunk::DATA_VERSION;
use crate::level::SessionLock;
use crate::nbt::{Compound, Limits, Tag};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE_FIXER_INTRODUCTION_VERSION: i32 = 4772;
const FILE_FIX_DIRECTORY: &str = "filefix";
const NEW_WORLD: &str = "new_world";
const MOVE_JOURNAL: &str = "upgrade_in_progress.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProgressType {
    #[default]
    Files,
    LegacyStructures,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProgressStatus {
    #[default]
    Counting,
    Upgrading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeEvent {
    Started,
    Finished,
    Failed(&'static str),
}

#[derive(Default)]
pub struct UpgradeProgress {
    canceled: Arc<AtomicBool>,
    pub kind: ProgressType,
    pub status: ProgressStatus,
    pub applicable_fixers: usize,
    pub running_fixer: usize,
    pub total_operations: usize,
    pub finished_operations: usize,
    pub events: Vec<UpgradeEvent>,
    /// Mirrors Spigot's chunk-conversion setting.
    pub suppress_below_zero_generation: bool,
}

impl UpgradeProgress {
    pub fn cancellation_handle(&self) -> Arc<AtomicBool> {
        self.canceled.clone()
    }

    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Relaxed);
    }

    pub fn check_canceled(&self) -> Result<(), FileFixException> {
        if self.canceled.load(Ordering::Relaxed) {
            return Err(FileFixException::Canceled);
        }
        Ok(())
    }
}

pub struct FileFix {
    version: i32,
    operations: Vec<Operation>,
}

impl FileFix {
    pub fn new(version: i32, operations: Vec<Operation>) -> Self {
        Self {
            version,
            operations,
        }
    }

    pub fn version(&self) -> i32 {
        self.version
    }

    pub fn add_operation(&mut self, operation: impl FileFixOperation + 'static) {
        self.operations.push(Box::new(operation));
    }

    pub fn add_content_fix<F>(
        &mut self,
        register: impl FnOnce(&super::access::FileAccessProvider) -> F,
    ) where
        F: Fn(
                &mut CopyOnWriteFileSystem,
                &Path,
                &dyn DataFixer,
                &mut UpgradeProgress,
            ) -> Result<(), FileFixException>
            + Send
            + Sync
            + 'static,
    {
        self.add_operation(ModifyContent::new(self.version, register));
    }

    pub fn count_file_operations(&self) -> usize {
        self.operations.len()
    }

    pub fn run_fix_operations(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        for operation in &self.operations {
            progress.check_canceled()?;
            operation.fix(fs, Path::new("/"), fixer, progress)?;
            progress.finished_operations += 1;
        }
        Ok(())
    }
}

pub struct Builder {
    current_version: i32,
    schemas: Vec<i32>,
    fixes: Vec<FileFix>,
}

impl Builder {
    pub fn new(current_version: i32) -> Self {
        Self {
            current_version,
            schemas: Vec::new(),
            fixes: Vec::new(),
        }
    }

    pub fn add_schema(&mut self, version: i32) {
        self.schemas.push(version);
    }

    pub fn add_fixer(&mut self, fix: FileFix) -> io::Result<()> {
        if !self.schemas.contains(&fix.version) {
            return Err(invalid("file fix uses an unknown schema"));
        }
        if fix.version > self.current_version
            || self
                .fixes
                .last()
                .is_some_and(|last| last.version > fix.version)
        {
            return Err(invalid(
                "file fix version is out of order or newer than the game",
            ));
        }
        self.fixes.push(fix);
        Ok(())
    }

    pub fn build(self) -> FileFixerUpper {
        FileFixerUpper {
            fixes: self.fixes,
            latest_file_fixer_version: self.schemas.into_iter().fold(0, i32::max),
        }
    }
}

pub struct FileFixerUpper {
    fixes: Vec<FileFix>,
    latest_file_fixer_version: i32,
}

impl Default for FileFixerUpper {
    fn default() -> Self {
        super::fixes::canvas_file_fixer()
    }
}

impl FileFixerUpper {
    pub fn world_version_to_file_fixer_version(level_version: i32) -> i32 {
        if level_version < FILE_FIXER_INTRODUCTION_VERSION {
            0
        } else {
            level_version
        }
    }

    pub fn requires_file_fixing(&self, level_version: i32) -> bool {
        Self::world_version_to_file_fixer_version(level_version) < self.latest_file_fixer_version
    }

    pub fn applicable_fixers(&self, from: i32, to: i32) -> impl Iterator<Item = &FileFix> {
        let from = Self::world_version_to_file_fixer_version(from);
        self.fixes
            .iter()
            .filter(move |fix| fix.version > from && fix.version <= to)
    }

    pub fn apply_file_fixers(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        loaded_version: i32,
        to_version: i32,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        let applicable: Vec<_> = self.applicable_fixers(loaded_version, to_version).collect();
        progress.kind = ProgressType::Files;
        progress.status = ProgressStatus::Counting;
        progress.total_operations += applicable
            .iter()
            .map(|fix| fix.count_file_operations())
            .sum::<usize>();
        progress.status = ProgressStatus::Upgrading;
        progress.applicable_fixers = applicable.len();
        for fix in applicable {
            progress.running_fixer += 1;
            fix.run_fix_operations(fs, fixer, progress)?;
        }
        let level_dat = CompressedNbt::new("level.dat".into(), MissingSeverity::Important);
        let root = level_dat
            .read_with_limits(fs, Limits::default())?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing level.dat"))?;
        let data = update_level(fixer, field(&root, "Data"), to_version)?;
        level_dat.write(fs, &[("Data", Tag::Compound(data))].into_iter().collect())?;
        for name in ["level.dat_old", "session.lock"] {
            if fs.exists(Path::new(name)) {
                fs.remove(Path::new(name))?;
            }
        }
        Ok(())
    }

    /// Upgrade a world, obtaining and releasing its session lock as needed.
    /// Supply the contents of the `Data` compound from level.dat.
    pub fn fix(
        &self,
        world: &Path,
        data: Compound,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<Compound, FileFixException> {
        self.fix_to(world, data, DATA_VERSION, fixer, progress, &mut None)
    }

    /// Variant for a caller that may already hold the world's session lock.
    /// The held lock is refreshed if the world directory is replaced.
    pub fn fix_to(
        &self,
        world: &Path,
        mut data: Compound,
        to_version: i32,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
        lock: &mut Option<SessionLock>,
    ) -> Result<Compound, FileFixException> {
        let loaded = data_version(&data);
        if self.requires_file_fixing(loaded) {
            crate::level::check_directory(world)?;
            let world = world.canonicalize()?;
            if let Some(existing) = lock {
                if !existing.guards(&world)? {
                    return Err(invalid("wrong session lock for world upgrade").into());
                }
            } else {
                *lock = Some(lock_world(&world)?);
            }
            progress.events.push(UpgradeEvent::Started);
            let work = world.join(FILE_FIX_DIRECTORY);
            let new_world = work.join(NEW_WORLD);
            let journal = work.join(MOVE_JOURNAL);
            let staged = if journal.try_exists()? {
                crate::level::check_directory(&work)?;
                crate::level::check_directory(&new_world)?;
                UpgradeInProgress::read(&journal, &world, &new_world)
                    .map(|journal| journal.moves)
                    .map_err(FileFixException::from)
            } else {
                self.stage(
                    &world, &work, &new_world, loaded, to_version, fixer, progress,
                )
            };
            let moves = match staged {
                Ok(moves) => moves,
                Err(e) => {
                    progress.events.push(UpgradeEvent::Failed(
                        "The world upgrade failed during file fixing",
                    ));
                    return Err(e);
                }
            };
            if let Err(error) =
                swap_in_fixed_world(&world, &work, &new_world, &moves, progress, lock)
            {
                if let FileFixException::Aborted {
                    not_reverted_moves, ..
                } = &error
                {
                    if not_reverted_moves.is_empty() && !journal.exists() {
                        let _ = fs::remove_dir_all(&work);
                        progress.events.push(UpgradeEvent::Failed(
                            "The world upgrade failed while swapping in the file-fixed world",
                        ));
                    } else {
                        progress.events.push(UpgradeEvent::Failed("The world upgrade failed while swapping in the file-fixed world and some moves were not reverted"));
                    }
                }
                return Err(error);
            }
            data = match crate::level::read_gzip(&world.join("level.dat")) {
                Ok(root) => field(&root, "Data"),
                Err(error) => {
                    progress.events.push(UpgradeEvent::Failed(
                        "The world upgrade failed while reading level.dat",
                    ));
                    return Err(error.into());
                }
            };
        }
        // The returned tag is converted to the running game version, while
        // an explicit target controls DataVersion and staged disk conversion.
        let mut fixed = update_level(fixer, data, DATA_VERSION)?;
        fixed.insert("DataVersion", Tag::Int(to_version));
        Ok(fixed)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep conversion context and progress reporting explicit"
    )]
    fn stage(
        &self,
        world: &Path,
        work: &Path,
        output: &Path,
        loaded: i32,
        to: i32,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<Vec<FileMove>, FileFixException> {
        remove_tree_if_present(work)?;
        fs::create_dir(work)?;
        let result = (|| {
            let mut cow = CopyOnWriteFileSystem::create(world, &work.join("cow"), |p| p == work)?;
            self.apply_file_fixers(&mut cow, loaded, to, fixer, progress)?;
            let moves = cow.collect_move_operations(output);
            fs::create_dir(output)?;
            for directory in moves.directories {
                fs::create_dir(directory)?;
            }
            for movement in moves.copied_files {
                fs::rename(&movement.from, &movement.to)?;
            }
            cow.close()?;
            Ok(moves.preexisting_files)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(work);
        }
        result
    }
}

fn update_level(fixer: &dyn DataFixer, data: Compound, target: i32) -> io::Result<Compound> {
    let from = data_version(&data);
    let mut fixed = as_compound(update(
        fixer,
        DataType::Level,
        Tag::Compound(data),
        from,
        target,
    )?)?;
    let version: Compound = [
        ("Name", Tag::String("26.3".into())),
        ("Id", Tag::Int(DATA_VERSION)),
        ("Snapshot", Tag::Byte(0)),
        ("Series", Tag::String("main".into())),
    ]
    .into_iter()
    .collect();
    fixed.insert("DataVersion", Tag::Int(target));
    fixed.insert("LastPlayed", Tag::Long(epoch_millis()));
    fixed.insert("Version", Tag::Compound(version));
    Ok(fixed)
}

pub(crate) fn epoch_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn lock_world(world: &Path) -> io::Result<SessionLock> {
    match SessionLock::try_existing(world) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => SessionLock::create_new(world),
        result => result,
    }
}

pub(crate) fn swap_in_fixed_world(
    world: &Path,
    work: &Path,
    new_world: &Path,
    moves: &[FileMove],
    progress: &mut UpgradeProgress,
    lock: &mut Option<SessionLock>,
) -> Result<(), FileFixException> {
    let parent = world
        .parent()
        .ok_or_else(|| invalid("world must have a parent directory"))?;
    let name = world
        .file_name()
        .ok_or_else(|| invalid("world must have a directory name"))?
        .to_string_lossy();
    let capabilities = FileSystemCapabilities::detect(work)?;
    let upgraded = available_name(parent, &format!("{name} upgraded"))?;
    let outdated = available_name(parent, &format!("{name} OUTDATED"))?;
    if !capabilities.atomic_move {
        return Err(FileFixException::AtomicMoveNotSupported(capabilities));
    }
    stage_top_level(world, work, new_world, &upgraded, moves, capabilities)?;

    for metadata in ["level.dat", "level.dat_old"] {
        let _ = fs::remove_file(world.join(metadata));
    }

    // The original lock is released only for the directory rename. The new
    // world needs its own lock since its lock file has a different inode.
    drop(lock.take());
    let cleanup_error = |cause, location: &Path| FileFixException::FailedCleanup {
        cause,
        new_world_folder_name: location.file_name().unwrap_or_default().to_owned(),
        capabilities,
    };
    if fs::rename(world, &outdated).is_err() {
        remove_tree_if_present(world).map_err(|e| cleanup_error(e, &upgraded))?;
    }
    fs::rename(&upgraded, world).map_err(|e| cleanup_error(e, &upgraded))?;
    *lock = Some(lock_world(world).map_err(|e| cleanup_error(e, world))?);
    let _ = remove_tree_if_present(&outdated);
    progress.events.push(UpgradeEvent::Finished);
    Ok(())
}

pub(crate) fn stage_top_level(
    world: &Path,
    work: &Path,
    new_world: &Path,
    upgraded: &Path,
    moves: &[FileMove],
    capabilities: FileSystemCapabilities,
) -> Result<(), FileFixException> {
    let abort = |cause, not_reverted_moves| FileFixException::Aborted {
        cause,
        not_reverted_moves,
        capabilities: Some(capabilities),
    };
    let journal = work.join(MOVE_JOURNAL);
    let resuming = journal.try_exists().map_err(|e| abort(e, Vec::new()))?;
    if capabilities.hard_links && !resuming {
        hard_link_files(moves)
            .and_then(|()| fs::rename(new_world, upgraded))
            .map_err(|e| abort(e, Vec::new()))?;
        return Ok(());
    }
    if !resuming {
        UpgradeInProgress {
            moves: moves.to_vec(),
        }
        .write(&journal, world, new_world)
        .map_err(|e| abort(e, Vec::new()))?;
    }

    match move_files_with_retry(moves).and_then(|()| fs::rename(new_world, upgraded)) {
        Ok(()) => {
            let _ = fs::remove_file(journal);
            Ok(())
        }
        Err(error) => {
            let failed = try_revert_moves(moves);
            if failed.is_empty() {
                let _ = fs::remove_file(journal);
            }
            Err(abort(error, failed))
        }
    }
}

fn remove_tree_if_present(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn available_name(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let sanitized: String = name
        .chars()
        .map(|c| {
            if "/\n\r\t\0\x0c`?*\\<>|\".:".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    for counter in 0..=i32::MAX {
        let suffix = if counter == 0 {
            String::new()
        } else {
            format!(" ({counter})")
        };
        let mut name = sanitized.clone();
        while name.len() + suffix.len() > 255 {
            name.pop();
        }
        name.push_str(&suffix);
        let path = parent.join(name);
        match fs::create_dir(&path) {
            Ok(()) => {
                fs::remove_dir(&path)?;
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[derive(Debug)]
pub struct UpgradeInProgress {
    pub moves: Vec<FileMove>,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    moves: Vec<RelativeMove>,
}

#[derive(Serialize, Deserialize)]
struct RelativeMove {
    from: String,
    to: String,
}

impl UpgradeInProgress {
    pub fn read(path: &Path, from: &Path, to: &Path) -> io::Result<Self> {
        if !super::vfs::regular(path) {
            return Err(invalid("move journal must be a regular file"));
        }
        let journal: Journal =
            serde_json::from_reader(File::open(path)?).map_err(io::Error::other)?;
        let moves = journal
            .moves
            .into_iter()
            .map(|entry| {
                Ok(FileMove {
                    from: guarded_path(from, Path::new(&entry.from))?,
                    to: guarded_path(to, Path::new(&entry.to))?,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { moves })
    }

    pub fn write(&self, path: &Path, from: &Path, to: &Path) -> io::Result<()> {
        let moves = self
            .moves
            .iter()
            .map(|movement| {
                Ok(RelativeMove {
                    from: relative_path(from, &movement.from)?,
                    to: relative_path(to, &movement.to)?,
                })
            })
            .collect::<io::Result<_>>()?;
        let parent = path
            .parent()
            .ok_or_else(|| invalid("journal must have a parent"))?;
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut staged, &Journal { moves }).map_err(io::Error::other)?;
        staged.flush()?;
        staged.as_file().sync_all()?;
        staged.persist(path).map_err(|e| e.error)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}

fn normalize_relative(path: &Path) -> io::Result<PathBuf> {
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => relative.push(name),
            Component::CurDir => {}
            Component::ParentDir if relative.pop() => {}
            _ => return Err(invalid("move journal path escapes world directory")),
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(invalid("empty move journal path"));
    }
    Ok(relative)
}

fn guarded_path(base: &Path, path: &Path) -> io::Result<PathBuf> {
    let relative = normalize_relative(path)?;
    let mut current = base.to_owned();
    let check = |path: &Path| {
        if path.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
            Err(invalid("symbolic link in move journal path"))
        } else {
            Ok(())
        }
    };
    for ancestor in base.ancestors() {
        if !ancestor.as_os_str().is_empty() {
            check(ancestor)?;
        }
    }
    for part in relative.components() {
        current.push(part);
        check(&current)?;
    }
    Ok(current)
}

fn relative_path(base: &Path, path: &Path) -> io::Result<String> {
    let relative = path.strip_prefix(base).map_err(io::Error::other)?;
    let relative = normalize_relative(relative)?;
    let parts = relative
        .iter()
        .map(|part| {
            part.to_str()
                .ok_or_else(|| invalid("move journal path is not Unicode"))
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok(parts.join("/"))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
