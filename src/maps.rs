//! Shared MapIndex and on-demand MapItemSavedData for one disposable save.
//! The connection threads load maps. Cache lookups, allocation and edits
//! use only the short state lock. File I/O never holds that lock.
mod banners;
pub(crate) use banners::MapBanner;
pub mod colors;
mod data;
mod disk;
mod explorer;
pub(crate) use explorer::MapPreview;
mod frames;
pub(crate) use frames::MapFrame;
#[cfg(test)]
mod tests;
pub use data::MapData;

use crate::level::{LevelSave, LevelSource, saved::lab_is_copy};
use crate::nbt::Compound;
use crate::protocol::invalid;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    Outer,
    Copy,
}

#[derive(Clone, Debug)]
struct Cached {
    map: Arc<MapData>,
    preview: Option<Arc<MapPreview>>,
    frames: frames::Frames,
    banners: banners::Banners,
    original: Option<Arc<Compound>>,
    raw_original: Option<Arc<Compound>>,
    dirty: bool,
    used: bool,
}

#[derive(Debug)]
struct State {
    last: i32,
    index: Option<Arc<Compound>>,
    raw_index: Option<Arc<Compound>>,
    index_location: Option<Location>,
    index_dirty: bool,
    discovered: Option<Arc<explorer::Discovered>>,
    files: HashMap<i32, Location>,
    loaded: HashMap<i32, Cached>,
}

impl State {
    fn loaded(&mut self, id: i32) -> Option<Arc<MapData>> {
        let entry = self.loaded.get_mut(&id)?;
        entry.used = true;
        entry.preview.is_none().then(|| entry.map.clone())
    }
}

#[derive(Debug)]
pub struct MapStore {
    directory: PathBuf,
    state: Mutex<State>,
    // Serialize cold reads with saves so a read cannot publish a stale
    // disk revision after the corresponding cache entry was evicted.
    disk: Mutex<()>,
}

impl MapStore {
    pub fn open(root: &Path) -> io::Result<Self> {
        let copy = lab_is_copy(root)?;
        let directory = root.canonicalize()?;
        let mut files = HashMap::new();
        let mut last = -1;
        let mut index = None;
        let mut raw_index = None;
        let mut index_location = None;
        // Both the inner and outer trees reserve IDs. A saved outer map
        // shadows the copied file at that ID without modifying the copy.
        let mut scan = |root: &Path, source| -> io::Result<()> {
            disk::scan(root, |id| {
                files.insert(id, source);
                last = last.max(id);
            })?;
            if let Some((root, raw)) = disk::read_upgraded(root, disk::INDEX)? {
                last = last.max(data::last_id(&root)?);
                index = Some(Arc::new(root));
                raw_index = raw.map(Arc::new);
                index_location = Some(source);
            }
            Ok(())
        };
        if copy {
            let world = directory.join("world");
            let save = LevelSave::inspect(&world)?;
            save.metadata.require_current()?;
            if save.source != LevelSource::Primary {
                return Err(invalid("missing primary level metadata for map import"));
            }
            scan(&world, Location::Copy)?;
        }
        scan(&directory, Location::Outer)?;
        Ok(Self {
            directory,
            state: Mutex::new(State {
                last,
                discovered: explorer::read(index.as_deref()).map(Arc::new),
                index,
                raw_index,
                index_location,
                index_dirty: false,
                files,
                loaded: HashMap::new(),
            }),
            disk: Mutex::new(()),
        })
    }

    fn insert(&self, map: MapData) -> io::Result<i32> {
        self.insert_with_template(map, None, Default::default())
    }

    // A template carries copied banner metadata until the first save.
    // A new ID has no entry in files, so it still uses persist_noclobber.
    fn insert_with_template(
        &self,
        map: MapData,
        original: Option<Arc<Compound>>,
        banners: banners::Banners,
    ) -> io::Result<i32> {
        Self::insert_locked(&mut self.state.lock().unwrap(), map, original, banners)
    }

    fn insert_locked(
        state: &mut State,
        map: MapData,
        original: Option<Arc<Compound>>,
        banners: banners::Banners,
    ) -> io::Result<i32> {
        let id = state
            .last
            .checked_add(1)
            .ok_or_else(|| invalid("map IDs exhausted"))?;
        state.last = id;
        state.index_dirty = true;
        state.loaded.insert(
            id,
            Cached {
                map: Arc::new(map),
                preview: None,
                frames: frames::Frames::load(original.as_deref()),
                banners,
                original,
                raw_original: None,
                dirty: true,
                used: true,
            },
        );
        Ok(id)
    }

    pub fn create(&self, x: i32, z: i32) -> io::Result<i32> {
        self.create_in(x, z, crate::level::BuiltinDimension::Overworld)
    }

