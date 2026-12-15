//! A copy-on-write namespace over a world directory. Existing files retain
//! their original backing paths until a write needs private storage.

use super::errors::CowFsError;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, FileTimes, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};

pub type CopyOnWriteFsPath = PathBuf;

#[derive(Debug)]
struct DirectoryNode;

#[derive(Debug)]
struct FileNode {
    storage: PathBuf,
    is_copy: bool,
}

#[derive(Debug)]
enum Node {
    Directory(DirectoryNode),
    File(FileNode),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMove {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Default, Debug)]
pub struct Moves {
    pub directories: Vec<PathBuf>,
    pub copied_files: Vec<FileMove>,
    pub preexisting_files: Vec<FileMove>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileSystemCapabilities {
    pub atomic_move: bool,
    pub hard_links: bool,
}

impl FileSystemCapabilities {
    pub fn detect(directory: &Path) -> io::Result<Self> {
        let probe = tempfile::tempdir_in(directory)?;
        let source = probe.path().join("source");
        let target = probe.path().join("target");
        File::create_new(&source)?;
        let atomic_move = match fs::rename(&source, &target) {
            Ok(()) => {
                fs::rename(&target, &source)?;
                true
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Unsupported | io::ErrorKind::CrossesDevices
                ) =>
            {
                false
            }
            Err(e) => return Err(e),
        };
        let hard_links = fs::hard_link(source, target).is_ok();
        probe.close()?;
        Ok(Self {
            atomic_move,
            hard_links,
        })
    }
}

pub struct CopyOnWriteFileStore<'a> {
    pub name: &'a OsString,
    pub scratch: &'a Path,
}

