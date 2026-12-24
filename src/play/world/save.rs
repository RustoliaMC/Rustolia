use super::super::roster::Pose;
use super::*;
use crate::chunk::DATA_VERSION;
use crate::crypto::sha256;
use crate::generation::{self, Generator};
use crate::level::{self, LevelSave, LevelSource, MarkerLock, SessionLock};
use crate::nbt;
use crate::storage::{self, Compression, RegionChunk, RegionFile, RegionPos};
use crate::weather::SavedWeather;
use crate::worldgen_density::blending::Blender;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Condvar;
use std::sync::atomic::AtomicU8;
use std::time::{SystemTime, UNIX_EPOCH};
mod activation;
pub(super) mod canvas;
#[cfg(all(test, target_os = "linux"))]
mod checkpoints;
mod copied;
mod dimension;
mod import;
mod java;
mod poi;
mod portal;
#[cfg(all(test, target_os = "linux"))]
mod settings;
mod spawn;
mod terrain;
mod world_pdc;
pub(super) use world_pdc::WorldPersistentData;
mod world_spawn;
pub use import::import_player;
pub(super) use world_spawn::{Compass, WorldSpawn};
pub(super) const MARKER: &[u8] = b"Rustolia disposable flat world v1\n";
pub(super) const REGION: RegionPos = RegionPos { x: 0, z: 0 };

pub(super) fn timestamp() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as u32
}

pub(super) struct Prepared {
    pub data: Arc<ChunkData>,
    pub editable: bool,
    pub generated: bool,
    pub resumed: bool,
    copy: Option<(Copies, Option<[u8; 32]>)>,
}

// A live publication may diverge from its disk image while a furnace is
// ticking. Bind the last durable image to the publication, not a viewer.
struct Baseline {
    publication: Weak<Snapshot>,
    // Newly generated Java terrain starts with an empty Anvil slot.
    digest: Option<[u8; 32]>,
}

type Copies = Arc<Mutex<HashMap<ChunkPos, Baseline>>>;

/// Keep the previous baseline until the owner has installed all replacements.
/// Dropping a receipt leaves an older, still-dirty publication unable to
/// overwrite a successful disk write that never reached the owner.
#[must_use]
pub(super) struct Receipt {
    copies: Copies,
    digests: Vec<(ChunkPos, [u8; 32])>,
}

const WAITING: u8 = 0;
const CLAIMED: u8 = 1;
const INSTALLED: u8 = 2;
const CLOSED: u8 = 3;

#[must_use]
pub(super) struct Installation(Option<Arc<AtomicU8>>);

impl Installation {
    pub(super) fn done(self) {
        if let Some(phase) = self.0 {
            phase.store(INSTALLED, Ordering::Release);
        }
    }
}

impl Receipt {
    fn acknowledge(self) {
        if !self.digests.is_empty() {
            let mut copies = self.copies.lock().unwrap();
            for (pos, digest) in self.digests {
                if let Some(entry) = copies.get_mut(&pos) {
                    entry.digest = Some(digest);
                }
            }
        }
    }

    pub(super) fn commit<T: Send + 'static>(
        self,
        world: &World,
        center: ChunkPos,
        apply: impl FnOnce(&mut Chunks, Installation) -> T + Send + 'static,
    ) -> io::Result<T> {
        if self.digests.is_empty() {
            return world.commit(center, move |chunks| apply(chunks, Installation(None)));
        }
        // Dispatch can time out while a callback is still running. Close
        // an unclaimed request and acknowledge only an installation already
        // signalled before the caller releases its file stripes. Later
        // notifications can fail or stall independently of the replacement.
        let phase = Arc::new(AtomicU8::new(WAITING));
        let owner = phase.clone();
        let result = world.commit(center, move |chunks| {
            owner
                .compare_exchange(WAITING, CLAIMED, Ordering::AcqRel, Ordering::Acquire)
                .ok()?;
            Some(apply(chunks, Installation(Some(owner))))
        });
        if phase.swap(CLOSED, Ordering::AcqRel) == INSTALLED {
            self.acknowledge();
        }
        result?.ok_or_else(|| io::Error::other("cancelled copied chunk publication"))
    }
}

impl Prepared {
    fn stored(data: ChunkData, editable: bool) -> Self {
        Self {
            data: Arc::new(data),
            editable,
            generated: false,
            resumed: false,
            copy: None,
        }
    }

    pub(super) fn publish(self, dirty: &Dirty) -> Published {
        let pos = self.data.pos();
        if let Some(pending) = dirty.pending(pos) {
            // A fresh view must not accept an external replacement as
            // the basis for unsaved changes from a previous view.
            return pending;
        }
        let publication = Arc::new(Snapshot::new(self.data, self.generated));
        if let Some((copies, digest)) = self.copy {
            let mut copies = copies.lock().unwrap();
            let previous = copies.insert(
                pos,
                Baseline {
                    publication: Arc::downgrade(&publication),
                    digest,
                },
            );
            if previous.is_none() && copies.len() >= 1024 && copies.len().is_multiple_of(64) {
                copies.retain(|_, entry| entry.publication.strong_count() > 0);
            }
        }
        publication
    }
}

#[derive(Default)]
struct GenerationActivity {
    workers: usize,
    background_workers: usize,
    foreground_waiters: usize,
    background_waiters: usize,
}

impl GenerationActivity {
    fn available(&self, limit: usize, foreground: bool) -> usize {
        let free = limit - self.workers;
        let background_floor = (limit / 3).max(1);
        let reserve = background_floor.saturating_sub(self.background_workers);
        if foreground && self.background_waiters != 0 {
            free.saturating_sub(reserve)
        } else if !foreground && self.foreground_waiters != 0 {
            free.min(reserve)
        } else {
            free
        }
    }
}

#[derive(Default)]
struct GenerationBudget {
    active: Mutex<GenerationActivity>,
    foreground: Condvar,
}

struct GenerationSlots<'a> {
    budget: &'a GenerationBudget,
    background: &'a Condvar,
    workers: usize,
    foreground: bool,
}

impl GenerationBudget {
    fn snapshot(&self) -> (usize, usize, usize) {
        let active = self.active.lock().unwrap();
        (
            active.workers,
            active.foreground_waiters,
            active.background_waiters,
        )
    }

    fn admit<'a>(
        &'a self,
        requested: usize,
        background: &'a Condvar,
        foreground: bool,
        limit: usize,
    ) -> GenerationSlots<'a> {
        let mut active = self.active.lock().unwrap();
        let available = if foreground {
            active.foreground_waiters += 1;
            &self.foreground
        } else {
            active.background_waiters += 1;
            background
        };
        let mut active = available
            .wait_while(active, |active: &mut GenerationActivity| {
                active.available(limit, foreground) == 0
            })
            .unwrap();
        let workers = requested.min(active.available(limit, foreground));
        active.workers += workers;
        if foreground {
            active.foreground_waiters -= 1;
            if active.foreground_waiters == 0 && active.workers < limit {
                background.notify_all();
            }
        } else {
            active.background_waiters -= 1;
            active.background_workers += workers;
            if active.workers < limit {
                self.foreground.notify_all();
            }
        }
        GenerationSlots {
            budget: self,
            background,
            workers,
            foreground,
        }
    }

    fn generate(
        &self,
        chunks: &mut Vec<Prepared>,
        mut missing: &[ChunkPos],
        background: &Condvar,
        foreground: bool,
        preload: Option<impl Fn(&[ChunkPos], usize) -> io::Result<()>>,
        build: impl Fn(ChunkPos) -> io::Result<Arc<ChunkData>> + Sync,
    ) -> io::Result<()> {
        if !missing.is_empty() && TickWorld::is_worker() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let generate = |batch: &[ChunkPos]| {
            batch
                .iter()
                .map(|&pos| {
                    Ok(Prepared {
                        data: build(pos)?,
                        editable: true,
                        generated: true,
                        resumed: false,
                        copy: None,
                    })
                })
                .collect::<io::Result<Vec<_>>>()
        };
        while !missing.is_empty() {
            let limit = streaming::terrain_workers();
            // A single requested chunk can use spare workers for its halo.
            let requested = if preload.is_some() && missing.len() == 1 {
                limit
            } else {
                missing.len()
            };
            let mut slots = self.admit(requested, background, foreground, limit);
            // Revisit admission after at most two columns per worker.
            // Capacity can become available while another caller builds.
            let (batch, remaining) = missing.split_at(missing.len().min(slots.workers * 2));
            missing = remaining;
            if let Some(preload) = &preload {
                preload(batch, slots.workers)?;
            }
            slots.keep(slots.workers.min(batch.len()));
            if slots.workers == 1 {
                chunks.extend(generate(batch)?);
                continue;
            }
            std::thread::scope(|scope| -> io::Result<()> {
                let workers = (0..slots.workers)
                    .map(|i| {
                        let start = i * batch.len() / slots.workers;
                        let end = (i + 1) * batch.len() / slots.workers;
                        let generate = &generate;
                        scope.spawn(move || generate(&batch[start..end]))
                    })
                    .collect::<Vec<_>>();
                for worker in workers {
                    chunks.extend(
                        worker
                            .join()
                            .map_err(|_| io::Error::other("terrain generation failed"))??,
                    );
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

impl GenerationSlots<'_> {
    fn keep(&mut self, remaining: usize) {
        let released = self.workers - remaining;
        if released == 0 {
            return;
        }
        {
            let mut active = self.budget.active.lock().unwrap();
            active.workers -= released;
            if !self.foreground {
                active.background_workers -= released;
            }
        }
        self.workers = remaining;
        self.budget.foreground.notify_all();
        self.background.notify_all();
    }
}

impl Drop for GenerationSlots<'_> {
    fn drop(&mut self) {
        self.keep(0);
    }
}

// Keys also serve as links, so updating recency does not allocate or scan.
struct Lru<K, V> {
    entries: HashMap<K, LruEntry<K, V>>,
    oldest: Option<K>,
    newest: Option<K>,
}

struct LruEntry<K, V> {
    value: V,
    older: Option<K>,
    newer: Option<K>,
}

impl<K, V> Default for Lru<K, V> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            oldest: None,
            newest: None,
        }
    }
}

