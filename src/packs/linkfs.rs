//! Read-only virtual paths backed by an in-memory directory tree and host files.

use std::{
    collections::BTreeMap,
    fmt,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub struct LinkFSFileStore {
    pub name: String,
}

impl LinkFSFileStore {
    pub const fn store_type(&self) -> &'static str {
        "index"
    }
    pub const fn is_read_only(&self) -> bool {
        true
    }
    pub const fn total_space(&self) -> u64 {
        0
    }
    pub const fn usable_space(&self) -> u64 {
        0
    }
    pub const fn unallocated_space(&self) -> u64 {
        0
    }
    pub fn supports_view(&self, view: &str) -> bool {
        view == "basic"
    }
}

#[derive(Clone, Debug)]
pub enum PathContents {
    Missing,
    Relative,
    File(PathBuf),
    Directory(BTreeMap<String, PathContents>),
}

#[derive(Debug)]
struct Index {
    store: LinkFSFileStore,
    root: PathContents,
}

#[derive(Clone, Debug)]
pub struct LinkFileSystem(Arc<Index>);

impl LinkFileSystem {
    pub const SEPARATOR: &'static str = "/";
    pub fn builder() -> LinkFileSystemBuilder {
        LinkFileSystemBuilder::default()
    }
    pub fn provider(&self) -> LinkFSProvider {
        LinkFSProvider
    }
    pub fn store(&self) -> &LinkFSFileStore {
        &self.0.store
    }
    pub const fn is_read_only(&self) -> bool {
        true
    }
    pub const fn is_open(&self) -> bool {
        true
    }
    pub fn root_path(&self) -> LinkFSPath {
        LinkFSPath {
            fs: self.clone(),
            absolute: true,
            names: Vec::new(),
        }
    }

    pub fn get_path(&self, path: &str) -> io::Result<LinkFSPath> {
        if path == "/" {
            return Ok(self.root_path());
        }
        let absolute = path.starts_with('/');
        let names = path
            .strip_prefix('/')
            .unwrap_or(path)
            .split('/')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if names.iter().any(String::is_empty) {
            return Err(bad_path());
        }
        Ok(LinkFSPath {
            fs: self.clone(),
            absolute,
            names,
        })
    }
}

#[derive(Default)]
pub struct LinkFileSystemBuilder {
    children: BTreeMap<String, PathContents>,
}

impl LinkFileSystemBuilder {
    pub fn put(&mut self, path: &[&str], target: impl Into<PathBuf>) -> io::Result<&mut Self> {
        let Some((file, dirs)) = path.split_last() else {
            return Err(bad_path());
        };
        if path
            .iter()
            .any(|name| name.is_empty() || name.contains('/'))
        {
            return Err(bad_path());
        }
        let mut current = &mut self.children;
        for dir in dirs {
            let contents = current
                .entry((*dir).into())
                .or_insert_with(|| PathContents::Directory(BTreeMap::new()));
            if let PathContents::Directory(children) = contents {
                current = children;
            } else {
                *contents = PathContents::Directory(BTreeMap::new());
                let PathContents::Directory(children) = contents else {
                    unreachable!()
                };
                current = children;
            }
        }
        // Directory entries take precedence over file links with the same name.
        let leaf = current
            .entry((*file).into())
            .or_insert(PathContents::Missing);
        if !matches!(leaf, PathContents::Directory(_)) {
            *leaf = PathContents::File(target.into());
        }
        Ok(self)
    }

    pub fn build(self, name: impl Into<String>) -> LinkFileSystem {
        LinkFileSystem(Arc::new(Index {
            store: LinkFSFileStore { name: name.into() },
            root: PathContents::Directory(self.children),
        }))
    }
}

fn bad_path() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid link filesystem path")
}

#[derive(Clone, Debug)]
pub struct LinkFSPath {
    fs: LinkFileSystem,
    absolute: bool,
    names: Vec<String>,
}

