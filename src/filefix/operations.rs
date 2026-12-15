//! Reusable filesystem and NBT migration operations.

use super::UpgradeProgress;
use super::access::{DataFixer, FileAccessProvider, FileRelation};
use super::errors::FileFixException;
use super::vfs::CopyOnWriteFileSystem;
use std::io;
use std::path::{Path, PathBuf};

pub trait FileFixOperation: Send + Sync {
    fn fix(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        base: &Path,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<(), FileFixException>;
}

pub type Operation = Box<dyn FileFixOperation>;

pub struct FileFixUtil;

impl FileFixUtil {
    pub const NAMESPACE_PATTERN: &str = "([a-z0-9_.-]+)";

    pub fn move_file(fs: &mut CopyOnWriteFileSystem, from: &Path, to: &Path) -> io::Result<()> {
        if !fs.exists(from) {
            return Ok(());
        }
        if fs.exists(to) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "cannot move {} to {}: target already exists",
                    from.display(),
                    to.display()
                ),
            ));
        }
        if let Some(parent) = to.parent() {
            fs.create_dir_all(parent)?;
        }
        fs.rename(from, to, false, false)
    }

    pub fn delete_file_or_empty_directory(
        fs: &mut CopyOnWriteFileSystem,
        path: &Path,
    ) -> io::Result<()> {
        if !fs.exists(path) {
            return Ok(());
        }
        if fs.is_dir(path) {
            let Ok(children) = fs.read_dir(path) else {
                return Ok(());
            };
            if let [only] = children.as_slice()
                && only.file_name().is_some_and(|name| name == ".DS_Store")
                && fs.remove(only).is_err()
            {
                return Ok(());
            }
            if !fs.read_dir(path).is_ok_and(|paths| paths.is_empty()) {
                return Ok(());
            }
        }
        fs.remove(path)
    }
}

pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
}

impl Move {
    pub fn new(from: impl Into<PathBuf>, to: impl Into<PathBuf>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
        }
    }

    pub fn relative(&self, from: &Path, to: &Path) -> Self {
        Self::new(from.join(&self.from), to.join(&self.to))
    }
}

impl FileFixOperation for Move {
    fn fix(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        base: &Path,
        _: &dyn DataFixer,
        _: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        Ok(FileFixUtil::move_file(
            fs,
            &base.join(&self.from),
            &base.join(&self.to),
        )?)
    }
}

pub struct DeleteFileOrEmptyDirectory(pub PathBuf);

impl FileFixOperation for DeleteFileOrEmptyDirectory {
    fn fix(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        base: &Path,
        _: &dyn DataFixer,
        _: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        Ok(FileFixUtil::delete_file_or_empty_directory(
            fs,
            &base.join(&self.0),
        )?)
    }
}

pub struct ApplyInFolders(pub FileRelation, pub Vec<Operation>);

impl FileFixOperation for ApplyInFolders {
    fn fix(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        base: &Path,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        for path in self.0.get_paths(fs, base) {
            for operation in &self.1 {
                operation.fix(fs, &path, fixer, progress)?;
            }
        }
        Ok(())
    }
}

pub struct GroupMove(pub Vec<(PathBuf, PathBuf)>, pub Vec<Move>);

impl FileFixOperation for GroupMove {
    fn fix(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        base: &Path,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        for (from, to) in &self.0 {
            for movement in &self.1 {
                movement.relative(from, to).fix(fs, base, fixer, progress)?;
            }
        }
        Ok(())
    }
}

type FilenameReplacement = dyn Fn(&str) -> Option<PathBuf> + Send + Sync;

/// A full filename match and replacement. The two Canvas expressions use
/// ASCII captures, implemented directly to keep the dependency set fixed.
pub struct RegexMove {
    replace: Box<FilenameReplacement>,
}

impl RegexMove {
    pub fn new(replace: impl Fn(&str) -> Option<PathBuf> + Send + Sync + 'static) -> Self {
        Self {
            replace: Box::new(replace),
        }
    }

    pub fn command_storage() -> Self {
        Self::new(|name| {
            let namespace = name
                .strip_prefix("command_storage_")?
                .strip_suffix(".dat")?;
            (!namespace.is_empty()
                && namespace.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
                }))
            .then(|| Path::new(namespace).join("command_storage.dat"))
        })
    }

    pub fn maps() -> Self {
        Self::new(|name| {
            let id = name.strip_prefix("map_")?.strip_suffix(".dat")?;
            (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                .then(|| Path::new("minecraft/maps").join(format!("{id}.dat")))
        })
    }
}

impl FileFixOperation for RegexMove {
    fn fix(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        base: &Path,
        _: &dyn DataFixer,
        _: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        if fs.is_dir(base) {
            for path in fs.read_dir(base)? {
                if let Some(destination) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| (self.replace)(n))
                {
                    FileFixUtil::move_file(fs, &path, &base.join(destination))?;
                }
            }
        }
        Ok(())
    }
}

type FixFunction = dyn Fn(
        &mut CopyOnWriteFileSystem,
        &Path,
        &dyn DataFixer,
        &mut UpgradeProgress,
    ) -> Result<(), FileFixException>
    + Send
    + Sync;

pub struct ModifyContent(Box<FixFunction>);

impl ModifyContent {
    pub fn new<F>(version: i32, register: impl FnOnce(&FileAccessProvider) -> F) -> Self
    where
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
        let mut provider = FileAccessProvider::new(version);
        let fix = register(&provider);
        provider.freeze();
        Self(Box::new(fix))
    }
}

impl FileFixOperation for ModifyContent {
    fn fix(
        &self,
        fs: &mut CopyOnWriteFileSystem,
        base: &Path,
        fixer: &dyn DataFixer,
        progress: &mut UpgradeProgress,
    ) -> Result<(), FileFixException> {
        (self.0)(fs, base, fixer, progress)
    }
}

pub struct FileFixOperations;

impl FileFixOperations {
    pub fn move_file(from: &str, to: &str) -> Operation {
        Box::new(Move::new(from, to))
    }

    pub fn move_simple(file: &str) -> Move {
        Move::new(file, file)
    }

    pub fn move_regex(replacement: RegexMove) -> Operation {
        Box::new(replacement)
    }

    pub fn delete(target: impl Into<PathBuf>) -> Operation {
        Box::new(DeleteFileOrEmptyDirectory(target.into()))
    }

    pub fn apply_in_folders(folders: FileRelation, operations: Vec<Operation>) -> Operation {
        Box::new(ApplyInFolders(folders, operations))
    }

    pub fn group_move<const N: usize>(folders: [(&str, &str); N], moves: Vec<Move>) -> Operation {
        Box::new(GroupMove(
            folders.map(|(f, t)| (f.into(), t.into())).into(),
            moves,
        ))
    }
}
