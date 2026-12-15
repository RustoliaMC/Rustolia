use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use crate::nbt::{self, Compound, Limits, Tag};
use crate::storage::Compression;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SavedDataId {
    namespace: String,
    path: String,
}

impl SavedDataId {
    pub fn new(namespace: &str, path: &str) -> io::Result<Self> {
        let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b);
        if namespace.is_empty()
            || namespace == "."
            || namespace == ".."
            || !namespace.bytes().all(valid)
            || path.split('/').any(|part| {
                part.is_empty() || part == "." || part == ".." || !part.bytes().all(valid)
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid saved data identifier",
            ));
        }
        Ok(Self {
            namespace: namespace.to_owned(),
            path: path.to_owned(),
        })
    }

    pub fn parse(value: &str) -> io::Result<Self> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        Self::new(namespace, path)
    }
    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn path(&self) -> &str {
        &self.path
    }
}

pub(crate) const DISK_LIMIT: usize = 100 * 1024 * 1024;

pub(crate) fn read_tag_file(path: &Path, limit: usize) -> io::Result<Compound> {
    let file = crate::level::open_regular(path, false)?;
    let mut raw = Vec::new();
    file.take((limit as u64).saturating_add(1))
        .read_to_end(&mut raw)?;
    if raw.len() > limit {
        return Err(invalid("NBT file exceeds size limit"));
    }
    let raw = if raw.starts_with(&[0x1f, 0x8b]) {
        Compression::Gzip.decode(&raw, limit)?
    } else {
        raw
    };
    nbt::read_file(
        &raw,
        Limits {
            max_bytes: limit as u64,
            ..Limits::default()
        },
    )
    .map_err(invalid)
}

pub(crate) fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("missing output directory"))?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[derive(Default)]
struct Cache {
    data: BTreeMap<SavedDataId, Option<Tag>>,
    dirty: BTreeSet<SavedDataId>,
}

pub type SavedDataFixer =
    dyn Fn(&SavedDataId, i32, i32, Compound) -> io::Result<Compound> + Send + Sync;

pub struct SavedDataStorage {
    folder: PathBuf,
    data_version: i32,
    fixer: Option<Box<SavedDataFixer>>,
    cache: Mutex<Cache>,
}

impl SavedDataStorage {
    pub fn new(folder: impl Into<PathBuf>, data_version: i32) -> Self {
        Self {
            folder: folder.into(),
            data_version,
            fixer: None,
            cache: Mutex::default(),
        }
    }

    pub fn with_fixer(
        mut self,
        fixer: impl Fn(&SavedDataId, i32, i32, Compound) -> io::Result<Compound> + Send + Sync + 'static,
    ) -> Self {
        self.fixer = Some(Box::new(fixer));
        self
    }