    pub fn create_in(
        &self,
        x: i32,
        z: i32,
        dimension: crate::level::BuiltinDimension,
    ) -> io::Result<i32> {
        self.insert(MapData::fresh(x, z, 0, true, false, dimension.id().into()))
    }

    /// MapExtendingRecipe checks scale < 4 before assembly. The later
    /// MapItemSavedData.scaled call itself clamps the new scale to 4.
    pub fn scale(&self, id: i32) -> io::Result<Option<i32>> {
        let Some(source) = self.get(id)? else {
            return Ok(None);
        };
        self.insert(MapData::fresh(
            source.x,
            source.z,
            (source.scale + 1).min(4),
            source.tracking,
            source.unlimited,
            source.dimension.clone(),
        ))
        .map(Some)
    }

    /// MapItem.lockMap snapshots the map at the time the result is taken.
    /// The cartography menu separately checks eligibility for its preview.
    pub fn lock_map(&self, id: i32) -> io::Result<Option<i32>> {
        let source = {
            let Some(state) = self.resident(id)? else {
                return Ok(None);
            };
            state.loaded[&id].clone()
        };
        let mut locked = (*source.map).clone();
        locked.locked = true;
        let mut banners = source.banners;
        let pending = banners.dirty.then(|| {
            let mut root = source.map.encode(source.original.as_deref());
            banners.save(&mut root);
            root
        });
        let template = locked.locked_template(pending.as_ref().or(source.original.as_deref()))?;
        banners.dirty = false;
        self.insert_with_template(locked, template.map(Arc::new), banners)
            .map(Some)
    }

    /// Memory-only lookup for tick owners. A caller retaining the Arc
    /// keeps a clean map resident even across a save.
    pub fn loaded(&self, id: i32) -> Option<Arc<MapData>> {
        self.state.lock().unwrap().loaded(id)
    }

    pub fn get(&self, id: i32) -> io::Result<Option<Arc<MapData>>> {
        {
            let mut state = self.state.lock().unwrap();
            if let Some(map) = state.loaded(id) {
                return Ok(Some(map));
            }
            if let Some(entry) = state.loaded.get(&id) {
                let mut snapshot = entry.clone();
                drop(state);
                self.render_preview(id, &mut snapshot);
                return Ok(Some(snapshot.map));
            }
            if !state.files.contains_key(&id) {
                return Ok(None);
            }
        }
        let _read = self.disk.lock().unwrap();
        // Both the map and the location can change while waiting. A
        // concurrent save can promote a copied file to the outer tree.
        let location = {
            let mut state = self.state.lock().unwrap();
            if let Some(map) = state.loaded(id) {
                return Ok(Some(map));
            }
            state.files[&id]
        };
        let root = match location {
            Location::Outer => self.directory.clone(),
            Location::Copy => {
                crate::level::check_directory(&self.directory)?;
                self.directory.join("world")
            }
        };
        let (original, raw) = disk::read_upgraded(&root, &format!("{id}.dat"))?
            .ok_or_else(|| invalid("saved map disappeared during play"))?;
        let map = Arc::new(MapData::decode(&original)?);
        let banners = banners::Banners::load(&original);
        self.state.lock().unwrap().loaded.insert(
            id,
            Cached {
                map: map.clone(),
                preview: None,
                frames: frames::Frames::load(Some(&original)),
                banners,
                original: Some(Arc::new(original)),
                raw_original: raw.map(Arc::new),
                dirty: false,
                used: true,
            },
        );
        Ok(Some(map))
    }

