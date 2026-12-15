//! Global SavedData for stopwatches. All operations take monotonic milliseconds
//! so an entire checkpoint uses one time and time offline never accrues.

use crate::chunk::DATA_VERSION;
use crate::commands::stopwatch_id;
use crate::level::saved::{data, lab_is_copy, read_saved, write_saved};
use crate::level::{LevelSave, LevelSource};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FILE: &str = "stopwatches.dat";

#[derive(Clone, Copy, Debug)]
pub struct Stopwatch {
    pub creation_ms: i64,
    pub accumulated_ms: i64,
}

impl Stopwatch {
    pub fn elapsed_ms(&self, now_ms: i64) -> i64 {
        self.accumulated_ms
            .wrapping_add(now_ms.wrapping_sub(self.creation_ms))
    }
}

#[derive(Clone, Debug, Default)]
struct State {
    directory: PathBuf,
    template: Arc<Compound>,
    watches: HashMap<String, Stopwatch>,
}

impl State {
    // Stopwatches.pack uses TreeMap and Identifier compares path first.
    fn ordered(&self) -> Vec<(&String, &Stopwatch)> {
        fn key(id: &str) -> (&str, &str) {
            let (namespace, path) = id.split_once(':').expect("canonical stopwatch id");
            (path, namespace)
        }
        let mut entries: Vec<_> = self.watches.iter().collect();
        entries.sort_unstable_by(|a, b| key(a.0).cmp(&key(b.0)));
        entries
    }
}

#[derive(Debug)]
pub struct Stopwatches {
    state: Arc<State>,
    dirty: bool,
}

#[derive(Debug)]
pub struct Snapshot {
    state: Arc<State>,
    now_ms: i64,
}

impl Stopwatches {
    pub(crate) fn inactive() -> Self {
        Self {
            state: Arc::default(),
            dirty: false,
        }
    }

    /// The caller holds the world lock. Import only from the global save
    /// directory in a copied world and publish only to the outer lab.
    pub fn open_disposable(root: &Path, now_ms: i64) -> io::Result<Self> {
        let copy = lab_is_copy(root)?;
        let directory = root.canonicalize()?;
        let mut saved = read_saved(&directory, FILE)?;
        if saved.is_none() && copy {
            let world = directory.join("world");
            let level = LevelSave::inspect(&world)?;
            level.metadata.require_current()?;
            if level.source != LevelSource::Primary {
                return Err(invalid(
                    "missing primary level metadata for stopwatch import",
                ));
            }
            saved = read_saved(&world, FILE)?;
        }
        // SavedDataStorage.computeIfAbsent marks a newly created value dirty.
        let dirty = saved.is_none();
        let mut watches = HashMap::new();
        let template = if let Some(mut root) = saved {
            data(&root)?;
            let Some(Tag::Compound(fields)) = root.get_mut("data") else {
                unreachable!("validated saved data")
            };
            let Some(Tag::Compound(entries)) = fields.remove("stopwatches") else {
                return Err(invalid("missing or invalid stopwatches compound"));
            };
            for (name, tag) in entries.iter() {
                let id = stopwatch_id(&name.to_string_lossy())
                    .ok_or_else(|| invalid("invalid stopwatch id"))?;
                let &Tag::Long(accumulated_ms) = tag else {
                    return Err(invalid("invalid stopwatch elapsed milliseconds"));
                };
                let watch = Stopwatch {
                    creation_ms: now_ms,
                    accumulated_ms,
                };
                if watches.insert(id, watch).is_some() {
                    return Err(invalid("duplicate stopwatch id"));
                }
            }
            root
        } else {
            [
                ("DataVersion", Tag::Int(DATA_VERSION)),
                ("data", Tag::Compound(Compound::new())),
            ]
            .into_iter()
            .collect()
        };
        Ok(Self {
            state: Arc::new(State {
                directory,
                template: Arc::new(template),
                watches,
            }),
            dirty,
        })
    }

    fn start(&mut self, id: &str, now_ms: i64, restart: bool) -> bool {
        let Some(id) = stopwatch_id(id) else {
            return false;
        };
        if self.state.watches.contains_key(&id) != restart {
            return false;
        }
        Arc::make_mut(&mut self.state).watches.insert(
            id,
            Stopwatch {
                creation_ms: now_ms,
                accumulated_ms: 0,
            },
        );
        self.dirty = true;
        true
    }

    pub fn add(&mut self, id: &str, now_ms: i64) -> bool {
        self.start(id, now_ms, false)
    }

    pub fn restart(&mut self, id: &str, now_ms: i64) -> bool {
        self.start(id, now_ms, true)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let Some(id) = stopwatch_id(id) else {
            return false;
        };
        if !self.state.watches.contains_key(&id) {
            return false;
        }
        Arc::make_mut(&mut self.state).watches.remove(&id);
        self.dirty = true;
        true
    }

    pub fn elapsed_ms(&self, id: &str, now_ms: i64) -> Option<i64> {
        let watch = self.state.watches.get(&stopwatch_id(id)?)?;
        Some(watch.elapsed_ms(now_ms))
    }

    pub fn ids(&self) -> Vec<String> {
        self.state
            .ordered()
            .into_iter()
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Stopwatches.isDirty stays true while any stopwatch is running.
    pub fn snapshot(&self, now_ms: i64) -> Option<Snapshot> {
        (self.dirty || !self.state.watches.is_empty()).then(|| Snapshot {
            state: Arc::clone(&self.state),
            now_ms,
        })
    }

    /// An edit during I/O detaches the owner from this snapshot's generation.
    pub fn saved(&mut self, snapshot: &Snapshot) {
        if Arc::ptr_eq(&self.state, &snapshot.state) {
            self.dirty = false;
        }
    }
}

impl Snapshot {
    // Suggestions sort matching resources after filtering. Borrow keys from
    // this immutable generation instead of copying and sorting the whole map.
    pub(crate) fn names(&self) -> impl Iterator<Item = &String> {
        self.state.watches.keys()
    }

    /// Publish outside the owner, serialized with other world saves.
    pub fn save(&self) -> io::Result<()> {
        let entries = self
            .state
            .ordered()
            .into_iter()
            .map(|(id, watch)| (id.as_str(), Tag::Long(watch.elapsed_ms(self.now_ms))))
            .collect();
        let mut root = (*self.state.template).clone();
        let Some(Tag::Compound(fields)) = root.get_mut("data") else {
            unreachable!("validated saved data")
        };
        fields.insert("stopwatches", Tag::Compound(entries));
        write_saved(&self.state.directory, FILE, &root)
    }
}

#[test]
fn stale_stopwatch_ack_keeps_final_removal_dirty() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::write(
        root.join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let mut watches = Stopwatches::open_disposable(root, 0)?;
    assert!(watches.add("race", 10));
    let previous = watches.snapshot(25).unwrap();
    assert!(watches.remove("minecraft:race"));
    previous.save()?;
    watches.saved(&previous);
    let loaded = Stopwatches::open_disposable(root, 1000)?;
    assert_eq!(loaded.elapsed_ms("race", 1001), Some(16));

    let last = watches.snapshot(30).unwrap();
    last.save()?;
    watches.saved(&last);
    assert!(watches.snapshot(31).is_none());
    let loaded = Stopwatches::open_disposable(root, 2000)?;
    assert!(loaded.ids().is_empty());
    assert!(loaded.snapshot(2001).is_none());
    Ok(())
}
