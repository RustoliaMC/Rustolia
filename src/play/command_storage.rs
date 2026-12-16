//! Canvas CommandStorage.Container is global SavedData, one entry per
//! namespace. Only the namespace enters the file path. A resource path such
//! as "test/a" remains a single key in data.contents.
use super::LocalServer;
use crate::chunk::DATA_VERSION;
use crate::commands::{
    data::{Feedback, Request},
    stopwatch_id,
};
use crate::level::saved::{data, read_saved_in, write_saved_in};
use crate::level::{LevelSave, LevelSource};
use crate::nbt::{self, Compound, Tag};
use crate::protocol::invalid;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

const FILE: &str = "command_storage.dat";

struct Container {
    root: Arc<Compound>,
    dirty: bool,
}

#[derive(Clone, Default)]
pub(super) struct Storage(Arc<Mutex<BTreeMap<String, Container>>>);

fn contents(root: &Compound) -> io::Result<&Compound> {
    match data(root)?.get("contents") {
        Some(Tag::Compound(entries)) => Ok(entries),
        _ => Err(invalid("invalid command storage contents")),
    }
}

fn empty() -> Compound {
    let fields = [("contents", Tag::Compound(Compound::new()))]
        .into_iter()
        .collect();
    [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect()
}

impl Storage {
    fn load(
        &self,
        directory: &Path,
        copy: bool,
        namespace: &str,
    ) -> io::Result<Option<Arc<Compound>>> {
        if let Some(cached) = self.0.lock().unwrap().get(namespace) {
            return Ok(Some(cached.root.clone()));
        }
        let mut saved = read_saved_in(directory, namespace, FILE)?;
        if copy && saved.is_none() && crate::level::MountedJava::lookup(directory)?.is_none() {
            let world = directory.join("world");
            let level = LevelSave::inspect(&world)?;
            level.metadata.require_current()?;
            if level.source != LevelSource::Primary {
                return Err(invalid(
                    "missing primary level metadata for command storage import",
                ));
            }
            saved = read_saved_in(&world, namespace, FILE)?;
        }
        let Some(root) = saved else {
            return Ok(None);
        };
        for (key, value) in contents(&root)?.iter() {
            if !matches!(value, Tag::Compound(_))
                || !key
                    .to_string_lossy()
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-/".contains(&c))
            {
                return Err(invalid("invalid command storage entry"));
            }
        }
        // Another load or edit can publish while this thread reads the file.
        let mut cache = self.0.lock().unwrap();
        let current = cache.entry(namespace.into()).or_insert_with(|| Container {
            root: Arc::new(root),
            dirty: false,
        });
        Ok(Some(current.root.clone()))
    }

    fn replace(
        &self,
        namespace: &str,
        previous: Option<&Arc<Compound>>,
        root: Compound,
    ) -> io::Result<()> {
        let mut cache = self.0.lock().unwrap();
        let current = cache.get(namespace);
        let unchanged = match (current, previous) {
            (Some(current), Some(previous)) => Arc::ptr_eq(&current.root, previous),
            (None, None) => true,
            _ => false,
        };
        if !unchanged {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "command storage changed during edit",
            ));
        }
        cache.insert(
            namespace.into(),
            Container {
                root: Arc::new(root),
                dirty: true,
            },
        );
        Ok(())
    }

    pub(super) fn save(&self, directory: &Path) -> io::Result<()> {
        let pending: Vec<_> = self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, value)| value.dirty)
            .map(|(namespace, value)| (namespace.clone(), value.root.clone()))
            .collect();
        let mut result = Ok(());
        for (namespace, root) in pending {
            if let Err(error) = write_saved_in(directory, &namespace, FILE, &root) {
                result = result.and(Err(error));
                continue;
            }
            let mut cache = self.0.lock().unwrap();
            if let Some(entry) = cache.get_mut(&namespace)
                && Arc::ptr_eq(&entry.root, &root)
            {
                entry.dirty = false;
            }
        }
        result
    }
}

fn prepare(
    previous: Option<&Arc<Compound>>,
    key: &str,
    edit: impl FnOnce(&mut Compound) -> io::Result<bool>,
) -> io::Result<Option<Compound>> {
    let mut root = previous
        .map(|root| root.as_ref())
        .cloned()
        .unwrap_or_else(empty);
    let Some(Tag::Compound(fields)) = root.get_mut("data") else {
        unreachable!("validated command storage")
    };
    let Some(Tag::Compound(entries)) = fields.get_mut("contents") else {
        unreachable!("validated command storage")
    };
    let mut entry = match entries.remove(key) {
        Some(Tag::Compound(value)) => value,
        _ => Compound::new(),
    };
    if !edit(&mut entry)? {
        return Ok(None);
    }
    if !entry.is_empty() {
        entries.insert(key, Tag::Compound(entry));
    }
    // Reject invalid tags, oversized strings and excessive nesting before
    // publishing the edit, including the surrounding SavedData compounds.
    nbt::write_file(&root).map_err(io::Error::other)?;
    Ok(Some(root))
}