    fn resident(&self, id: i32) -> io::Result<Option<MutexGuard<'_, State>>> {
        loop {
            let mut state = self.state.lock().unwrap();
            if let Some(entry) = state.loaded.get_mut(&id)
                && entry.preview.is_none()
            {
                entry.used = true;
                return Ok(Some(state));
            }
            drop(state);
            if self.get(id)?.is_none() {
                return Ok(None);
            }
        }
    }

    /// Changes are indexed by x + 128*z. Validate the whole batch before
    /// publishing, and leave held snapshots valid for packet comparisons.
    pub fn paint(&self, id: i32, edits: &[(usize, u8)]) -> io::Result<bool> {
        if edits.iter().any(|&(pixel, _)| pixel >= data::PIXELS) {
            return Err(invalid("map pixel out of bounds"));
        }
        let Some(mut state) = self.resident(id)? else {
            return Ok(false);
        };
        let entry = state.loaded.get_mut(&id).unwrap();
        if entry.map.locked
            || edits
                .iter()
                .all(|&(pixel, color)| entry.map.colors[pixel] == color)
        {
            return Ok(false);
        }
        let pixels = &mut Arc::make_mut(&mut entry.map).colors;
        for &(pixel, color) in edits {
            pixels[pixel] = color;
        }
        entry.dirty = true;
        Ok(true)
    }

    /// Called by the save worker. Persist dirty pixels before the counter.
    /// A partial save is safe to reopen because startup reserves every file.
    pub fn save(&self) -> io::Result<()> {
        let _save = self.disk.lock().unwrap();
        let (index, mut dirty) = {
            let mut state = self.state.lock().unwrap();
            let index = state.index_dirty.then(|| {
                (
                    state.last,
                    state.index.clone(),
                    state.raw_index.clone(),
                    state.index_location,
                    state.discovered.clone(),
                )
            });
            // MapDataCache.unloadUnused keeps maps used this cycle and
            // held or dirty maps. Evict only clean, unreferenced entries.
            state.loaded.retain(|_, entry| {
                std::mem::take(&mut entry.used)
                    || entry.dirty
                    || !entry.frames.rows.is_empty()
                    || Arc::strong_count(&entry.map) > 1
            });
            let mut dirty = Vec::new();
            for (&id, entry) in &state.loaded {
                if entry.dirty {
                    dirty.push((id, entry.clone(), state.files.get(&id).copied()));
                }
            }
            (index, dirty)
        };
        dirty.sort_unstable_by_key(|&(id, _, _)| id);
        for (id, mut entry, location) in dirty {
            self.render_preview(id, &mut entry);
            let mut root = entry.map.encode(entry.original.as_deref());
            entry.frames.save(&mut root);
            entry.banners.save(&mut root);
            let previous = if location == Some(Location::Outer) {
                entry.raw_original.as_deref().or(entry.original.as_deref())
            } else {
                None
            };
            disk::write(&self.directory, &format!("{id}.dat"), previous, &root)?;
            let mut state = self.state.lock().unwrap();
            state.files.insert(id, Location::Outer);
            let current = state.loaded.get_mut(&id).unwrap();
            current.original = Some(Arc::new(root));
            current.raw_original = None;
            // An edit during the write created a different Arc.
            current.frames.dirty = !Arc::ptr_eq(&current.frames.rows, &entry.frames.rows);
            current.banners.dirty = !Arc::ptr_eq(&current.banners.rows, &entry.banners.rows);
            current.dirty = current.frames.dirty
                || current.banners.dirty
                || !Arc::ptr_eq(&current.map, &entry.map);
        }
        if let Some((last, original, raw, location, discovered)) = index {
            let mut root = data::index(last, original.as_deref());
            if let Some(discovered) = discovered {
                explorer::write(&mut root, &discovered);
            }
            let previous = if location == Some(Location::Outer) {
                raw.as_deref().or(original.as_deref())
            } else {
                None
            };
            disk::write(&self.directory, disk::INDEX, previous, &root)?;
            let mut state = self.state.lock().unwrap();
            state.index = Some(Arc::new(root));
            state.raw_index = None;
            state.index_location = Some(Location::Outer);
            state.index_dirty = state.last != last;
        }
        Ok(())
    }
}

#[test]
fn older_map_and_index_upgrade_before_decoding_and_keep_the_disk_baseline() -> io::Result<()> {
    use crate::nbt::Tag;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::write(root.join("rustolia.terrain"), crate::generation::MARKER)?;
    let old_index: Compound = [("DataVersion", Tag::Int(1924)), ("map", Tag::Int(12))]
        .into_iter()
        .collect();
    disk::write(root, disk::INDEX, None, &old_index)?;

    let mut map = MapData::fresh(0, 0, 0, false, false, "minecraft:overworld".into());
    map.colors[7] = 22;
    let mut old_map = map.encode(None);
    old_map.insert("DataVersion", Tag::Int(2536));
    let Some(Tag::Compound(fields)) = old_map.get_mut("data") else {
        unreachable!();
    };
    fields.insert("dimension", Tag::Int(0));
    disk::write(root, "7.dat", None, &old_map)?;

    let maps = MapStore::open(root)?;
    assert_eq!(maps.create(0, 0)?, 13);
    assert_eq!(maps.get(7)?.as_deref(), Some(&map));
    assert!(maps.paint(7, &[(8, 40)])?);
    assert_eq!(disk::read(root, "7.dat")?, Some(old_map));
    assert_eq!(disk::read(root, disk::INDEX)?, Some(old_index));
    maps.save()?;

    let reopened = MapStore::open(root)?;
    map.colors[8] = 40;
    assert_eq!(reopened.get(7)?.as_deref(), Some(&map));
    assert_eq!(reopened.create(0, 0)?, 14);
    assert_eq!(
        disk::read(root, "7.dat")?.unwrap().get("DataVersion"),
        Some(&Tag::Int(crate::chunk::DATA_VERSION))
    );
    Ok(())
}