impl<K: Copy + Eq + std::hash::Hash, V> Lru<K, V> {
    fn unlink(&mut self, older: Option<K>, newer: Option<K>) {
        if let Some(key) = older {
            self.entries.get_mut(&key).unwrap().newer = newer;
        } else {
            self.oldest = newer;
        }
        if let Some(key) = newer {
            self.entries.get_mut(&key).unwrap().older = older;
        } else {
            self.newest = older;
        }
    }

    fn append(&mut self, key: K, value: V) {
        if let Some(last) = self.newest {
            self.entries.get_mut(&last).unwrap().newer = Some(key);
        } else {
            self.oldest = Some(key);
        }
        self.entries.insert(
            key,
            LruEntry {
                value,
                older: self.newest,
                newer: None,
            },
        );
        self.newest = Some(key);
    }

    fn get(&mut self, key: K) -> Option<&V> {
        if self.newest != Some(key) {
            let entry = self.entries.remove(&key)?;
            self.unlink(entry.older, entry.newer);
            self.append(key, entry.value);
        }
        self.entries.get(&key).map(|entry| &entry.value)
    }

    fn remove(&mut self, key: K) -> Option<V> {
        let entry = self.entries.remove(&key)?;
        self.unlink(entry.older, entry.newer);
        Some(entry.value)
    }

    fn insert(&mut self, key: K, value: V, capacity: usize) {
        self.remove(key);
        if self.entries.len() == capacity {
            self.remove(self.oldest.unwrap());
        }
        self.append(key, value);
    }
}

type RegionReader = Arc<Mutex<RegionFile>>;
type RegionReaders = Mutex<Lru<(i32, i32), (fs::Metadata, RegionReader)>>;
type LoadRegions = HashMap<(i32, i32), Option<RegionReader>>;

// If a disk-only light edit advances a copied baseline, accept the old
// digest only while the exact replacement bytes remain on disk.
struct InvalidatedLight {
    before: [u8; 32],
    after: [u8; 32],
}

pub(super) struct Save {
    directory: PathBuf,
    marker: PathBuf,
    lock: Option<Arc<MarkerLock>>,
    journal: storage::PairJournal,
    session: Option<copied::Lease>,
    pub(super) java: Option<Arc<level::MountedJava>>,
    java_hardcore: Option<bool>,
    copies: Copies,
    terrain_write: Mutex<()>,
    invalidated_light: Mutex<HashMap<ChunkPos, Option<InvalidatedLight>>>,
    generator: Option<Arc<Generator>>,
    poi: poi::Index,
    // Bounded load caches for pristine generated columns and Anvil readers.
    // On-disk terrain and live publications take precedence over generation.
    pristine: terrain::LoadCache,
    // Share the worker cap across both queues and reserve slots for each
    // when foreground and background generation are both waiting.
    foreground: GenerationBudget,
    background: Condvar,
    pub(super) spawn: Pose,
    pub(super) border: level::WorldBorder,
    pub(super) weather: SavedWeather,
    pub(super) seed: Option<i64>,
    pub(super) difficulty: Option<(crate::properties::Difficulty, bool)>,
    pub(super) view_distance: Option<i32>,
    pub(super) simulation_distance: Option<i32>,
}

impl World {
    /// Native worlds use the same UUID data as CraftWorld. Copied worlds
    /// retain the source identity, including copies without Paper metadata.
    pub(in crate::play) fn ensure_paper_uid(&mut self) -> io::Result<()> {
        const FILE: &str = "metadata.dat";
        const NAMESPACE: &str = "paper";
        use crate::level::saved::{data, read_saved_in, replace_saved_in};
        use crate::nbt::{Compound, Tag};
        if self.save.session.is_some() {
            return Ok(());
        }
        let root = self.save.root();
        let mut modern = read_saved_in(root, NAMESPACE, FILE)?;
        if modern.is_none()
            && let Some(mount) = &self.save.java
        {
            let layout = mount.layout(mount.id)?;
            if layout.path != root {
                modern = read_saved_in(&layout.path, NAMESPACE, FILE)?;
            }
        }
        let uuid = if let Some(document) = modern {
            let Some(Tag::IntArray(parts)) = data(&document)?.get("uuid") else {
                return Err(invalid("missing Paper world UUID"));
            };
            let parts: &[i32; 4] = parts
                .as_slice()
                .try_into()
                .map_err(|_| invalid("invalid Paper world UUID"))?;
            let mut uuid = [0; 16];
            for (bytes, part) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
                bytes.copy_from_slice(&part.to_be_bytes());
            }
            uuid
        } else if let Some(uid) = self
            .save
            .java
            .as_ref()
            .map(|mount| mount.legacy_uid())
            .transpose()?
            .flatten()
        {
            uid
        } else {
            let mut uuid = [0; 16];
            getrandom::fill(&mut uuid).map_err(io::Error::other)?;
            uuid[6] = (uuid[6] & 0x0f) | 0x40;
            uuid[8] = (uuid[8] & 0x3f) | 0x80;
            let fields: Compound = [(
                "uuid",
                Tag::IntArray(
                    uuid.as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                        .collect(),
                ),
            )]
            .into_iter()
            .collect();
            let document = [
                ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
                ("data", Tag::Compound(fields)),
            ]
            .into_iter()
            .collect();
            replace_saved_in(root, NAMESPACE, FILE, &document, |previous| {
                if previous.is_some() {
                    return Err(invalid("Paper world UUID appeared during mount"));
                }
                Ok(())
            })?;
            uuid
        };
        self.uid = Some(uuid);
        Ok(())
    }
}

impl Save {
    pub(super) fn uid(&self) -> Option<[u8; 16]> {
        self.session.as_ref()?.uid
    }