impl LinkFSPath {
    pub fn file_system(&self) -> &LinkFileSystem {
        &self.fs
    }
    pub fn is_absolute(&self) -> bool {
        self.absolute
    }
    pub fn root(&self) -> Option<Self> {
        self.absolute.then(|| self.fs.root_path())
    }
    pub fn file_name(&self) -> Option<&str> {
        self.names.last().map(String::as_str)
    }
    pub fn names(&self) -> &[String] {
        &self.names
    }
    pub fn parent(&self) -> Option<Self> {
        if self.names.is_empty() || (!self.absolute && self.names.len() == 1) {
            return None;
        }
        let mut parent = self.clone();
        parent.names.pop();
        Some(parent)
    }
    pub fn subpath(&self, start: usize, end: usize) -> io::Result<Self> {
        let names = self
            .names
            .get(start..end)
            .filter(|names| !names.is_empty())
            .ok_or_else(bad_path)?;
        Ok(Self {
            fs: self.fs.clone(),
            absolute: false,
            names: names.to_vec(),
        })
    }
    pub fn starts_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.fs.0, &other.fs.0)
            && self.absolute == other.absolute
            && self.names.starts_with(&other.names)
    }
    pub fn ends_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.fs.0, &other.fs.0)
            && if other.absolute {
                self == other
            } else {
                self.names.ends_with(&other.names)
            }
    }
    pub fn resolve(&self, other: &Self) -> io::Result<Self> {
        if !Arc::ptr_eq(&self.fs.0, &other.fs.0) {
            return Err(bad_path());
        }
        if other.absolute {
            return Ok(other.clone());
        }
        let mut path = self.clone();
        path.names.extend_from_slice(&other.names);
        Ok(path)
    }
    pub fn join(&self, other: &str) -> io::Result<Self> {
        self.resolve(&self.fs.get_path(other)?)
    }
    pub fn relativize(&self, other: &Self) -> io::Result<Self> {
        if !other.starts_with(self) {
            return Err(bad_path());
        }
        other.subpath(self.names.len(), other.names.len())
    }
    pub fn normalize(&self) -> Self {
        self.clone()
    }
    pub fn to_absolute_path(&self) -> Self {
        Self {
            absolute: true,
            ..self.clone()
        }
    }
    pub fn to_real_path(&self) -> Self {
        self.to_absolute_path()
    }

    pub fn contents(&self) -> &PathContents {
        if !self.absolute {
            return &PathContents::Relative;
        }
        let mut node = &self.fs.0.root;
        for name in &self.names {
            match node {
                PathContents::Directory(children) => {
                    node = children.get(name).unwrap_or(&PathContents::Missing);
                }
                _ => return &PathContents::Missing,
            }
        }
        node
    }
    pub fn exists(&self) -> bool {
        matches!(
            self.contents(),
            PathContents::File(_) | PathContents::Directory(_)
        )
    }
    pub fn target_path(&self) -> Option<&Path> {
        match self.contents() {
            PathContents::File(path) => Some(path),
            _ => None,
        }
    }
    pub fn is_dir(&self) -> bool {
        matches!(self.contents(), PathContents::Directory(_))
    }
    pub fn to_uri(&self) -> String {
        fn escape(path: &str) -> String {
            use fmt::Write;
            let mut out = String::new();
            for b in path.bytes() {
                if b.is_ascii_alphanumeric() || b"/._-~".contains(&b) {
                    out.push(char::from(b));
                } else {
                    write!(out, "%{b:02X}").expect("writing to String");
                }
            }
            out
        }
        format!(
            "x-mc-link://{}{}",
            escape(&self.fs.store().name),
            escape(&self.to_absolute_path().to_string())
        )
    }
}

impl fmt::Display for LinkFSPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.absolute {
            f.write_str("/")?;
        }
        f.write_str(&self.names.join("/"))
    }
}
impl PartialEq for LinkFSPath {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.fs.0, &other.fs.0)
            && self.absolute == other.absolute
            && self.names == other.names
    }
}
impl Eq for LinkFSPath {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkFSAttributes {
    pub is_directory: bool,
}

impl LinkFSAttributes {
    pub const fn is_regular_file(&self) -> bool {
        !self.is_directory
    }
    pub const fn is_symbolic_link(&self) -> bool {
        false
    }
    pub const fn size(&self) -> u64 {
        0
    }
    pub const fn timestamp(&self) -> std::time::SystemTime {
        std::time::UNIX_EPOCH
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LinkFSProvider;

impl LinkFSProvider {
    pub const SCHEME: &'static str = "x-mc-link";
    pub fn open(&self, path: &LinkFSPath) -> io::Result<File> {
        let path = path.to_absolute_path();
        File::open(
            path.target_path()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.to_string()))?,
        )
    }
    pub fn read_dir(&self, path: &LinkFSPath) -> io::Result<Vec<LinkFSPath>> {
        let path = path.to_absolute_path();
        let PathContents::Directory(children) = path.contents() else {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                path.to_string(),
            ));
        };
        children.keys().map(|name| path.join(name)).collect()
    }
    pub fn read_attributes(&self, path: &LinkFSPath) -> io::Result<LinkFSAttributes> {
        match path.contents() {
            PathContents::Directory(_) => Ok(LinkFSAttributes { is_directory: true }),
            PathContents::File(_) => Ok(LinkFSAttributes {
                is_directory: false,
            }),
            _ => Err(io::ErrorKind::NotFound.into()),
        }
    }

    pub fn check_access(&self, path: &LinkFSPath, write_or_execute: bool) -> io::Result<()> {
        if write_or_execute {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if path.exists() {
            Ok(())
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }
    pub fn is_same_file(&self, first: &LinkFSPath, second: &LinkFSPath) -> bool {
        first == second
    }
    pub const fn is_hidden(&self, _path: &LinkFSPath) -> bool {
        false
    }
}