impl Storage {
    pub(super) fn names(&self) -> Vec<String> {
        let snapshots: Vec<_> = self
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|(namespace, container)| (namespace.clone(), container.root.clone()))
            .collect();
        let mut names = Vec::new();
        for (namespace, root) in snapshots {
            if let Ok(entries) = contents(&root) {
                for (key, _) in entries.iter() {
                    names.push(format!("{namespace}:{}", key.to_string_lossy()));
                    if names.len() >= 1000 {
                        return names;
                    }
                }
            }
        }
        names
    }
}

impl super::dimensions::Worlds {
    /// Snapshot a storage source before dispatching a command to an entity.
    /// No file lookup or namespace lock runs on the destination tick owner.
    pub(super) fn data_source(&self, id: &str) -> io::Result<Compound> {
        let (namespace, key) = id
            .split_once(':')
            .ok_or_else(|| invalid("invalid storage ID"))?;
        let Some(root) = self.command_storage.load(
            &self.levels[0].directory,
            self.primary().copied(),
            namespace,
        )?
        else {
            return Ok(Compound::new());
        };
        Ok(match contents(&root)?.get(key) {
            Some(Tag::Compound(entry)) => entry.clone(),
            _ => Compound::new(),
        })
    }

    /// Preload files on the command worker. Take both immutable roots in
    /// one global turn, then publish an edit only if the target did not
    /// change during path expansion and serialization.
    pub(super) fn data_command(&self, request: Request) -> io::Result<Feedback> {
        let primary = self.primary();
        let time = primary
            .time
            .as_ref()
            .ok_or_else(|| invalid("missing clock"))?;
        let store = &self.command_storage;
        let crate::commands::data::Accessor::Storage(id) = &request.target else {
            return Err(invalid("invalid storage target"));
        };
        let (namespace, key) = id
            .split_once(':')
            .ok_or_else(|| invalid("invalid storage ID"))?;
        let source = request.source().and_then(|id| id.split_once(':'));
        for name in
            std::iter::once(namespace).chain(source.map(|(ns, _)| ns).filter(|ns| *ns != namespace))
        {
            let _ = store.load(&self.levels[0].directory, primary.copied(), name)?;
        }
        let read = Storage::clone(store);
        let target = namespace.to_owned();
        let other = source.map(|(ns, _)| ns.to_owned());
        let (previous, from) = time.on_global(primary, move |_| {
            let cache = read.0.lock().unwrap();
            let get = |name: &str| cache.get(name).map(|c| c.root.clone());
            Ok((get(&target), other.as_deref().and_then(get)))
        })?;
        let entry = if let (Some(root), Some((_, name))) = (from, source) {
            match contents(&root)?.get(name) {
                Some(Tag::Compound(value)) => value.clone(),
                _ => Compound::new(),
            }
        } else {
            Compound::new()
        };
        let namespace = namespace.to_owned();
        let key = key.to_owned();
        let mut feedback = None;
        let updated = prepare(previous.as_ref(), &key, |target| {
            let answer = request.apply(target, entry)?;
            let modified = matches!(answer, Feedback::Modified);
            feedback = Some(answer);
            Ok(modified)
        })?;
        if updated.is_some() {
            let mut next = updated;
            let write = Storage::clone(store);
            time.on_global(primary, move |_| {
                write.replace(
                    &namespace,
                    previous.as_ref(),
                    next.take()
                        .ok_or_else(|| invalid("duplicate command storage write"))?,
                )
            })?;
        }
        Ok(feedback.expect("edit provided a result"))
    }
}

impl LocalServer {
    /// As for stopwatches, Identifier.read supplies the default namespace.
    /// A single dot would alias the parent directory of every namespace.
    pub fn command_storage_id(raw: &str) -> Option<String> {
        stopwatch_id(raw).filter(|id| !id.starts_with(".:"))
    }