    fn lock(&self) -> io::Result<MutexGuard<'_, Cache>> {
        self.cache
            .lock()
            .map_err(|_| io::Error::other("saved data cache lock poisoned"))
    }

    pub fn data_file(&self, id: &SavedDataId) -> PathBuf {
        self.folder
            .join(id.namespace())
            .join(format!("{}.dat", id.path()))
    }

    fn read(&self, id: &SavedDataId) -> io::Result<Option<Tag>> {
        let root = match read_tag_file(&self.data_file(id), DISK_LIMIT) {
            Ok(root) => root,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let old_version = match root.get("DataVersion") {
            Some(Tag::Int(value)) => *value,
            _ => 1343,
        };
        let root = if let Some(fixer) = &self.fixer {
            fixer(id, old_version, self.data_version, root)?
        } else {
            root
        };
        Ok(root.get("data").cloned())
    }

    fn cached<'a>(
        &self,
        cache: &'a mut Cache,
        id: &SavedDataId,
    ) -> io::Result<&'a mut Option<Tag>> {
        use std::collections::btree_map::Entry;
        Ok(match cache.data.entry(id.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(self.read(id)?),
        })
    }

    pub fn get(&self, id: &SavedDataId) -> io::Result<Option<Tag>> {
        let mut cache = self.lock()?;
        Ok(self.cached(&mut cache, id)?.clone())
    }
    pub fn set(&self, id: SavedDataId, value: Tag) -> io::Result<()> {
        let mut cache = self.lock()?;
        cache.dirty.insert(id.clone());
        cache.data.insert(id, Some(value));
        Ok(())
    }
    pub fn compute_if_absent(
        &self,
        id: &SavedDataId,
        make: impl FnOnce() -> Tag,
    ) -> io::Result<Tag> {
        self.update(id, |entry| entry.get_or_insert_with(make).clone())
    }
    fn update<T>(
        &self,
        id: &SavedDataId,
        change: impl FnOnce(&mut Option<Tag>) -> T,
    ) -> io::Result<T> {
        let mut cache = self.lock()?;
        let entry = self.cached(&mut cache, id)?;
        let previous = entry.clone();
        let value = change(entry);
        if previous.as_ref() != entry.as_ref() {
            cache.dirty.insert(id.clone());
        }
        Ok(value)
    }

    pub fn has_pending_writes(&self) -> io::Result<bool> {
        Ok(!self.lock()?.dirty.is_empty())
    }

    pub fn save_and_join(&self) -> io::Result<()> {
        let mut cache = self.lock()?;
        for id in cache.dirty.clone() {
            if let Some(Some(value)) = cache.data.get(&id) {
                let mut root = Compound::new();
                root.insert("data", value.clone());
                root.insert("DataVersion", Tag::Int(self.data_version));
                atomic_write(&self.data_file(&id), &nbt::encode_gzip_save(&root)?)?;
            }
            cache.dirty.remove(&id);
        }
        Ok(())
    }

    pub fn close(self) -> io::Result<()> {
        self.save_and_join()
    }
}

pub struct CommandStorage<'a> {
    saved: &'a SavedDataStorage,
    namespaces: Mutex<BTreeSet<String>>,
}

impl<'a> CommandStorage<'a> {
    pub fn new(saved: &'a SavedDataStorage) -> Self {
        Self {
            saved,
            namespaces: Mutex::default(),
        }
    }

    fn container_id(id: &SavedDataId) -> SavedDataId {
        SavedDataId {
            namespace: id.namespace.clone(),
            path: "command_storage".to_owned(),
        }
    }
    fn known(&self) -> io::Result<MutexGuard<'_, BTreeSet<String>>> {
        self.namespaces
            .lock()
            .map_err(|_| io::Error::other("command storage lock poisoned"))
    }
    fn contents(tag: &Tag) -> Option<&Compound> {
        match tag {
            Tag::Compound(root) => match root.get("contents") {
                Some(Tag::Compound(contents)) => Some(contents),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn get(&self, id: &SavedDataId) -> io::Result<Compound> {
        let Some(tag) = self.saved.get(&Self::container_id(id))? else {
            return Ok(Compound::new());
        };
        self.known()?.insert(id.namespace.clone());
        Ok(
            match Self::contents(&tag).and_then(|contents| contents.get(id.path())) {
                Some(Tag::Compound(value)) => value.clone(),
                _ => Compound::new(),
            },
        )
    }

    pub fn set(&self, id: &SavedDataId, data: Compound) -> io::Result<()> {
        self.saved.update(&Self::container_id(id), |cached| {
            let mut contents = cached
                .as_ref()
                .and_then(Self::contents)
                .cloned()
                .unwrap_or_default();
            if data.is_empty() {
                contents.remove(id.path());
            } else {
                contents.insert(id.path(), Tag::Compound(data));
            }
            let mut container = Compound::new();
            container.insert("contents", Tag::Compound(contents));
            *cached = Some(Tag::Compound(container));
        })?;
        self.known()?.insert(id.namespace.clone());
        Ok(())
    }

    pub fn keys(&self) -> io::Result<Vec<SavedDataId>> {
        let mut ids = Vec::new();
        let namespaces = self.known()?.clone();
        for namespace in namespaces {
            let container = SavedDataId::new(&namespace, "command_storage")?;
            if let Some(tag) = self.saved.get(&container)?
                && let Some(contents) = Self::contents(&tag)
            {
                ids.extend(contents.iter().filter_map(|(key, value)| {
                    matches!(value, Tag::Compound(_))
                        .then(|| SavedDataId::new(&namespace, &key.to_string_lossy()).ok())
                        .flatten()
                }));
            }
        }
        Ok(ids)
    }
}
