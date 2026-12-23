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
use std::collections::{HashMap, HashSet};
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
    metadata_dirty: bool,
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
    rendered: HashSet<i32>,
}

impl State {
    fn loaded(&mut self, id: i32) -> Option<Arc<MapData>> {
        let entry = self.loaded.get_mut(&id)?;
        entry.used = true;
        entry.preview.is_none().then(|| entry.map.clone())
    }
}

pub type InitializeMap = Arc<dyn Fn(i32, &str) + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginMapCursor {
    pub kind: String,
    pub x: i8,
    pub y: i8,
    pub rotation: u8,
    pub caption: Option<String>,
}

pub struct PluginMapRender {
    pub colors: Vec<u8>,
    pub cursors: Vec<PluginMapCursor>,
    pub include_native: bool,
}

pub type RenderMap = Arc<
    dyn Fn(crate::level::BuiltinDimension, i32, i32, &MapData) -> Option<PluginMapRender>
        + Send + Sync,
>;

pub struct MapStore {
    directory: PathBuf,
    state: Mutex<State>,
    // Serialize cold reads with saves so a read cannot publish a stale
    // disk revision after the corresponding cache entry was evicted.
    disk: Mutex<()>,
    initialize: Option<InitializeMap>,
}

impl std::fmt::Debug for MapStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("MapStore").finish_non_exhaustive()
    }
}

impl MapStore {
    pub fn open(root: &Path) -> io::Result<Self> {
        Self::open_with_events(root, None)
    }

    pub(crate) fn open_with_events(root: &Path, initialize: Option<InitializeMap>) -> io::Result<Self> {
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
                rendered: HashSet::new(),
            }),
            disk: Mutex::new(()),
            initialize,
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
        let dimension = map.dimension.clone();
        let id = Self::insert_locked(&mut self.state.lock().unwrap(), map, original, banners)?;
        self.notify_initialized(id, &dimension);
        Ok(id)
    }

    fn notify_initialized(&self, id: i32, dimension: &str) {
        if let Some(initialize) = &self.initialize {
            initialize(id, dimension);
        }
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
                metadata_dirty: false,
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

    pub fn create_configured(
        &self,
        center: [i32; 2],
        dimension: &str,
        scale: u8,
        tracking: bool,
        unlimited: bool,
    ) -> io::Result<i32> {
        if scale > 4 {
            return Err(invalid("invalid map scale"));
        }
        self.insert(MapData::fresh(center[0], center[1], scale, tracking, unlimited, dimension.into()))
    }

    pub fn edit_metadata(&self, id: i32, edit: impl FnOnce(&mut MapData)) -> io::Result<bool> {
        let Some(mut state) = self.resident(id)? else {
            return Ok(false);
        };
        let entry = state.loaded.get_mut(&id).unwrap();
        let mut next = (*entry.map).clone();
        edit(&mut next);
        if next.scale > 4 || next.colors != entry.map.colors {
            return Err(invalid("invalid map metadata update"));
        }
        if next != *entry.map {
            entry.map = Arc::new(next);
            entry.metadata_dirty = true;
            entry.dirty = true;
        }
        Ok(true)
    }

    pub fn set_plugin_renderer(&self, id: i32, enabled: bool) {
        let mut state = self.state.lock().unwrap();
        if enabled {
            if state.loaded.contains_key(&id) || state.files.contains_key(&id) {
                state.rendered.insert(id);
            }
        } else {
            state.rendered.remove(&id);
        }
    }

    pub(crate) fn has_plugin_renderer(&self, id: i32) -> bool {
        self.state.lock().unwrap().rendered.contains(&id)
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
        self.load(id, true)
    }

    /// The plugin cache dispatches its initialization event after publishing
    /// the Java view, so a lookup from that event can reuse the same view.
    pub fn get_for_plugin(&self, id: i32) -> io::Result<Option<Arc<MapData>>> {
        self.load(id, false)
    }

    fn load(&self, id: i32, notify: bool) -> io::Result<Option<Arc<MapData>>> {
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
                metadata_dirty: false,
                used: true,
            },
        );
        drop(_read);
        if notify {
            self.notify_initialized(id, &map.dimension);
        }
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
            if entry.metadata_dirty {
                entry.map.write_metadata(&mut root);
            }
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
            if Arc::ptr_eq(&current.map, &entry.map) {
                current.metadata_dirty = false;
            }
            // An edit during the write created a different Arc.
            current.frames.dirty = !Arc::ptr_eq(&current.frames.rows, &entry.frames.rows);
            current.banners.dirty = !Arc::ptr_eq(&current.banners.rows, &entry.banners.rows);
            current.dirty = current.frames.dirty
                || current.banners.dirty
                || !Arc::ptr_eq(&current.map, &entry.map);
        }
        if let Some((last, original, raw, location, discovered)) = index {
            let mut root = data::index(last, original.as_deref());
            if let Some(discovered) = &discovered {
                explorer::write(&mut root, discovered);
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
            state.index_dirty = state.last != last
                || match (&state.discovered, &discovered) {
                    (Some(current), Some(saved)) => !Arc::ptr_eq(current, saved),
                    (None, None) => false,
                    _ => true,
                };
        }
        Ok(())
    }
}

#[test]
fn plugin_maps_share_allocation_and_persist_metadata() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    std::fs::write(directory.path().join("rustolia.terrain"), crate::generation::MARKER)?;
    let (send, events) = std::sync::mpsc::channel();
    let maps = MapStore::open_with_events(
        directory.path(),
        Some(Arc::new(move |id, dimension| send.send((id, dimension.to_owned())).unwrap())),
    )?;
    let native = maps.create(4, 5)?;
    let plugin = maps.create_configured([-12, 37], "minecraft:the_nether", 3, false, false)?;
    assert_eq!(plugin, native + 1);
    assert_eq!(events.try_recv().unwrap(), (native, "minecraft:overworld".into()));
    assert_eq!(events.try_recv().unwrap(), (plugin, "minecraft:the_nether".into()));
    let view = maps.get(plugin)?.unwrap();
    assert_eq!((view.x, view.z, view.scale), (448, 448, 3));
    assert!(!view.tracking && !view.unlimited);
    maps.save()?;
    assert!(maps.edit_metadata(plugin, |data| {
        data.x = -120;
        data.locked = true;
        data.tracking = true;
    })?);
    assert_eq!(view.x, 448);
    maps.save()?;
    drop(maps);
    let reopened = MapStore::open(directory.path())?;
    let view = reopened.get(plugin)?.unwrap();
    assert_eq!(view.x, -120);
    assert_eq!(view.dimension, "minecraft:the_nether");
    assert!(view.locked && view.tracking);
    assert_eq!(reopened.create(0, 0)?, plugin + 1);
    Ok(())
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