    pub(super) fn open(directory: &Path) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let fresh = level::fresh_world(directory)?;
        let copy = directory.join("rustolia.copy");
        if copy.try_exists()? {
            return Self::from_copy(directory, Self::lock_copy(&copy)?);
        }
        let marker = directory.join("rustolia.flat");
        let file = if fresh {
            File::create_new(&marker)?
        } else {
            if !marker.symlink_metadata()?.is_file()
                || marker.metadata()?.len() != MARKER.len() as u64
                || fs::read(&marker)? != MARKER
            {
                return Err(invalid("expected a Rustolia flat test directory"));
            }
            File::options().read(true).write(true).open(&marker)?
        };
        let lock = MarkerLock::acquire(file)?;
        let save = Save {
            directory: directory.to_owned(),
            journal: storage::PairJournal::open(directory)?,
            marker,
            lock: Some(Arc::new(lock)),
            session: None,
            java: None,
            java_hardcore: None,
            copies: Default::default(),
            terrain_write: Mutex::new(()),
            invalidated_light: Mutex::new(HashMap::new()),
            difficulty: None,
            view_distance: None,
            simulation_distance: None,
            border: level::WorldBorder::default(),
            weather: SavedWeather::default(),
            generator: None,
            poi: Default::default(),
            pristine: Default::default(),
            foreground: Default::default(),
            background: Default::default(),
            spawn: Pose::default(),
            seed: Some(0),
        };
        let positions = (0..5).flat_map(|z| (0..5).map(move |x| ChunkPos::new(x, z)));
        if fresh {
            let mut file = &save.lock.as_ref().expect("flat marker lock").file;
            file.write_all(MARKER)?;
            file.sync_all()?;
            let chunks = positions.map(storage::flat_chunk).collect::<Vec<_>>();
            storage::write_new_chunks(
                directory,
                REGION,
                &chunks,
                Compression::Deflate,
                timestamp(),
            )?;
            return Ok(save);
        }
        let path = directory.join(REGION.name());
        if !path.symlink_metadata()?.is_file() {
            return Err(invalid("expected a regular test region"));
        }
        let mut file = RegionFile::open(directory, REGION)?;
        if file.entries().count() < 25 {
            return Err(invalid("unexpected play-world region layout"));
        }
        for pos in positions {
            let chunk = file
                .read_chunk(pos)?
                .ok_or_else(|| invalid("missing play-world chunk"))?;
            Self::validate(&chunk, false)?;
        }
        Ok(save)
    }

    pub(super) fn terrain(
        directory: &Path,
        generator: Generator,
        dedicated: Option<(&RegistrySnapshot, bool)>,
    ) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let fresh = level::fresh_world(directory)?;
        let marker = directory.join("rustolia.terrain");
        let metadata = directory.join("terrain.seed");
        // Existing saves resume the recorded profile under the marker lock
        // regardless of launcher or later changes to generate-structures.
        let (generator, selected) = match (fresh, dedicated) {
            (false, _) => (generator, None),
            (true, None) => (generator.with_latest()?, None),
            (true, Some((registry, generate_structures))) => {
                let generator = generator.fresh_preview(generate_structures)?;
                let pos = spawn::select(&generator, registry)?;
                (generator, Some(pos))
            }
        };
        let file = if fresh {
            // Spawn selection can take several seconds. A flat or staged
            // world may have appeared since the initial directory check.
            if !level::fresh_world(directory)? {
                return Err(invalid("terrain directory changed during spawn selection"));
            }
            File::create_new(&marker)?
        } else {
            level::open_regular(&marker, true)?
        };
        let mut lock = MarkerLock::acquire(file)?;
        let generator = if fresh {
            let mut file = File::create_new(&metadata)?;
            file.write_all(generator.preview_metadata().as_bytes())?;
            file.sync_all()?;
            if let Some(pos) = selected {
                spawn::store(directory, &generator, pos)?;
            }
            lock.file.write_all(generation::MARKER)?;
            lock.file.sync_all()?;
            generator
        } else {
            let mut contents = Vec::new();
            (&mut lock.file)
                .take(generation::MARKER.len() as u64 + 1)
                .read_to_end(&mut contents)?;
            if contents != generation::MARKER {
                return Err(invalid("expected a Rustolia terrain preview"));
            }
            contents.clear();
            level::open_regular(&metadata, false)?
                .take(generation::PROFILE_LIMIT + 1)
                .read_to_end(&mut contents)?;
            generator.resume_preview(&contents)?
        };
        let seed = generator.seed();
        let [x, y, z] = spawn::restore(directory, &generator)?;
        Ok(Self {
            directory: directory.to_owned(),
            journal: storage::PairJournal::open(directory)?,
            marker,
            lock: Some(Arc::new(lock)),
            session: None,
            java: None,
            java_hardcore: None,
            copies: Default::default(),
            terrain_write: Mutex::new(()),
            invalidated_light: Mutex::new(HashMap::new()),
            difficulty: None,
            view_distance: None,
            simulation_distance: None,
            border: level::WorldBorder::default(),
            weather: SavedWeather::default(),
            generator: Some(Arc::new(generator)),
            poi: Default::default(),
            pristine: Default::default(),
            foreground: Default::default(),
            background: Default::default(),
            spawn: Pose {
                pos: [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                ..Pose::default()
            },
            seed: Some(seed),
        })
    }

    fn lock_copy(copy: &Path) -> io::Result<MarkerLock> {
        let lock = MarkerLock::acquire(level::open_regular(copy, true)?)?;
        if lock.file.metadata()?.len() != level::COPY_MARKER.len() as u64
            || fs::read(copy)? != level::COPY_MARKER
        {
            return Err(invalid("expected a Rustolia world copy"));
        }
        Ok(lock)
    }

    /// An offline migration may only open an existing copied Java world.
    /// Never enter the ordinary fresh-world creation path.
    pub(super) fn for_migration(directory: &Path) -> io::Result<Self> {
        level::check_directory(directory)?;
        let lock = Self::lock_copy(&directory.join("rustolia.copy"))?;
        for other in ["rustolia.flat", "rustolia.terrain"] {
            match directory.join(other).symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
                Ok(_) => return Err(invalid("conflicting disposable world markers")),
            }
        }
        Self::from_copy(directory, lock)
    }

    fn from_copy(directory: &Path, lock: MarkerLock) -> io::Result<Self> {
        let root = directory.join("world");
        let session = copied::Lease::primary(SessionLock::try_existing(&root)?);
        Self::open_copy(root, Arc::new(lock), session)?
            .ok_or_else(|| invalid("missing copied overworld"))
    }

    fn open_copy(
        root: PathBuf,
        lock: Arc<MarkerLock>,
        session: copied::Lease,
    ) -> io::Result<Option<Self>> {
        let level = LevelSave::inspect(&root)?;
        if level.source != LevelSource::Primary {
            return Err(invalid("repair the copied level metadata before play"));
        }
        level.metadata.require_current()?;
        let id = session.id;
        let mut session = session;
        session.paper_spawn = level.metadata.paper_spawn_dimension == id.id();
        if let Some(directory) = root.parent() {
            session.load_uid(directory);
        }
        let Some(dimension) = level.dimensions.iter().find(|d| d.id == id.id()) else {
            return Ok(None);
        };
        let overrides = dimension.level_overrides()?;
        let settings = dimension.world_gen_settings()?;
        if id != level::BuiltinDimension::Overworld {
            let Some(local) = &overrides else {
                return Ok(None);
            };
            if !(1..=DATA_VERSION).contains(&local.data_version)
                || settings.as_ref().is_some_and(|s| {
                    !(1..=DATA_VERSION).contains(&s.data_version)
                        || !s.dimensions.contains(&dimension.id)
                })
            {
                return Err(invalid("unsupported copied dimension metadata"));
            }
            if !local.initialized {
                return Ok(None);
            }
        }
        let game_time = overrides
            .as_ref()
            .map_or(level.metadata.game_time, |o| o.game_time);
        let border = dimension.world_border_at(game_time)?.unwrap_or_default();
        let weather = SavedWeather::from_dimension(dimension)?;
        // Paper keeps per-level difficulty on boot. Level overrides take
        // precedence over the root level.dat settings on an existing copy.
        use crate::properties::Difficulty;
        let (name, locked) = overrides.as_ref().map_or(
            (
                level.metadata.difficulty.as_str(),
                level.metadata.difficulty_locked,
            ),
            |v| (v.difficulty.as_str(), v.difficulty_locked),
        );
        let difficulty = match name {
            "peaceful" => Difficulty::Peaceful,
            "easy" => Difficulty::Easy,
            "normal" => Difficulty::Normal,
            "hard" => Difficulty::Hard,
            _ => return Err(invalid("invalid copied world difficulty")),
        };
        let spawn = overrides
            .as_ref()
            .map_or(&level.metadata.spawn, |v| &v.spawn);
        if spawn.dimension != id.id()
            || (id != level::BuiltinDimension::Overworld
                && !id.section_range().contains(&(spawn.pos[1] >> 4)))
        {
            return Err(invalid("incompatible copied dimension spawn"));
        }
        let [x, y, z] = spawn.pos;
        let spawn = Pose {
            pos: [x as f64 + 0.5, y as f64, z as f64 + 0.5],
            rotation: [spawn.yaw, spawn.pitch],
            grounded: false,
        };
        if !super::super::game::allowed(spawn.pos) {
            return Err(invalid("spawn outside supported world bounds"));
        }
        let directory = dimension.region_dir();
        level::check_directory(&directory)?;
        let save = Self {
            journal: storage::PairJournal::open(&directory)?,
            directory,
            marker: root.with_file_name("rustolia.copy"),
            lock: Some(lock),
            session: Some(session),
            java: None,
            java_hardcore: Some(
                overrides
                    .as_ref()
                    .map_or(level.metadata.hardcore, |local| local.hardcore),
            ),
            copies: Default::default(),
            terrain_write: Mutex::new(()),
            invalidated_light: Mutex::new(HashMap::new()),
            difficulty: Some((difficulty, locked)),
            view_distance: overrides.as_ref().and_then(|level| level.view_distance),
            simulation_distance: overrides
                .as_ref()
                .and_then(|level| level.simulation_distance),
            border,
            weather,
            generator: None,
            poi: Default::default(),
            pristine: Default::default(),
            foreground: Default::default(),
            background: Default::default(),
            seed: settings.map(|s| s.seed),
            spawn,
        };
        let center = spawn.chunk();
        if !save
            .load(center, None)?
            .iter()
            .any(|chunk| chunk.data.pos() == center && chunk.editable)
        {
            return Err(invalid(
                "the copied dimension has no full inline spawn chunk",
            ));
        }
        Ok(Some(save))
    }

    pub(super) fn is_copy(&self) -> bool {
        self.session.is_some() || self.java.is_some()
    }

    pub(super) fn in_place_java(&self) -> bool {
        self.java.is_some()
    }

    pub(super) fn generator_handle(&self) -> Option<Arc<Generator>> {
        self.generator.clone()
    }

    pub(super) fn generator(&self) -> Option<&Generator> {
        self.generator.as_deref()
    }

    fn preview_generator(&self) -> Option<&Generator> {
        self.generator().filter(|_| self.java.is_none())
    }

    pub(super) fn is_flat(&self) -> bool {
        self.generator()
            .map_or_else(|| !self.is_copy(), |g| g.custom_dimension().is_some_and(|custom| custom.flat()) || g.flat_height().is_some())
    }

    /// Entity files use the same copied Java session as terrain. Re-check
    /// both locks and every path component before recovery or publication.
    pub(super) fn copied_entities(&self, root: &Path) -> io::Result<PathBuf> {
        if self.java.is_some() {
            self.check_writer()?;
            let path = self.directory.with_file_name("entities");
            if path.try_exists()? {
                level::check_directory(&path)?;
            }
            return Ok(path);
        }
        if !self.is_copy() || root.join("rustolia.copy") != self.marker {
            return Err(invalid(
                "ground storage requires the matching disposable copy",
            ));
        }
        self.check_writer()?;
        let world = root.join("world");
        level::check_directory(&world)?;
        level::LevelMetadata::read(world.join("level.dat"))?.require_current()?;
        let path = self.directory.with_file_name("entities");
        match level::check_directory(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        Ok(path)
    }

    pub(in crate::play) fn custom_dimension(&self) -> Option<&crate::generation::CustomGenerator> {
        self.generator()?.custom_dimension()
    }

    pub(in crate::play) fn dimension_key(&self) -> &str {
        self.custom_dimension().map_or(self.dimension().id(), |custom| custom.id.as_str())
    }

    pub(in crate::play) fn section_range(&self) -> std::ops::Range<i32> {
        self.custom_dimension().map_or_else(|| self.dimension().section_range(), |custom| {
            let ty = &custom.dimension_type;
            ty.min_y / 16..(ty.min_y + ty.height) / 16
        })
    }

    pub(in crate::play) fn sections(&self) -> u16 {
        self.section_range().len() as u16
    }

    pub(in crate::play) fn skylight(&self) -> bool {
        self.custom_dimension().map_or(self.dimension().skylight(), |custom| custom.dimension_type.has_skylight)
    }

    pub(super) fn dimension(&self) -> crate::level::BuiltinDimension {
        if let Some(session) = &self.session {
            return session.id;
        }
        if let Some(java) = &self.java {
            // The mount stores the ID independently of its directory name.
            return java.id;
        }
        self.generator().map_or(
            crate::level::BuiltinDimension::Overworld,
            Generator::dimension,
        )
    }

    // Offline player imports are still limited to the primary dimension.
    pub(super) fn validate(chunk: &ChunkData, copied: bool) -> io::Result<()> {
        Self::validate_dimension(chunk, copied, crate::level::BuiltinDimension::Overworld)
    }

    pub(super) fn validate_dimension(
        chunk: &ChunkData,
        copied: bool,
        dimension: crate::level::BuiltinDimension,
    ) -> io::Result<()> {
        Self::validate_sections(chunk, copied, dimension.section_range())
    }

    fn validate_sections(
        chunk: &ChunkData,
        copied: bool,
        sections: std::ops::Range<i32>,
    ) -> io::Result<()> {
        let pos = chunk.pos();
        if chunk.data_version() != DATA_VERSION
            || chunk.min_section_y() != sections.start
            || *chunk.status() != "minecraft:full"
            || (!copied
                && (chunk
                    .sections()
                    .iter()
                    .filter(|s| s.block_palette().is_some())
                    .count()
                    != sections.len()
                    || sections.clone().any(|y| chunk.block(pos.x << 4, y << 4, pos.z << 4).is_none())))
            || chunk.sections().iter().any(|s| {
                !sections.contains(&i32::from(s.y()))
                    && s.block_palette().is_some()
            })
        {
            return Err(invalid("incompatible play-world chunk"));
        }
        Ok(())
    }

    pub(super) fn track_phases(
        &mut self,
        phases: Arc<crate::scheduler::profiler::TickPhaseTracker>,
    ) {
        self.pristine.phases = Some(phases);
    }

    pub(super) fn generation_snapshot(&self) -> (usize, usize, usize) {
        self.foreground.snapshot()
    }

    pub(super) fn load(
        &self,
        center: ChunkPos,
        previous: Option<ChunkPos>,
    ) -> io::Result<Vec<Prepared>> {
        self.load_window(center, previous, None)
    }

    pub(super) fn load_window(
        &self,
        center: ChunkPos,
        previous: Option<ChunkPos>,
        portal: Option<&PortalSnapshot>,
    ) -> io::Result<Vec<Prepared>> {
        self.load_columns(
            grid(center).filter(|&p| previous.is_none_or(|old| !visible(old, p))),
            portal,
        )
    }

    pub(super) fn load_columns(
        &self,
        columns: impl Iterator<Item = ChunkPos>,
        portal: Option<&PortalSnapshot>,
    ) -> io::Result<Vec<Prepared>> {
        let (mut chunks, missing) = self.read_columns(columns, portal)?;
        self.generate_missing(&mut chunks, &missing, true)?;
        Ok(chunks)
    }

    pub(super) fn read_columns(
        &self,
        columns: impl Iterator<Item = ChunkPos>,
        portal: Option<&PortalSnapshot>,
    ) -> io::Result<(Vec<Prepared>, Vec<ChunkPos>)> {
        self.read_for_load(columns, portal, true)
    }

    pub(super) fn read_disk_chunk(&self, pos: ChunkPos) -> io::Result<Option<ChunkData>> {
        let _publication = self.journal.read()?;
        let Some(mut file) = self.open_region(pos.into())? else {
            return Ok(None);
        };
        file.read_chunk(pos)
    }

    fn region_reader(&self, region: RegionPos) -> io::Result<Option<RegionReader>> {
        const CAPACITY: usize = 32;
        let key = (region.x, region.z);
        let path = self.directory.join(region.name());
        let before = activation::region_metadata(&path)?;
        {
            let mut cache = self.pristine.readers.lock().unwrap();
            if let Some((cached, reader)) = cache.get(key)
                && activation::same_region(Some(cached), before.as_ref())
            {
                return Ok(Some(reader.clone()));
            }
            cache.remove(key);
        }
        let Some(before) = before else {
            return Ok(None);
        };
        let Some(file) = self.open_region(region)? else {
            return Ok(None);
        };
        let reader = Arc::new(Mutex::new(file));
        if activation::same_region(Some(&before), activation::region_metadata(&path)?.as_ref()) {
            self.pristine
                .readers
                .lock()
                .unwrap()
                .insert(key, (before, reader.clone()), CAPACITY);
        }
        Ok(Some(reader))
    }

    fn load_region<'a>(
        &self,
        regions: &'a mut LoadRegions,
        pos: ChunkPos,
    ) -> io::Result<Option<&'a RegionReader>> {
        let region = RegionPos::from(pos);
        let key = (region.x, region.z);
        if let std::collections::hash_map::Entry::Vacant(slot) = regions.entry(key) {
            slot.insert(self.region_reader(region)?);
        }
        Ok(regions[&key].as_ref())
    }

    // Native Anvil entries are FULL or fail validation. Pin those readers
    // while reserving load credit so their records can be decoded afterward.
    fn split_saved_columns(
        &self,
        columns: &[ChunkPos],
        regions: &mut LoadRegions,
    ) -> io::Result<(Vec<ChunkPos>, Vec<ChunkPos>)> {
        self.journal.check()?;
        self.check_dimension()?;
        let mut saved = Vec::with_capacity(columns.len());
        let mut absent = Vec::new();
        for &pos in columns {
            if let Some(reader) = self.load_region(regions, pos)?
                && reader.lock().unwrap().entry(pos)?.is_some()
            {
                saved.push(pos);
            } else {
                absent.push(pos);
            }
        }
        Ok((saved, absent))
    }

    fn read_for_load(
        &self,
        columns: impl Iterator<Item = ChunkPos>,
        portal: Option<&PortalSnapshot>,
        generate: bool,
    ) -> io::Result<(Vec<Prepared>, Vec<ChunkPos>)> {
        self.read_load_regions(columns, portal, generate, &mut LoadRegions::new())
    }

    // Both streaming and cold portal scans decode pinned bytes here. An
    // unfinished copied record is distinct from an absent region entry.
    fn decode_column(&self, pos: ChunkPos, bytes: &[u8]) -> io::Result<Prepared> {
        let fields = nbt::read_file(bytes, nbt::Limits::uncompressed())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let fields =
            level::upgrade::upgrade_nbt_in_memory(fields, crate::filefix::access::DataType::Chunk)?;
        let retrogen = fields.get("below_zero_retrogen").is_some();
        let mut chunk = ChunkData::from_nbt(fields)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if chunk.pos() != pos {
            return Err(invalid("chunk coordinates disagree with the region index"));
        }
        if self.is_copy() && *chunk.status() != "minecraft:full" {
            if self.custom_dimension().is_some() {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "unfinished custom dimension chunk"));
            }
            if retrogen {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "cannot resume Java below-zero retrogen",
                ));
            }
            return self.resume_copy_chunk(chunk);
        }
        if let Some(generator) = self.preview_generator() {
            chunk
                .prepare_preview(generator.stage())
                .map_err(io::Error::other)?;
        }
        Self::validate_sections(&chunk, self.is_copy(), self.section_range())?;
        Ok(Prepared::stored(chunk, true))
    }

    fn read_load_regions(
        &self,
        columns: impl Iterator<Item = ChunkPos>,
        portal: Option<&PortalSnapshot>,
        generate: bool,
        regions: &mut LoadRegions,
    ) -> io::Result<(Vec<Prepared>, Vec<ChunkPos>)> {
        self.journal.check()?;
        self.check_dimension()?;
        let copied = self.is_copy();
        let mut chunks = Vec::with_capacity(25);
        let mut missing = Vec::new();
        let mut loaded = 0;
        for pos in columns {
            let (external, bytes) = {
                let _publication = self.journal.read()?;
                let region = RegionPos::from(pos);
                let file = self.load_region(regions, pos)?;
                let external = match file {
                    Some(file) => file.lock().unwrap().entry(pos)?.is_some_and(|r| r.external),
                    None => false,
                };
                let bytes = if external {
                    self.region_reader(region)?
                        .map(|file| file.lock().unwrap().read(pos))
                        .transpose()?
                        .flatten()
                } else if let Some(file) = file {
                    file.lock().unwrap().read(pos)?
                } else {
                    None
                };
                (external, bytes)
            };
            // Only the seek-based file read needs the reader mutex. Parse
            // and validate the terrain while other reservations read Anvil.
            let value = match &bytes {
                Some(bytes) => Some(self.decode_column(pos, bytes)?),
                None => None,
            };
            match value {
                Some(mut prepared) => {
                    // Staged copies expose external terrain for viewing only.
                    // Native and in-place worlds can journal sidecar replacements.
                    let editable = !external || !copied || self.in_place_java();
                    prepared.editable = editable;
                    if copied
                        && editable
                        && let Some(bytes) = &bytes
                    {
                        // Hash the original bytes, before lazy data fixing.
                        prepared.copy = Some((self.copies.clone(), Some(sha256(bytes))));
                    }
                    chunks.push(prepared);
                    loaded += 1;
                }
                None if copied && self.generator.is_none() => {
                    // Only genuinely absent entries can be read-only holes.
                    chunks.push(Prepared::stored(
                        self.empty_copy_chunk(pos).map_err(io::Error::other)?,
                        false,
                    ));
                }
                // A FULL portal search may have just generated this
                // window. Reuse only its pristine output if the record
                // is still absent. Live and dirty publications win again
                // when the owner attaches the window.
                None if let Some(snapshot) = portal.filter(|s| s.fresh.contains(&pos)) => {
                    chunks.push(Prepared {
                        data: snapshot.data[&pos].clone(),
                        editable: true,
                        generated: self.generator.is_some(),
                        resumed: false,
                        copy: None,
                    });
                }
                _ if let Some(generator) = &self.generator => {
                    if !generator.uses_saved_blending()
                        && let Some(data) = self.pristine.ready(pos)
                    {
                        chunks.push(Prepared {
                            data,
                            generated: true,
                            editable: true,
                            resumed: false,
                            copy: None,
                        });
                    } else {
                        missing.push(pos);
                    }
                }
                _ if !generate => missing.push(pos),
                _ => {
                    chunks.push(Prepared::stored(storage::flat_chunk(pos), true));
                    if let Some(phases) = &self.pristine.phases {
                        phases.generated();
                    }
                }
            }
        }
        if copied {
            // Retire expired baselines for the columns we just looked up.
            // Publication prunes unrelated entries periodically as the map grows.
            let mut copies = self.copies.lock().unwrap();
            let positions = chunks.iter().map(|chunk| chunk.data.pos());
            for pos in positions.chain(missing.iter().copied()) {
                if let std::collections::hash_map::Entry::Occupied(entry) = copies.entry(pos)
                    && entry.get().publication.strong_count() == 0
                {
                    entry.remove();
                }
            }
        }
        if let Some(phases) = &self.pristine.phases {
            phases.loaded(loaded);
        }
        Ok((chunks, missing))
    }

    pub(super) fn generate_missing_cached(
        &self,
        chunks: &mut Vec<Prepared>,
        missing: &[ChunkPos],
    ) -> io::Result<()> {
        self.generate_cached(chunks, missing, false)
    }

    fn generate_cached(
        &self,
        chunks: &mut Vec<Prepared>,
        missing: &[ChunkPos],
        foreground: bool,
    ) -> io::Result<()> {
        self.generate_missing(chunks, missing, foreground)
    }

    fn saved_blenders(
        &self,
        generator: &Generator,
        missing: &[ChunkPos],
    ) -> io::Result<HashMap<ChunkPos, Blender>> {
        if missing.is_empty() || !generator.uses_saved_blending() {
            return Ok(HashMap::new());
        }
        let mut regions = LoadRegions::new();
        let mut visited = HashSet::new();
        let mut old = HashMap::new();
        {
            let _publication = self.journal.read()?;
            for &center in missing {
                // The blender reads a radius of seven plus one chunk to
                // determine which sides of each old column face new terrain.
                for dz in -8..=8 {
                    for dx in -8..=8 {
                        let pos = ChunkPos::new(center.x + dx, center.z + dz);
                        if !visited.insert(pos) {
                            continue;
                        }
                        let Some(reader) = self.load_region(&mut regions, pos)? else {
                            continue;
                        };
                        let Some(bytes) = reader.lock().unwrap().read(pos)? else {
                            continue;
                        };
                        let fields = nbt::read_file(&bytes, nbt::Limits::uncompressed())
                            .map_err(io::Error::other)?;
                        if let Some(packed) = generation::packed_blending_data(&fields) {
                            let fields = if self.is_copy() {
                                level::upgrade::upgrade_nbt_in_memory(
                                    fields,
                                    crate::filefix::access::DataType::Chunk,
                                )?
                            } else {
                                fields
                            };
                            let chunk = ChunkData::from_nbt(fields).map_err(io::Error::other)?;
                            if chunk.pos() != pos {
                                return Err(invalid(
                                    "chunk coordinates disagree with the region index",
                                ));
                            }
                            old.insert(pos, (chunk, packed));
                        }
                    }
                }
            }
        }
        if old.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(missing
            .iter()
            .filter_map(|&pos| {
                let blender = generator.saved_blender(pos, |p| {
                    old.get(&p).map(|(chunk, packed)| (chunk, packed.clone()))
                })?;
                Some((pos, blender))
            })
            .collect())
    }

    fn generate_missing(
        &self,
        chunks: &mut Vec<Prepared>,
        missing: &[ChunkPos],
        foreground: bool,
    ) -> io::Result<()> {
        if let Some(generator) = self.generator.as_deref() {
            let blenders = self.saved_blenders(generator, missing)?;
            let absent = missing
                .iter()
                .copied()
                .filter(|pos| {
                    if !blenders.contains_key(pos)
                        && let Some(data) = self.pristine.ready(*pos)
                    {
                        chunks.push(Prepared {
                            data,
                            generated: true,
                            editable: true,
                            resumed: false,
                            copy: None,
                        });
                        return false;
                    }
                    true
                })
                .collect::<Vec<_>>();
            let preload =
                generator
                    .replays_decoration()
                    .then_some(|batch: &[ChunkPos], workers| {
                        self.pristine.preload(generator, batch, workers)
                    });
            self.foreground.generate(
                chunks,
                &absent,
                &self.background,
                foreground,
                preload,
                |pos| self.pristine.generate(generator, pos, blenders.get(&pos)),
            )?;
        }
        Ok(())
    }

    pub(super) fn check_writer(&self) -> io::Result<()> {
        self.journal.check()?;
        level::check_directory(&self.directory)?;
        let expected = if self.is_copy() {
            level::COPY_MARKER
        } else if self.generator.is_some() {
            generation::MARKER
        } else {
            MARKER
        };
        if let Some(lock) = &self.lock {
            lock.check(&self.marker, expected)?;
        }
        self.check_dimension()?;
        Ok(())
    }

    // Compare to the last successful write, not the ticking live state.
    // Never hold the publication map while doing disk I/O or hashing.
    fn unchanged(&self, pos: ChunkPos) -> io::Result<bool> {
        let saved = self
            .copies
            .lock()
            .unwrap()
            .get(&pos)
            .filter(|entry| entry.publication.strong_count() > 0)
            .map(|entry| entry.digest);
        let Some(saved) = saved else {
            return Ok(false);
        };
        let Some(mut file) = self.open_region(RegionPos::from(pos))? else {
            return Ok(saved.is_none());
        };
        match (file.entry(pos)?, saved) {
            (None, None) => Ok(true),
            (Some(_), Some(digest)) => Ok(file.read(pos)?.is_some_and(|bytes| {
                let current = sha256(&bytes);
                current == digest
                    || self
                        .invalidated_light
                        .lock()
                        .unwrap()
                        .get(&pos)
                        .and_then(Option::as_ref)
                        .is_some_and(|light| light.before == digest && light.after == current)
            })),
            _ => Ok(false),
        }
    }

    pub(super) fn track_new_java_columns(&self, columns: &mut [Prepared]) {
        if self.java.is_some() {
            for column in columns.iter_mut().filter(|column| column.generated && !column.resumed) {
                column.copy = Some((self.copies.clone(), None));
            }
        }
    }

    pub(super) fn saved_light_invalidated(&self, pos: ChunkPos) -> bool {
        self.invalidated_light.lock().unwrap().contains_key(&pos)
    }

    fn encode(&self, chunk: &ChunkData) -> io::Result<Vec<u8>> {
        let mut fields = if let Some(generator) = self.preview_generator() {
            let fields = chunk.preview_nbt();
            if self.dimension_key() != level::BuiltinDimension::Overworld.id() {
                Self::validate_sections(chunk, false, self.section_range())?;
                if !matches!(fields.get("rustolia:terrain"), Some(nbt::Tag::String(stage)) if *stage == generator.stage())
                {
                    return Err(invalid("mismatched dimension terrain profile"));
                }
            }
            fields
        } else {
            if self.is_copy() && self.dimension_key() != level::BuiltinDimension::Overworld.id() {
                Self::validate_sections(chunk, true, self.section_range())?;
            }
            chunk.to_nbt()
        };
        if self.saved_light_invalidated(chunk.pos()) {
            ChunkData::discard_saved_light(&mut fields);
        }
        nbt::write_file(&fields).map_err(io::Error::other)
    }

    // A checkpoint must reserve space for light-only edits in other regions.
    pub(super) fn write_footprint(chunk: &ChunkData) -> impl Iterator<Item = ChunkPos> {
        let pos = chunk.pos();
        let radius = i32::from(chunk.block_revision() != 0);
        (-radius..=radius).flat_map(move |dz| {
            (-radius..=radius).map(move |dx| ChunkPos::new(pos.x + dx, pos.z + dz))
        })
    }

    /// Collect saved columns whose light depended on changed blocks. The
    /// region journal publishes these light-only edits with the source.
    fn invalidate_neighbor_light(
        &self,
        chunks: &[&ChunkData],
        records: &mut Vec<(ChunkPos, u32, Compression, Vec<u8>)>,
    ) -> io::Result<Vec<(ChunkPos, Option<InvalidatedLight>)>> {
        let included: HashSet<_> = chunks.iter().map(|chunk| chunk.pos()).collect();
        let invalidated = self.invalidated_light.lock().unwrap();
        let affected: HashSet<_> = chunks
            .iter()
            .filter(|chunk| chunk.block_revision() != 0)
            .flat_map(|chunk| Self::write_footprint(chunk))
            .filter(|pos| !invalidated.contains_key(pos))
            .collect();
        drop(invalidated);
        if affected.is_empty() {
            return Ok(Vec::new());
        }
        let mut changes: HashMap<_, _> = affected.iter().copied().map(|pos| (pos, None)).collect();
        for (pos, _, _, bytes) in records.iter_mut() {
            if affected.contains(pos) {
                let mut fields =
                    nbt::read_file(bytes, nbt::Limits::uncompressed()).map_err(io::Error::other)?;
                if ChunkData::discard_saved_light(&mut fields) {
                    *bytes = nbt::write_file(&fields).map_err(io::Error::other)?;
                }
            }
        }
        let mut files = HashMap::new();
        for pos in affected {
            if included.contains(&pos) {
                continue;
            }
            let region = RegionPos::from(pos);
            let file = match files.entry((region.x, region.z)) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(self.open_region(region)?)
                }
            };
            let Some(file) = file else { continue };
            let Some(&entry) = file.entry(pos)? else {
                continue;
            };
            let bytes = file
                .read(pos)?
                .ok_or_else(|| invalid("missing neighbor terrain"))?;
            let mut fields =
                nbt::read_file(&bytes, nbt::Limits::uncompressed()).map_err(io::Error::other)?;
            if ChunkData::discard_saved_light(&mut fields) {
                let unlit = nbt::write_file(&fields).map_err(io::Error::other)?;
                changes.insert(
                    pos,
                    Some(InvalidatedLight {
                        before: sha256(&bytes),
                        after: sha256(&unlit),
                    }),
                );
                records.push((pos, entry.timestamp, entry.compression, unlit));
            }
        }
        Ok(changes.into_iter().collect())
    }

    /// Revalidate each distinct copied chunk once, including an untouched
    /// half of a paired menu. The caller holds all file stripes through the
    /// owner's installation and receipt acknowledgement.
    pub(super) fn stage(
        &self,
        chunks: &[&ChunkData],
        menu: &[ChunkPos],
    ) -> io::Result<Option<Receipt>> {
        let _write = self.terrain_write.lock().unwrap();
        if let [first, second] = chunks
            && first.pos() == second.pos()
        {
            return Err(invalid("both replacements refer to the same chunk"));
        }
        if !chunks.is_empty() || self.is_copy() {
            self.check_writer()?;
        }
        if self.is_copy() {
            for (i, &pos) in menu.iter().enumerate() {
                if !menu[..i].contains(&pos)
                    && !chunks.iter().any(|chunk| chunk.pos() == pos)
                    && !self.unchanged(pos)?
                {
                    return Ok(None);
                }
            }
            for chunk in chunks {
                if !self.unchanged(chunk.pos())? {
                    return Ok(None);
                }
            }
        }
        let time = timestamp();
        let mut records = chunks
            .iter()
            .map(|chunk| {
                if chunks.len() > 1 {
                    Self::validate_sections(chunk, self.is_copy(), self.section_range())?;
                }
                Ok((chunk.pos(), time, Compression::Deflate, self.encode(chunk)?))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let changed_light = self.invalidate_neighbor_light(chunks, &mut records)?;
        let receipt = Receipt {
            copies: self.copies.clone(),
            digests: if self.is_copy() {
                records
                    .iter()
                    .take(chunks.len())
                    .map(|(pos, _, _, bytes)| (*pos, sha256(bytes)))
                    .collect()
            } else {
                Vec::new()
            },
        };
        self.journal.replace_many(
            &self.directory,
            records
                .iter()
                .map(|&(chunk, timestamp, compression, ref bytes)| RegionChunk {
                    chunk,
                    timestamp,
                    compression,
                    bytes,
                }),
        )?;
        self.invalidated_light.lock().unwrap().extend(changed_light);
        for chunk in chunks {
            self.track_poi(chunk, false);
        }
        Ok(Some(receipt))
    }

    pub(super) fn stage_edit(&self, chunks: &[&ChunkData]) -> io::Result<Receipt> {
        self.stage(chunks, &[])?
            .ok_or_else(|| invalid("copied chunk changed on disk before save"))
    }

    pub(super) fn write_group(&self, chunks: &[&ChunkData]) -> io::Result<()> {
        self.stage_edit(chunks)?.acknowledge();
        Ok(())
    }

    #[cfg(test)]
    fn write_pair(&self, first: &ChunkData, second: &ChunkData) -> io::Result<()> {
        self.write_group(&[first, second])
    }

    pub(super) fn write(&self, chunk: &ChunkData) -> io::Result<()> {
        self.write_group(&[chunk])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::BlockState;

    #[test]
    fn live_generation_uses_saved_border_even_with_cached_pristine_terrain() -> io::Result<()> {
        use crate::nbt::{Compound, Tag};

        let dir = tempfile::tempdir()?;
        let mut save = Save::open(dir.path())?;
        let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            crate::registry::VANILLA_SNAPSHOT,
        ))?);
        let generator = Arc::new(Generator::load(
            registry,
            crate::climate::BiomePreset::Overworld,
            0,
        )?);
        let pos = ChunkPos::new(32, 0);
        let x = pos.x * 16;
        let fresh = save.pristine.generate(&generator, pos, None)?;
        let biome = if fresh
            .biome(x, 8, 4)
            .is_some_and(|name| *name == "minecraft:desert")
        {
            "minecraft:mushroom_fields"
        } else {
            "minecraft:desert"
        };
        let old = ChunkData::new_flat(
            ChunkPos::new(pos.x - 1, pos.z),
            -4,
            24,
            &[(112, BlockState::new("minecraft:stone"))],
            biome,
        )
        .map_err(io::Error::other)?;
        let mut nbt = old.into_nbt();
        let packed: Compound = [("min_section", Tag::Int(0)), ("max_section", Tag::Int(4))]
            .into_iter()
            .collect();
        nbt.insert("blending_data", Tag::Compound(packed));
        save.write(&ChunkData::from_nbt(nbt).map_err(io::Error::other)?)?;
        save.generator = Some(generator);

        let (mut loaded, missing) = save.read_columns(std::iter::once(pos), None)?;
        assert!(loaded.is_empty());
        assert_eq!(missing, [pos]);
        save.generate_missing(&mut loaded, &missing, true)?;
        assert!(*loaded[0].data.biome(x, 8, 4).unwrap() == biome);
        assert!(!Arc::ptr_eq(&loaded[0].data, &fresh));
        assert!(Arc::ptr_eq(&save.pristine.ready(pos).unwrap(), &fresh));
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn region_reader_reopens_after_save_replaces_the_region() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let save = Save::open(dir.path())?;
        let pos = ChunkPos::new(0, 0);
        let region = RegionPos::from(pos);
        let mut chunk = storage::flat_chunk(pos);
        save.write(&chunk)?;
        let before = save.region_reader(region)?.unwrap();
        assert!(Arc::ptr_eq(&before, &save.region_reader(region)?.unwrap()));

        let gold = BlockState::new("minecraft:gold_block");
        chunk.set_block(0, 65, 0, gold.clone()).unwrap();
        save.write(&chunk)?;
        let (loaded, missing) = save.read_for_load(std::iter::once(pos), None, false)?;
        assert!(missing.is_empty());
        assert_eq!(loaded[0].data.block(0, 65, 0), Some(&gold));
        let after = save.region_reader(region)?.unwrap();
        assert!(!Arc::ptr_eq(&before, &after));
        assert!(Arc::ptr_eq(&after, &save.region_reader(region)?.unwrap()));
        Ok(())
    }

    #[test]
    fn terrain_admission_releases_the_mutex_before_multiple_workers_build() {
        let budget = GenerationBudget::default();
        let workers = streaming::terrain_workers();
        let missing: Vec<_> = (0..(workers * 2) as i32)
            .map(|x| ChunkPos::new(x, 0))
            .collect();
        let threads = Mutex::new(std::collections::HashSet::new());
        let mut chunks = Vec::new();
        budget
            .generate(
                &mut chunks,
                &missing,
                &Condvar::new(),
                true,
                Some(|_: &[ChunkPos], _| Ok(())),
                |pos| {
                    if pos.x == 0 {
                        assert_eq!(budget.active.try_lock().unwrap().workers, workers);
                    }
                    threads.lock().unwrap().insert(std::thread::current().id());
                    Ok(Arc::new(storage::flat_chunk(pos)))
                },
            )
            .unwrap();
        assert_eq!(threads.into_inner().unwrap().len(), workers);
        assert_eq!(
            chunks
                .iter()
                .map(|entry| entry.data.pos())
                .collect::<Vec<_>>(),
            missing
        );
        assert_eq!(budget.active.lock().unwrap().workers, 0);
    }

    #[test]
    fn terrain_admission_releases_halo_slots_before_single_chunk_replay() {
        let budget = GenerationBudget::default();
        let pos = ChunkPos::new(0, 0);
        let mut chunks = Vec::new();
        budget
            .generate(
                &mut chunks,
                &[pos],
                &Condvar::new(),
                true,
                Some(|batch: &[ChunkPos], workers| {
                    assert_eq!(batch, &[pos]);
                    assert_eq!(workers, streaming::terrain_workers());
                    assert_eq!(budget.active.try_lock().unwrap().workers, workers);
                    Ok(())
                }),
                |pos| {
                    assert_eq!(budget.active.try_lock().unwrap().workers, 1);
                    Ok(Arc::new(storage::flat_chunk(pos)))
                },
            )
            .unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(budget.active.into_inner().unwrap().workers, 0);
    }

    #[test]
    fn terrain_admission_reserves_background_progress_during_foreground_contention() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        const LIMIT: usize = 6;
        let budget = GenerationBudget::default();
        let background = Condvar::new();
        let timeout = Duration::from_secs(5);
        let (admitted_tx, admitted_rx) = mpsc::channel();
        std::thread::scope(|scope| {
            let held = budget.admit(LIMIT, &background, true, LIMIT);
            assert_eq!(held.workers, LIMIT);
            let mut releases = Vec::new();
            for foreground in [false, true] {
                let (budget, background) = (&budget, &background);
                let admitted = admitted_tx.clone();
                let (release_tx, release_rx) = mpsc::channel::<()>();
                releases.push(release_tx);
                scope.spawn(move || {
                    let slots = budget.admit(LIMIT, background, foreground, LIMIT);
                    admitted.send((foreground, slots.workers)).unwrap();
                    let _ = release_rx.recv();
                    drop(slots);
                });
            }

            let deadline = Instant::now() + timeout;
            loop {
                let active = budget.active.lock().unwrap();
                if active.foreground_waiters == 1 && active.background_waiters == 1 {
                    break;
                }
                drop(active);
                assert!(Instant::now() < deadline, "generation queues did not fill");
                std::thread::yield_now();
            }
            drop(held);
            let mut admissions = [
                admitted_rx.recv_timeout(timeout).unwrap(),
                admitted_rx.recv_timeout(timeout).unwrap(),
            ];
            drop(releases);
            admissions.sort_unstable();
            assert_eq!(admissions, [(false, 2), (true, 4)]);
        });
        let active = budget.active.lock().unwrap();
        assert_eq!(active.workers, 0);
        assert_eq!(active.background_workers, 0);
    }

    #[test]
    fn terrain_generation_returns_would_block_on_tick_workers() {
        let budget = GenerationBudget::default();
        let background = Condvar::new();
        let checked = AtomicBool::new(false);
        let pos = ChunkPos::new(0, 0);
        let mut scheduler = Scheduler::default();
        scheduler.load(pos).unwrap();
        scheduler.run_ticks_with(1, std::num::NonZeroUsize::MIN, |_, _| {
            assert!(TickWorld::is_worker());
            let result = budget.generate(
                &mut Vec::new(),
                &[pos],
                &background,
                true,
                Some(|_: &[ChunkPos], _| panic!("a tick worker started carving a terrain halo")),
                |_| panic!("a tick worker started terrain generation"),
            );
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
            checked.store(true, Ordering::Relaxed);
        });
        assert!(checked.into_inner());
    }

    #[test]
    #[ignore = "requires the dedicated terrain and registry snapshots"]
    fn dedicated_monster_rooms_keep_dungeon_chests_across_restart() {
        use crate::climate::BiomePreset;
        use crate::loot::treasure::{ChestTable, dungeon};
        use crate::nbt::Tag;
        use crate::registry::VANILLA_SNAPSHOT;

        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
        // MonsterRoomPopulation generates this chest from the chunk to its west.
        let key = ChunkPos::new(7, -7);
        let grid = StorageGrid::SINGLE_CHEST;
        for (structures, stage) in [(true, "trial_chambers"), (false, "biome_features")] {
            let dir = tempfile::tempdir().unwrap();
            let open = |enabled| {
                let generator =
                    Generator::load(registry.clone(), BiomePreset::Overworld, 0).unwrap();
                let save =
                    Save::terrain(dir.path(), generator, Some((&registry, enabled))).unwrap();
                assert_eq!(save.generator().unwrap().stage(), stage);
                save
            };
            let read = || {
                let mut region = RegionFile::open(dir.path(), RegionPos::from(key)).unwrap();
                let mut chunk = region.read_chunk(key).unwrap().unwrap();
                chunk.prepare_preview(stage).unwrap();
                chunk
            };
            let save = open(structures);
            let mut chunk = save.generator().unwrap().generate(key).unwrap();
            chunk.prepare_preview(stage).unwrap();
            let [Tag::Compound(chest)] = chunk.block_entities().unwrap() else {
                panic!("expected a single dungeon chest");
            };
            let pos = ["x", "y", "z"].map(|name| match chest.get(name) {
                Some(&Tag::Int(v)) => v,
                _ => panic!("missing chest coordinate"),
            });
            let roll = grid.chest_roll(&chunk, pos).unwrap().unwrap();
            assert_eq!(roll.table, ChestTable::Dungeon);
            save.write(&chunk).unwrap();
            drop(save);

            let save = open(!structures);
            let mut stored = read();
            assert_eq!(grid.chest_roll(&stored, pos).unwrap(), Some(roll));
            let loot = treasure::Treasure::open(dir.path(), &save).unwrap();
            assert!(loot.unpack(&mut stored, pos, &registry).unwrap());
            save.write(&stored).unwrap();
            let mut final_chunk = read();
            assert!(!loot.unpack(&mut final_chunk, pos, &registry).unwrap());
            assert_eq!(
                grid.read(&final_chunk, pos, &registry).unwrap(),
                dungeon(roll.seed, &registry).unwrap()
            );
        }
    }

    #[test]
    fn paired_edits_and_single_writes_survive_disposable_world_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let save = Save::open(dir.path()).unwrap();
        let state = BlockState::new("minecraft:gold_block");
        let positions = [
            ChunkPos::new(0, 0),
            ChunkPos::new(1, 0),
            ChunkPos::new(-1, 0),
        ];
        let [mut first, second, west] = positions.map(|pos| {
            let mut chunk = storage::flat_chunk(pos);
            chunk.set_block(pos.x << 4, 64, 0, state.clone()).unwrap();
            chunk
        });
        assert!(save.write_pair(&first, &first).is_err());
        save.write_pair(&first, &second).unwrap();
        first.set_block(1, 64, 0, state.clone()).unwrap();
        save.write_pair(&first, &west).unwrap();
        save.write(&second).unwrap();
        drop(save);
        let reopened = Save::open(dir.path()).unwrap();
        let view = reopened.load(positions[0], None).unwrap();
        for pos in positions {
            let entry = view.iter().find(|c| c.data.pos() == pos).unwrap();
            assert!(entry.editable);
            let chunk = &entry.data;
            assert_eq!(chunk.block(pos.x << 4, 64, 0), Some(&state));
            if pos == positions[0] {
                assert_eq!(chunk.block(1, 64, 0), Some(&state));
            }
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    #[cfg(unix)]
    fn world_marker_is_released_even_with_an_inherited_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let save = Save::open(dir.path()).unwrap();
        // Model a child holding the same open file description during
        // fork/exec while the parent shuts down and reopens the world.
        let inherited = save.lock.as_ref().unwrap().file.try_clone().unwrap();
        assert_eq!(
            Save::open(dir.path()).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(save);
        let reopened = Save::open(dir.path()).unwrap();
        drop(inherited);
        assert_eq!(
            Save::open(dir.path()).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(reopened);
        Save::open(dir.path()).unwrap();
    }

    #[test]
    fn paired_recovery_only_runs_after_acquiring_the_world_lock() {
        let dir = tempfile::tempdir().unwrap();
        let save = Save::open(dir.path()).unwrap();
        let journal = dir.path().join(".rustolia-pair");
        fs::create_dir(&journal).unwrap();
        fs::write(journal.join("undo"), b"truncated").unwrap();
        assert_eq!(
            Save::open(dir.path()).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(save);
        assert_eq!(
            Save::open(dir.path()).err().unwrap().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(fs::read(journal.join("undo")).unwrap(), b"truncated");
    }

    #[test]
    fn paired_child_exit_during_publication_restores_the_old_world() {
        const CHILD_DIR: &str = "RUSTOLIA_PAIR_CRASH_FIXTURE";
        if let Some(path) = std::env::var_os(CHILD_DIR) {
            let mut save = Save::open(Path::new(&path)).unwrap();
            let mut a = storage::flat_chunk(ChunkPos::new(0, 0));
            a.set_block(0, 64, 0, BlockState::new("minecraft:gold_block"))
                .unwrap();
            let b = storage::flat_chunk(ChunkPos::new(-1, 0));
            save.journal.after_rename = Some(|| std::process::exit(86));
            save.write_pair(&a, &b).unwrap();
            panic!("expected an interrupted publication");
        }
        let dir = tempfile::tempdir().unwrap();
        drop(Save::open(dir.path()).unwrap());
        let region = dir.path().join(REGION.name());
        let before = fs::read(&region).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!(
                    module_path!(),
                    "::paired_child_exit_during_publication_restores_the_old_world"
                )
                .split_once("::")
                .unwrap()
                .1,
            ])
            .env(CHILD_DIR, dir.path())
            .output()
            .unwrap();
        assert_eq!(
            child.status.code(),
            Some(86),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        assert!(dir.path().join(".rustolia-pair").is_dir());
        assert!(fs::read(&region).unwrap() != before);
        let _save = Save::open(dir.path()).unwrap();
        assert_eq!(fs::read(region).unwrap(), before);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    #[cfg(unix)]
    fn paired_edits_reject_replaced_lock_files() {
        let dir = tempfile::tempdir().unwrap();
        let save = Save::open(dir.path()).unwrap();
        let a = storage::flat_chunk(ChunkPos::new(0, 0));
        let b = storage::flat_chunk(ChunkPos::new(-1, 0));
        let region = dir.path().join(REGION.name());
        let before = fs::read(&region).unwrap();
        fs::write(&save.marker, vec![b'x'; MARKER.len()]).unwrap();
        assert!(save.write_pair(&a, &b).is_err());
        fs::remove_file(&save.marker).unwrap();
        fs::write(&save.marker, MARKER).unwrap();
        assert!(save.write_pair(&a, &b).is_err());
        assert!(save.write(&a).is_err());
        assert_eq!(fs::read(region).unwrap(), before);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