impl CopyOnWriteFileStore<'_> {
    pub const KIND: &str = "copy-on-write";

    #[cfg(target_os = "linux")]
    pub fn space(&self) -> io::Result<FileStoreSpace> {
        let info = nix::sys::statvfs::statvfs(self.scratch)
            .map_err(|error| io::Error::from_raw_os_error(error as i32))?;
        let block = info.fragment_size() as u64;
        Ok(FileStoreSpace {
            total: (info.blocks() as u64).saturating_mul(block),
            usable: (info.blocks_available() as u64).saturating_mul(block),
            unallocated: (info.blocks_free() as u64).saturating_mul(block),
        })
    }

    pub fn supports_attribute_view(&self, name: &str) -> bool {
        name == "basic"
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct FileStoreSpace {
    pub total: u64,
    pub usable: u64,
    pub unallocated: u64,
}

/// The methods on this type also act as the filesystem provider. Virtual
/// paths are rooted within this instance, regardless of their leading slash.
#[derive(Debug)]
pub struct CopyOnWriteFileSystem {
    name: OsString,
    scratch: PathBuf,
    next_file: u64,
    nodes: BTreeMap<PathBuf, Node>,
    closed: bool,
}

impl CopyOnWriteFileSystem {
    pub const SCHEME: &str = "x-mc-copy-on-write";

    pub fn create(base: &Path, scratch: &Path, skip: impl Fn(&Path) -> bool) -> io::Result<Self> {
        if scratch.symlink_metadata().is_ok() {
            return Err(CowFsError::AlreadyExists.at(scratch));
        }
        let mut this = Self {
            name: base.file_name().unwrap_or_default().to_owned(),
            scratch: scratch.to_owned(),
            next_file: 0,
            nodes: BTreeMap::new(),
            closed: true,
        };
        this.scan(base, Path::new(""), &skip)?;
        fs::create_dir(scratch)?;
        this.closed = false;
        Ok(this)
    }

    fn scan(
        &mut self,
        real: &Path,
        relative: &Path,
        skip: &impl Fn(&Path) -> bool,
    ) -> io::Result<()> {
        let metadata = real.symlink_metadata()?;
        if !metadata.is_dir() && !metadata.is_file() {
            return Err(CowFsError::Symlink.at(real));
        }
        if metadata.permissions().readonly() {
            return Err(CowFsError::Creation.at(real));
        }
        #[cfg(target_os = "linux")]
        if nix::unistd::access(real, nix::unistd::AccessFlags::W_OK).is_err() {
            return Err(CowFsError::Creation.at(real));
        }
        if skip(real) {
            return Ok(());
        }
        if metadata.is_dir() {
            self.nodes
                .insert(relative.to_owned(), Node::Directory(DirectoryNode));
            for entry in fs::read_dir(real)? {
                let entry = entry?;
                self.scan(&entry.path(), &relative.join(entry.file_name()), skip)?;
            }
        } else if relative.as_os_str().is_empty() {
            return Err(CowFsError::NotDirectory.at(real));
        } else {
            self.nodes.insert(
                relative.to_owned(),
                Node::File(FileNode {
                    storage: real.into(),
                    is_copy: false,
                }),
            );
        }
        Ok(())
    }

    pub fn root_path(&self) -> &Path {
        Path::new("/")
    }

    pub fn store(&self) -> CopyOnWriteFileStore<'_> {
        CopyOnWriteFileStore {
            name: &self.name,
            scratch: &self.scratch,
        }
    }

    pub(crate) fn scratch(&self) -> &Path {
        &self.scratch
    }

    pub fn close(mut self) -> io::Result<()> {
        fs::remove_dir_all(&self.scratch)?;
        self.closed = true;
        Ok(())
    }

    fn path(&self, path: &Path) -> io::Result<PathBuf> {
        let mut resolved = PathBuf::new();
        for part in path.components() {
            match part {
                Component::Normal(name) => resolved.push(name),
                Component::RootDir | Component::CurDir => {}
                Component::ParentDir => {
                    self.require_dir(&resolved)?;
                    resolved.pop();
                }
                Component::Prefix(_) => return Err(CowFsError::IllegalArgument.at(path)),
            }
        }
        Ok(resolved)
    }

    fn require_dir(&self, path: &Path) -> io::Result<()> {
        match self.nodes.get(path) {
            Some(Node::Directory(_)) => Ok(()),
            Some(Node::File(_)) => Err(CowFsError::NotDirectory.at(path)),
            None => Err(CowFsError::NoSuchFile.at(path)),
        }
    }

    pub fn exists(&self, path: &Path) -> bool {
        self.path(path).is_ok_and(|p| self.nodes.contains_key(&p))
    }

    pub fn is_dir(&self, path: &Path) -> bool {
        self.path(path).is_ok_and(|p| self.require_dir(&p).is_ok())
    }

    pub fn read_dir(&self, path: &Path) -> io::Result<Vec<CopyOnWriteFsPath>> {
        let relative = self.path(path)?;
        self.require_dir(&relative)?;
        Ok(self
            .nodes
            .keys()
            .filter(|p| p.parent() == Some(relative.as_path()))
            .map(|p| path.join(p.file_name().expect("child has a name")))
            .collect())
    }

    pub fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        let path = self.path(path)?;
        let mut current = PathBuf::new();
        for component in path.components() {
            current.push(component);
            match self.nodes.entry(current.clone()) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(Node::Directory(DirectoryNode));
                }
                std::collections::btree_map::Entry::Occupied(slot)
                    if matches!(slot.get(), Node::File(_)) =>
                {
                    return Err(CowFsError::NotDirectory.at(&current));
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn backing_file(&self, path: &Path) -> io::Result<&Path> {
        match self.nodes.get(&self.path(path)?) {
            Some(Node::File(file)) => Ok(&file.storage),
            Some(Node::Directory(_)) => Err(CowFsError::FileSystem.at(path)),
            None => Err(CowFsError::NoSuchFile.at(path)),
        }
    }

    pub fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        if self.is_dir(path) {
            fs::metadata(&self.scratch)
        } else {
            fs::metadata(self.backing_file(path)?)
        }
    }

    pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(self.backing_file(path)?)
    }

    fn temporary_path(&mut self) -> PathBuf {
        self.next_file += 1;
        self.scratch.join(format!("tmp_{}", self.next_file))
    }

    pub fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| CowFsError::FileSystem.at(&path))?;
        self.require_dir(parent)?;
        let storage = match self.nodes.get(&path) {
            Some(Node::File(file)) if file.is_copy => file.storage.clone(),
            Some(Node::File(file)) => {
                let original = file.storage.clone();
                let storage = self.temporary_path();
                copy_attributes(&original, &storage)?;
                storage
            }
            Some(Node::Directory(_)) => return Err(CowFsError::FileSystem.at(&path)),
            None => self.temporary_path(),
        };
        fs::write(&storage, bytes)?;
        self.nodes.insert(
            path,
            Node::File(FileNode {
                storage,
                is_copy: true,
            }),
        );
        Ok(())
    }

    pub(crate) fn install_file(&mut self, path: &Path, staged: &Path) -> io::Result<()> {
        let path = self.path(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| CowFsError::FileSystem.at(&path))?;
        self.require_dir(parent)?;
        let storage = match self.nodes.get(&path) {
            Some(Node::File(file)) if file.is_copy => file.storage.clone(),
            Some(Node::Directory(_)) => return Err(CowFsError::FileSystem.at(&path)),
            _ => self.temporary_path(),
        };
        fs::rename(staged, &storage)?;
        self.nodes.insert(
            path,
            Node::File(FileNode {
                storage,
                is_copy: true,
            }),
        );
        Ok(())
    }

    /// Create an independent file, preserving its basic attributes.
    pub fn copy_file(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        let to = self.path(to)?;
        let parent = to
            .parent()
            .ok_or_else(|| CowFsError::AlreadyExists.at(&to))?;
        self.require_dir(parent)?;
        if self.nodes.contains_key(&to) {
            return Err(CowFsError::AlreadyExists.at(&to));
        }
        let from = self.backing_file(from)?.to_owned();
        let storage = self.temporary_path();
        copy_attributes(&from, &storage)?;
        self.nodes.insert(
            to,
            Node::File(FileNode {
                storage,
                is_copy: true,
            }),
        );
        Ok(())
    }

    pub fn rename(
        &mut self,
        from: &Path,
        to: &Path,
        replace: bool,
        atomic: bool,
    ) -> io::Result<()> {
        let from = self.path(from)?;
        let to = self.path(to)?;
        if from.as_os_str().is_empty() {
            return Err(CowFsError::FileSystem.at(&from));
        }
        if atomic {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "CowFs does not support atomic move",
            ));
        }
        if !self.nodes.contains_key(&from) {
            return Err(CowFsError::NoSuchFile.at(&from));
        }
        let parent = to
            .parent()
            .ok_or_else(|| CowFsError::AlreadyExists.at(&to))?;
        self.require_dir(parent)?;
        if from == to {
            return Ok(());
        }
        if to.starts_with(&from) || from.starts_with(&to) {
            return Err(CowFsError::IllegalArgument.at(&to));
        }
        if self.nodes.contains_key(&to) {
            if !replace {
                return Err(CowFsError::AlreadyExists.at(&to));
            }
            self.remove(&to)?;
        }
        let moving: Vec<_> = self
            .nodes
            .keys()
            .filter(|p| p.starts_with(&from))
            .cloned()
            .collect();
        for old in moving {
            let suffix = old.strip_prefix(&from).expect("selected move descendant");
            let target = if suffix.as_os_str().is_empty() {
                to.clone()
            } else {
                to.join(suffix)
            };
            let node = self.nodes.remove(&old).expect("selected move node");
            self.nodes.insert(target, node);
        }
        Ok(())
    }

    pub fn remove(&mut self, path: &Path) -> io::Result<()> {
        let path = self.path(path)?;
        if path.as_os_str().is_empty() {
            return Err(CowFsError::FileSystem.at(&path));
        }
        match self.nodes.get(&path) {
            Some(Node::Directory(_))
                if self
                    .nodes
                    .keys()
                    .any(|p| p.parent() == Some(path.as_path())) =>
            {
                return Err(CowFsError::DirectoryNotEmpty.at(&path));
            }
            Some(Node::File(file)) if file.is_copy => fs::remove_file(&file.storage)?,
            Some(_) => {}
            None => return Err(CowFsError::NoSuchFile.at(&path)),
        }
        self.nodes.remove(&path);
        Ok(())
    }

    pub fn collect_move_operations(&self, output: &Path) -> Moves {
        let mut moves = Moves::default();
        for (path, node) in &self.nodes {
            if path.as_os_str().is_empty() {
                continue;
            }
            let to = output.join(path);
            match node {
                Node::Directory(_) => moves.directories.push(to),
                Node::File(file) => {
                    let movement = FileMove {
                        from: file.storage.clone(),
                        to,
                    };
                    if file.is_copy {
                        moves.copied_files.push(movement);
                    } else {
                        moves.preexisting_files.push(movement);
                    }
                }
            }
        }
        moves
    }
}