    /// Return an independent copy. Missing namespaces and keys are empty
    /// compounds and reading alone never schedules a new file for saving.
    pub fn command_storage(&self, id: &str) -> io::Result<Compound> {
        let id = Self::command_storage_id(id).ok_or_else(|| invalid("invalid storage ID"))?;
        let (namespace, key) = id.split_once(':').unwrap();
        let Some(root) =
            self.command_storage
                .load(&self.directory, self.world.copied(), namespace)?
        else {
            return Ok(Compound::new());
        };
        Ok(match contents(&root)?.get(key) {
            Some(Tag::Compound(entry)) => entry.clone(),
            _ => Compound::new(),
        })
    }

    /// An empty compound removes this ID, including the last ID in a namespace.
    pub fn set_command_storage(&self, id: &str, value: Compound) -> io::Result<()> {
        self.update_command_storage(id, |entry| {
            *entry = value;
            Ok(true)
        })?;
        Ok(())
    }

    /// Edit an independent snapshot outside all locks. Returning false or
    /// failing rolls back. Concurrent edits to the namespace yield WouldBlock.
    pub fn update_command_storage(
        &self,
        id: &str,
        edit: impl FnOnce(&mut Compound) -> io::Result<bool>,
    ) -> io::Result<bool> {
        let id = Self::command_storage_id(id).ok_or_else(|| invalid("invalid storage ID"))?;
        let (namespace, key) = id.split_once(':').unwrap();
        let previous =
            self.command_storage
                .load(&self.directory, self.world.copied(), namespace)?;
        let Some(root) = prepare(previous.as_ref(), key, edit)? else {
            return Ok(false);
        };
        self.command_storage
            .replace(namespace, previous.as_ref(), root)?;
        Ok(true)
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn command_storage_namespaces_autosave_and_reload() -> io::Result<()> {
    use crate::config::Autosave;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};

    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let world = tempfile::tempdir()?;
    let root = world.path();
    let host = LocalServer::start(root, 0, registry.clone())?;
    let disabled = Autosave {
        autosave_command_storage: false,
        ..Autosave::default()
    };
    let entry = |n| Compound::from_iter([("n", Tag::Int(n))]);
    let saved = |namespace| -> io::Result<Compound> {
        let root = read_saved_in(root, namespace, FILE)?.unwrap();
        Ok(contents(&root)?.clone())
    };
    let check = |namespace, n| -> io::Result<()> {
        assert_eq!(
            saved(namespace)?.get("path/sub"),
            Some(&Tag::Compound(entry(n)))
        );
        Ok(())
    };
    assert!(host.command_storage("read_only:missing")?.is_empty());
    host.set_command_storage("path/sub", entry(1))?;
    host.set_command_storage("custom:path/sub", entry(2))?;
    host.autosave(&disabled)?;
    for namespace in ["minecraft", "custom"] {
        assert!(!root.join("data").join(namespace).join(FILE).try_exists()?);
    }
    host.autosave(&Autosave::default())?;
    assert!(!root.join("data/read_only").try_exists()?);
    check("minecraft", 1)?;
    check("custom", 2)?;

    assert!(!host.update_command_storage("path/sub", |value| {
        *value = entry(99);
        Ok(false)
    })?);
    assert_eq!(host.command_storage("minecraft:path/sub")?, entry(1));
    host.set_command_storage("path/sub", entry(3))?;
    host.set_command_storage("custom:path/sub", Compound::new())?;
    host.autosave(&disabled)?;
    check("minecraft", 1)?;
    check("custom", 2)?;
    host.save_all(true)?;
    check("minecraft", 3)?;
    assert!(saved("custom")?.is_empty());
    host.set_command_storage("custom:path/sub", entry(4))?;
    host.shutdown()?;
    check("custom", 4)?;

    let host = LocalServer::start(root, 0, registry)?;
    assert_eq!(host.command_storage("path/sub")?, entry(3));
    assert_eq!(host.command_storage("custom:path/sub")?, entry(4));
    host.shutdown()
}

#[test]
fn command_storage_rejects_namespace_aliases_and_stale_edits() -> io::Result<()> {
    for id in [".:bad", "..:bad", "../other:bad", "BAD:key", "a:b:c"] {
        assert!(LocalServer::command_storage_id(id).is_none());
    }
    // Only the namespace is a directory. The path is an opaque NBT key.
    assert_eq!(
        LocalServer::command_storage_id("../ok").as_deref(),
        Some("minecraft:../ok")
    );
    let storage = Storage::default();
    let root = tempfile::tempdir()?;
    storage.replace("custom", None, empty())?;
    let old = storage.load(root.path(), false, "custom")?.unwrap();
    storage.replace("custom", Some(&old), empty())?;
    let error = storage.replace("custom", Some(&old), empty()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    Ok(())
}