impl Drop for CopyOnWriteFileSystem {
    fn drop(&mut self) {
        if !self.closed {
            let _ = fs::remove_dir_all(&self.scratch);
        }
    }
}

fn copy_attributes(source: &Path, target: &Path) -> io::Result<()> {
    let meta = fs::metadata(source)?;
    fs::copy(source, target)?;
    let mut times = FileTimes::new();
    if let Ok(time) = meta.accessed() {
        times = times.set_accessed(time);
    }
    if let Ok(time) = meta.modified() {
        times = times.set_modified(time);
    }
    File::open(target)?.set_times(times)
}

pub(crate) fn regular(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
}

pub(crate) fn hard_link_files(moves: &[FileMove]) -> io::Result<()> {
    for movement in moves {
        if !movement.to.try_exists()? {
            if !regular(&movement.from) {
                return Err(CowFsError::NoSuchFile.at(&movement.from));
            }
            fs::hard_link(&movement.from, &movement.to)?;
        }
    }
    Ok(())
}

pub(crate) fn move_files_with_retry(moves: &[FileMove]) -> io::Result<()> {
    for movement in moves {
        if movement.from.try_exists()? || !movement.to.try_exists()? {
            if !regular(&movement.from) {
                return Err(CowFsError::NoSuchFile.at(&movement.from));
            }
            fs::rename(&movement.from, &movement.to)?;
        }
    }
    Ok(())
}

pub(crate) fn try_revert_moves(moves: &[FileMove]) -> Vec<FileMove> {
    moves
        .iter()
        .filter(|movement| {
            if !movement.to.exists() && movement.from.exists() {
                return false;
            }
            !regular(&movement.to)
                || !(0..10).any(|_| {
                    fs::rename(&movement.to, &movement.from).is_ok() && regular(&movement.from)
                })
        })
        .cloned()
        .collect()
}
