//! LevelTicks owns a separate index for block and fluid queues. Within
//! one chunk the deadline comes first. Only priority and sub-tick order
//! compete across chunks whose heads are already due.
use super::*;
use crate::region::RegionId;
use std::collections::HashSet;

// Release large bursts of unreferenced palettes and NBT away from the
// owner. The last publisher is consumed on the owner so weak handles expire
// immediately. Backpressure or thread startup failure falls back to local drop.
#[derive(Default)]
pub(super) struct Retired(std::sync::OnceLock<mpsc::SyncSender<Vec<Snapshot>>>);

impl Retired {
    fn release(&self, batch: Vec<Snapshot>) {
        if batch.len() < 32 {
            return;
        }
        let sender = self.0.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel(1);
            let _ = std::thread::Builder::new()
                .name("chunk-release".into())
                .spawn(move || {
                    for batch in rx {
                        drop(batch);
                    }
                });
            tx
        });
        let _ = sender.try_send(batch);
    }
}

thread_local! {
    static UNLOAD: std::cell::Cell<Option<(crate::level::BuiltinDimension, ChunkPos, bool)>> =
        const { std::cell::Cell::new(None) };
}

impl ChunkLifecycleEvent {
    /// Only the current synchronous unload can veto its own pending write.
    pub fn suppress_save(self) {
        if !self.loaded && self.flag && UNLOAD.get() == Some((self.world, self.chunk, true)) {
            UNLOAD.set(Some((self.world, self.chunk, false)));
        }
    }
}

impl RegionEvents {
    fn unload(&self, pos: ChunkPos, editable: bool) -> bool {
        struct Restore(Option<(crate::level::BuiltinDimension, ChunkPos, bool)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                UNLOAD.set(self.0);
            }
        }
        let _restore = Restore(UNLOAD.replace(Some((self.world, pos, true))));
        self.chunk(pos, false, editable);
        UNLOAD.get().is_none_or(|(_, _, save)| save)
    }
}

pub(super) type ChunkStores = Arc<Mutex<HashMap<RegionId, Weak<Mutex<Chunks>>>>>;

pub(super) struct RegionChunks {
    owner: RegionId,
    stores: ChunkStores,
    chunks: Arc<Mutex<Chunks>>,
}

impl RegionChunks {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, Chunks> {
        self.chunks.lock().unwrap()
    }
}

impl Drop for RegionChunks {
    fn drop(&mut self) {
        self.stores.lock().unwrap().remove(&self.owner);
    }
}

// A view can end while another player's ticket still keeps the holder
// resident. Keep live queues in the owner, without exposing unwatched
// terrain to block lookups, entity simulation, edits or neighbor checks.
#[derive(Default)]
pub(super) struct Chunks {
    pub(super) visible: HashMap<ChunkPos, Loaded>,
    pub(super) tick_lists: TickLists,
    pub(super) farm_active: HashSet<ChunkPos>,
    pub(super) terrain: Arc<Mutex<TerrainCache>>,
    pub(super) claims: HashSet<ChunkPos>,
    // Edits can queue work outside simulation distance, even between ticks.
    pending: HashSet<ChunkPos>,
    dormant: HashMap<ChunkPos, Loaded>,
    // A retained holder with no scheduled work only needs its delay.
    lightning: HashMap<ChunkPos, i32>,
    pub(super) patrol_spawn_delay: i32,
    pub(super) phantom_spawn_delay: i32,
    // Scratch for the local-player draw, emptied after each selection.
    pub(super) patrol_players: Vec<crate::play::roster::PatrolPlayer>,
    pub(super) eye_light: mobs::EyeLight,
    pub(super) sensor_motion: Option<Box<circuit::Movement>>,
    // Transient FIFO while a powered TNT removal is notifying neighbors.
    pub(super) priming: Option<VecDeque<[i32; 3]>>,
    pub(super) cat_spawn_delay: i32,
    pub(super) trader: TraderClock,
    pub(super) siege: Siege,
    // Per-tick Entity.limitPistonMovement budget, transient across owner handoffs.
    pub(super) piston_deltas: (i64, HashMap<i32, [f64; 3]>),
}

// Keep the receiving region's siege on merge. Splits invalidate the
// spawn point, so both children start with their default state.
#[derive(Clone, Copy, Default)]
pub(super) struct Siege {
    pub(super) active: bool,
    pub(super) setup: bool,
    pub(super) origin: [i32; 3],
    pub(super) remaining: u8,
    pub(super) delay: u8,
}

// Folia lazily initializes WanderingTraderData per owner. Merges keep
// the receiving clock and split children start with a fresh delay.
pub(super) struct TraderClock {
    pub(super) tick_delay: i32,
    pub(super) spawn_delay: i32,
    pub(super) spawn_chance: i32,
}

impl Default for TraderClock {
    fn default() -> Self {
        Self {
            tick_delay: i32::MIN,
            spawn_delay: 0,
            spawn_chance: 0,
        }
    }
}

impl std::ops::Deref for Chunks {
    type Target = HashMap<ChunkPos, Loaded>;

    fn deref(&self) -> &Self::Target {
        &self.visible
    }
}

impl std::ops::DerefMut for Chunks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.visible
    }
}

impl<'a> IntoIterator for &'a Chunks {
    type Item = (&'a ChunkPos, &'a Loaded);
    type IntoIter = std::collections::hash_map::Iter<'a, ChunkPos, Loaded>;

    fn into_iter(self) -> Self::IntoIter {
        self.visible.iter()
    }
}

impl<'a> IntoIterator for &'a mut Chunks {
    type Item = (&'a ChunkPos, &'a mut Loaded);
    type IntoIter = std::collections::hash_map::IterMut<'a, ChunkPos, Loaded>;

    fn into_iter(self) -> Self::IntoIter {
        self.visible.iter_mut()
    }
}

type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

#[derive(Clone, Copy)]
pub(super) enum TerrainKind {
    Gameplay,
    Residents,
}

// Long range navigation and staged crop edits can read beyond a fixed
// halo. Reuse their maps, refreshing only changed publications. Take the
// map out while using it so callbacks never run under the cache lock.
#[derive(Default)]
struct Columns {
    map: Option<Terrain>,
    changed: HashSet<ChunkPos>,
}

#[derive(Default)]
pub(super) struct TerrainCache {
    farm: Columns,
    residents: Columns,
    pub(super) sites: HashSet<ChunkPos>,
}

impl TerrainCache {
    pub(super) fn invalidate(&mut self, key: ChunkPos) {
        for columns in [&mut self.farm, &mut self.residents] {
            if let Some(map) = &mut columns.map {
                map.remove(&key);
            }
            columns.changed.insert(key);
        }
        self.sites.insert(key);
    }

    fn remove(&mut self, key: ChunkPos) {
        for columns in [&mut self.farm, &mut self.residents] {
            if let Some(map) = &mut columns.map {
                map.remove(&key);
                shrink_sparse(map);
            }
            columns.changed.remove(&key);
        }
        self.sites.remove(&key);
    }

    fn columns(&mut self, kind: TerrainKind) -> &mut Columns {
        match kind {
            TerrainKind::Gameplay => &mut self.farm,
            TerrainKind::Residents => &mut self.residents,
        }
    }
}

#[derive(Default)]
pub(super) struct TickLists {
    pub(super) ready: bool,
    ticking: Arc<Vec<ChunkPos>>,
    entities: Arc<Vec<ChunkPos>>,
    clocks: Arc<Vec<ChunkPos>>,
}

impl TickLists {
    pub(super) fn clear(&mut self) {
        self.ready = false;
        Arc::make_mut(&mut self.ticking).clear();
        Arc::make_mut(&mut self.entities).clear();
        Arc::make_mut(&mut self.clocks).clear();
    }

    pub(super) fn record(&mut self, key: ChunkPos, status: FullChunkStatus, clock: bool) {
        let ticking = matches!(
            status,
            FullChunkStatus::EntityTicking | FullChunkStatus::BlockTicking
        );
        if ticking {
            Arc::make_mut(&mut self.ticking).push(key);
        }
        if status == FullChunkStatus::EntityTicking {
            Arc::make_mut(&mut self.entities).push(key);
        }
        if ticking || clock {
            Arc::make_mut(&mut self.clocks).push(key);
        }
    }
}

impl Chunks {
    pub(super) fn attach_terrain(&mut self, key: ChunkPos) {
        let loaded = &self.visible[&key];
        *loaded.chunk.terrain.lock().unwrap() = Arc::downgrade(&self.terrain);
        self.terrain.lock().unwrap().invalidate(key);
        if !loaded.village_claims.is_empty() {
            self.claims.insert(key);
        }
    }

    pub(super) fn take_terrain(
        &self,
        kind: TerrainKind,
        include: impl Fn(ChunkPos, &Loaded) -> bool,
    ) -> Terrain {
        let (map, changed) = {
            let mut cache = self.terrain.lock().unwrap();
            let columns = cache.columns(kind);
            (columns.map.take(), std::mem::take(&mut columns.changed))
        };
        let snapshot = |key, loaded: &Loaded| {
            include(key, loaded).then(|| (key, loaded.chunk.read().unwrap().clone()))
        };
        let Some(mut map) = map else {
            return self
                .visible
                .iter()
                .filter_map(|(&key, loaded)| snapshot(key, loaded))
                .collect();
        };
        for key in changed {
            if let Some(entry) = self
                .visible
                .get(&key)
                .and_then(|loaded| snapshot(key, loaded))
            {
                map.insert(entry.0, entry.1);
            } else {
                map.remove(&key);
            }
        }
        map
    }

    pub(super) fn return_terrain(&self, kind: TerrainKind, map: Terrain) {
        let mut cache = self.terrain.lock().unwrap();
        let columns = cache.columns(kind);
        let mut map = map;
        for key in &columns.changed {
            map.remove(key);
        }
        columns.map = Some(map);
    }

    // Readers can mutate individual holders without copying the key buffers.
    // Outside a scheduler claim callers still apply their own readiness tests.
    fn keys_for(&self, keys: &Arc<Vec<ChunkPos>>) -> Arc<Vec<ChunkPos>> {
        if self.tick_lists.ready {
            keys.clone()
        } else {
            Arc::new(self.visible.keys().copied().collect())
        }
    }

    pub(super) fn ticking_keys(&self) -> Arc<Vec<ChunkPos>> {
        self.keys_for(&self.tick_lists.ticking)
    }

    pub(super) fn entity_ticking_keys(&self) -> Arc<Vec<ChunkPos>> {
        self.keys_for(&self.tick_lists.entities)
    }

    pub(super) fn get_mut(&mut self, key: &ChunkPos) -> Option<&mut Loaded> {
        let loaded = self.visible.get_mut(key)?;
        self.pending.insert(*key);
        Some(loaded)
    }

    pub(super) fn visit_pending(&mut self, mut visit: impl FnMut(&mut Loaded)) {
        self.pending.retain(|key| {
            let Some(loaded) = self.visible.get_mut(key) else {
                return false;
            };
            visit(loaded);
            loaded.farm.has_updates()
                || loaded.circuit.has_updates()
                || loaded.circuit.registration.is_some()
                || loaded
                    .liquid
                    .as_ref()
                    .is_some_and(|queue| queue.registration.is_some())
        });
    }

    pub(super) fn key(stores: ChunkStores) -> DataKey<RegionChunks> {
        DataKey::new(
            move |owner| {
                let chunks = Arc::new(Mutex::new(Self::default()));
                stores
                    .lock()
                    .unwrap()
                    .insert(owner, Arc::downgrade(&chunks));
                RegionChunks {
                    owner,
                    stores: stores.clone(),
                    chunks,
                }
            },
            |from, to, _| {
                // Topology changes wait for both owners to release their claims.
                let from = std::mem::take(&mut *from.lock());
                let mut to = to.lock();
                for (pos, loaded) in from.visible {
                    to.visible.insert(pos, loaded);
                    to.attach_terrain(pos);
                }
                to.pending.extend(from.pending);
                to.farm_active.extend(from.farm_active);
                to.dormant.extend(from.dormant);
                to.lightning.extend(from.lightning);
                to.patrol_spawn_delay = to.patrol_spawn_delay.max(from.patrol_spawn_delay);
                to.cat_spawn_delay = to.cat_spawn_delay.max(from.cat_spawn_delay);
            },
            |from, children| {
                let from = std::mem::take(&mut *from.lock());
                for (pos, value) in from.visible {
                    if let Some(child) = children.at(pos) {
                        let mut child = child.lock();
                        child.patrol_spawn_delay = from.patrol_spawn_delay;
                        child.cat_spawn_delay = from.cat_spawn_delay;
                        if from.pending.contains(&pos) {
                            child.pending.insert(pos);
                        }
                        if from.farm_active.contains(&pos) {
                            child.farm_active.insert(pos);
                        }
                        child.visible.insert(pos, value);
                        child.attach_terrain(pos);
                    }
                }
                for (pos, delay) in from.lightning {
                    if let Some(child) = children.at(pos) {
                        child.lock().lightning.insert(pos, delay);
                    }
                }
                for (pos, value) in from.dormant {
                    if let Some(child) = children.at(pos) {
                        let mut child = child.lock();
                        child.patrol_spawn_delay = from.patrol_spawn_delay;
                        child.cat_spawn_delay = from.cat_spawn_delay;
                        child.dormant.insert(pos, value);
                    }
                }
            },
        )
    }

    pub(super) fn retain_views(
        &mut self,
        live: &TickWorld,
        index: &Index,
        retired: &Retired,
        mut keep: impl FnMut(&ChunkPos, &mut Loaded) -> bool,
    ) {
        let resident = |pos| {
            live.chunk_state(pos).is_some_and(|state| {
                !state.unloading && state.generated == Some(crate::holder::ChunkStatus::Full)
            })
        };
        self.lightning.retain(|&pos, _| resident(pos));
        let mut batch = Vec::new();
        let mut evicted = false;
        for (_, loaded) in self.dormant.extract_if(|&pos, _| !resident(pos)) {
            if let Some(snapshot) = Arc::into_inner(loaded.chunk) {
                batch.push(snapshot);
            }
        }
        for (pos, mut loaded) in self.visible.extract_if(|pos, loaded| {
            if !loaded.lids.is_empty() || !loaded.barrels.is_empty() {
                self.pending.insert(*pos);
            }
            // Claim the lifecycle callback here so the retention predicate
            // cannot queue it for delivery after the column is unpublished.
            let events = loaded.events.take();
            let retained = keep(pos, loaded);
            loaded.events = events;
            if retained {
                return false;
            }
            self.pending.remove(pos);
            true
        }) {
            evicted = true;
            let save = loaded.events.as_ref().is_none_or(|events| {
                events.lifecycle.is_none() || events.unload(pos, loaded.editable)
            });
            if !save {
                dirty::discard(pos, &loaded.chunk);
            }
            self.farm_active.remove(&pos);
            self.claims.remove(&pos);
            *loaded.chunk.terrain.lock().unwrap() = Weak::new();
            self.terrain.lock().unwrap().remove(pos);
            {
                let mut index = index.lock().unwrap();
                index.remove(&pos);
                shrink_sparse(&mut index);
            }
            if save
                && (loaded.gateways.active()
                    || loaded.circuit.registration.is_some()
                    || loaded
                        .liquid
                        .as_ref()
                        .is_some_and(|q| q.registration.is_some()))
                && resident(pos)
            {
                // The queues still publish into the same shared chunk.
                // Drop unrelated discovery caches until the next attachment.
                loaded.spawners = None;
                loaded.furnaces = None;
                loaded.stands = Default::default();
                loaded.farm = Default::default();
                self.dormant.insert(pos, loaded);
            } else {
                if save
                    && let Some(delay) = loaded.lightning_tick
                    && resident(pos)
                {
                    self.lightning.insert(pos, delay);
                }
                if let Some(snapshot) = Arc::into_inner(loaded.chunk) {
                    batch.push(snapshot);
                }
            }
        }
        if evicted && self.tick_lists.ready {
            // A former visible holder can now be in the dormant queue.
            let lists = &mut self.tick_lists;
            for list in [&mut lists.ticking, &mut lists.entities, &mut lists.clocks] {
                Arc::make_mut(list).retain(|key| self.visible.contains_key(key));
            }
        }
        shrink_sparse(&mut self.visible);
        shrink_sparse(&mut self.dormant);
        retired.release(batch);
    }

    pub(super) fn resume(
        &mut self,
        pos: ChunkPos,
    ) -> (
        circuit::Queue,
        Option<liquid::Queue>,
        gateway::Clocks,
        Option<i32>,
    ) {
        self.pending.insert(pos);
        self.dormant.remove(&pos).map_or_else(
            || {
                (
                    Default::default(),
                    None,
                    Default::default(),
                    self.lightning.remove(&pos),
                )
            },
            |mut loaded| {
                loaded.circuit.observed = false;
                loaded.gateways.invalidate();
                (
                    loaded.circuit,
                    loaded.liquid,
                    loaded.gateways,
                    loaded.lightning_tick,
                )
            },
        )
    }

    pub(super) fn clocks(&self) -> Arc<Vec<ChunkPos>> {
        self.keys_for(&self.tick_lists.clocks)
    }

    pub(super) fn dormant_keys(&self) -> Vec<ChunkPos> {
        self.dormant.keys().copied().collect()
    }

    pub(super) fn clock(&mut self, key: ChunkPos) -> &mut Loaded {
        self.visible
            .get_mut(&key)
            .or_else(|| self.dormant.get_mut(&key))
            .unwrap()
    }
}

pub(super) type Order = (i32, i64);

pub(super) enum Next {
    Due(Order),
    Future,
    Empty,
}

// LevelChunkTicks.unpack starts at -count in *each* chunk. Heads can
// therefore tie exactly after a reload. LevelTicks inserts those heads into
// a PriorityQueue in nextTickForContainer's fastutil iteration order, which
// depends on earlier collisions, removals, growth and region transfers.
// Keep just the keys here. The relative deadlines travel in the chunks.
#[derive(Default)]
pub(super) struct TickIndex(crate::region::ChunkOrder);

impl TickIndex {
    pub(super) fn key() -> DataKey<Self> {
        DataKey::new(
            |_| Self::default(),
            |from, into, _| {
                for key in from.keys() {
                    into.add(key);
                }
            },
            |from, children| {
                for key in from.keys() {
                    if let Some(into) = children.at(key) {
                        into.add(key);
                    }
                }
            },
        )
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.0.keys()
    }

    pub(super) fn add(&mut self, key: ChunkPos) {
        self.0.add(key);
    }

    // A live container identifies the request that registered it.
    // Requests may arrive between passes, including in an inactive chunk.
    pub(super) fn sync(&mut self, chunks: &Chunks, registration: impl Fn(&Loaded) -> Option<i64>) {
        let gone: Vec<_> = self
            .keys()
            .filter(|k| {
                chunks
                    .get(k)
                    .or_else(|| chunks.dormant.get(k))
                    .and_then(&registration)
                    .is_none()
            })
            .collect();
        for key in gone {
            self.0.remove_key(key);
        }
        let mut added = Vec::new();
        let clocks = chunks.clocks();
        let candidates = clocks
            .iter()
            .chain(&chunks.pending)
            .chain(chunks.dormant.keys());
        for &key in candidates {
            let Some(loaded) = chunks.get(&key).or_else(|| chunks.dormant.get(&key)) else {
                continue;
            };
            if let Some(order) = registration(loaded)
                && !self.0.contains(key)
            {
                added.push((order, key.z, key.x));
            }
        }
        added.sort_unstable();
        added.dedup();
        for (_, z, x) in added {
            self.add(ChunkPos::new(x, z));
        }
    }

    // Drain only up to the region budget. The caller removes the winning
    // entry from its own queue and supplies the new head. Losing entries
    // retain their original deadlines and stay visible to duplicate checks.
    pub(super) fn drain<T>(
        &mut self,
        eligible: HashMap<ChunkPos, Order>,
        limit: usize,
        mut pop: impl FnMut(ChunkPos) -> (T, Next),
    ) -> Vec<T> {
        if eligible.is_empty() {
            return Vec::new();
        }
        let mut heap = Heads::default();
        self.0.retain(|key| {
            let Some(&order) = eligible.get(&key) else {
                return true;
            };
            heap.offer(Head { key, order });
            false
        });
        let mut due = Vec::new();
        while due.len() < limit {
            let Some(Head { key, .. }) = heap.poll() else {
                break;
            };
            // drainFromCurrentContainer retains the current chunk on a
            // tie. Re-inserting it into the heap would change the order.
            let best = heap.0.first().map(|head| head.order);
            loop {
                let (entry, next) = pop(key);
                due.push(entry);
                match next {
                    Next::Empty => break,
                    Next::Due(order) if due.len() < limit => {
                        if best.is_none_or(|other| order <= other) {
                            continue;
                        }
                        heap.offer(Head { key, order });
                    }
                    _ => self.add(key),
                }
                break;
            }
        }
        // Java PriorityQueue iterates in heap array order.
        for head in heap.0 {
            self.add(head.key);
        }
        due
    }
}

#[derive(Clone, Copy)]
struct Head {
    key: ChunkPos,
    order: Order,
}

// java.util.PriorityQueue preserves the parent on equal offers and
// prefers the left child on poll. Rust BinaryHeap resolves ties differently.
#[derive(Default)]
struct Heads(Vec<Head>);

impl Heads {
    fn offer(&mut self, head: Head) {
        let mut at = self.0.len();
        self.0.push(head);
        while at > 0 {
            let parent = (at - 1) / 2;
            if self.0[parent].order <= head.order {
                break;
            }
            self.0[at] = self.0[parent];
            at = parent;
        }
        self.0[at] = head;
    }

    fn poll(&mut self) -> Option<Head> {
        self.0.first()?;
        let top = self.0.swap_remove(0);
        if self.0.is_empty() {
            return Some(top);
        }
        let tail = self.0[0];
        let mut at = 0;
        while at < self.0.len() / 2 {
            let mut child = 2 * at + 1;
            if child + 1 < self.0.len() && self.0[child + 1].order < self.0[child].order {
                child += 1;
            }
            if tail.order <= self.0[child].order {
                break;
            }
            self.0[at] = self.0[child];
            at = child;
        }
        self.0[at] = tail;
        Some(top)
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct Activations {
    states: HashMap<ChunkPos, (bool, u64)>,
    next: u64,
}

// Both Java fixtures expose the holder transitions that feed the queues.
// A holder's first activation survives demotion and reentry until unload.
#[cfg(test)]
impl Activations {
    pub(super) fn reload(&mut self, keys: &[ChunkPos]) {
        self.next = 0;
        for &key in keys {
            let entry = self.states.entry(key).or_insert((true, 0));
            entry.1 = if entry.0 {
                self.next += 1;
                self.next
            } else {
                0
            };
        }
    }

    pub(super) fn set(&mut self, key: ChunkPos, active: bool) {
        let entry = self.states.get_mut(&key).unwrap();
        assert_ne!(entry.0, active);
        entry.0 = active;
        if active && entry.1 == 0 {
            self.next += 1;
            entry.1 = self.next;
        }
    }

    pub(super) fn status(&self, key: ChunkPos) -> (bool, u64) {
        self.states[&key]
    }
}

#[cfg(test)]
pub(super) fn transfer(index: TickIndex, center: ChunkPos, offset: i64) -> TickIndex {
    use crate::data::RegionData;
    use crate::region::Regionizer;

    // At exponent zero the eight-section buffers reach the west and
    // east columns of the view, leaving three unowned columns between.
    let mut regions = Regionizer::new(0);
    let owners = [-10, 10].map(|dx| {
        let pos = ChunkPos::new(center.x + dx, center.z);
        regions.add_chunk(pos).unwrap();
        regions.owner(pos).unwrap()
    });
    assert_ne!(owners[0], owners[1]);
    let key = TickIndex::key();
    let mut parent = RegionData::new(0);
    *parent.get_or_create(&key) = index;
    let mut children = parent.split(&regions, &owners);
    let mut destination = RegionData::new(1);
    for owner in owners {
        destination.merge(children.remove(&owner).unwrap(), offset);
    }
    std::mem::take(destination.get_or_create(&key))
}

#[test]
#[ignore = "requires vanilla registry and fluids snapshots"]
fn first_activation_with_writer_and_dormant_view_clocks() -> io::Result<()> {
    use crate::fluids::{Fluids, VANILLA_FLUIDS};
    use crate::nbt::{Compound, Tag};
    use crate::registry::VANILLA_SNAPSHOT;

    const WEST: ChunkPos = ChunkPos::new(0, 2);
    const EAST: ChunkPos = ChunkPos::new(4, 2);
    const NEXT: ChunkPos = ChunkPos::new(3, 2);
    fn delays(data: &ChunkData) -> Vec<i32> {
        let read = |list: &[Tag]| {
            list.iter()
                .map(|t| {
                    let Tag::Compound(fields) = t else {
                        unreachable!()
                    };
                    let Some(&Tag::Int(delay)) = fields.get("t") else {
                        unreachable!()
                    };
                    delay
                })
                .collect::<Vec<_>>()
        };
        let blocks = read(data.block_ticks().unwrap());
        assert_eq!(blocks, read(data.fluid_ticks().unwrap()));
        blocks
    }
    fn registrations(loaded: &Loaded) -> [i64; 2] {
        [
            loaded.circuit.registration.unwrap(),
            loaded.liquid.as_ref().unwrap().registration.unwrap(),
        ]
    }

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let fluids = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    world.install_circuit(false, 1_000_000, None);
    world.install_fluids(fluids);
    for key in [WEST, EAST] {
        let mut data = crate::storage::flat_chunk(key);
        let saved = |id: &str| {
            let mut fields = Compound::new();
            fields.insert("i", Tag::String(id.into()));
            for (name, value) in [("x", key.x * 16), ("y", 64), ("z", 32), ("t", 50), ("p", 0)] {
                fields.insert(name, Tag::Int(value));
            }
            Tag::Compound(fields)
        };
        data.push_block_tick(saved("minecraft:observer"));
        data.set_fluid_ticks(vec![saved("minecraft:water")]);
        world.save.write(&data)?;
    }

    // Both edges are initially full but have never ticked. Only the
    // additional live requests in the west may age before first activation.
    let (view, _) = world.watch(CENTER)?;
    let circuit = world.circuit.clone();
    let dirty = world.dirty.clone();
    let counter = world.next_tick_order.clone();
    let (orders, token) = world.call(CENTER, move |chunks| -> io::Result<_> {
        let west = chunks.get_mut(&WEST).unwrap();
        let pos = [1, 64, 32];
        west.schedule(pos, "minecraft:observer", 5, 0, circuit.get().unwrap())?;
        west.schedule_trapdoor_water(pos, &dirty, &counter)?;
        Ok((
            registrations(west),
            chunks.get_mut(&EAST).unwrap().begin_write(),
        ))
    })??;
    let (next, _) = world.watch(NEXT)?;
    drop(view);
    for _ in 0..8 {
        world.call(NEXT, |_| ())?;
    }
    assert_ne!(world.live.chunk_state(EAST).unwrap().tick_activation, 0);
    assert_eq!(world.live.chunk_state(WEST).unwrap().tick_activation, 0);
    let access = world.access();
    let overdue = world.call(NEXT, move |chunks| {
        // A writer prevents dispatch and NBT edits, even though the new
        // holder promotion has registered both queues in activation order.
        registrations(&chunks[&EAST]);
        assert_eq!(delays(&chunks[&EAST].chunk.read().unwrap()), [50]);
        assert!(!chunks.contains_key(&WEST));
        assert!(access.owned_chunk(WEST).is_none());
        let west = &chunks.dormant[&WEST];
        assert_eq!(registrations(west), orders);
        delays(&west.chunk.read().unwrap())
    })?;
    assert_eq!(overdue[0], 50);
    assert!(overdue[1] < 0);
    drop(token);
    let (again, _) = world.watch(CENTER)?;
    let resumed = world.call(CENTER, move |chunks| {
        assert_eq!(registrations(&chunks[&WEST]), orders);
        assert!(!chunks.dormant.contains_key(&WEST));
        delays(&chunks[&WEST].chunk.read().unwrap())
    })?;
    assert_eq!(resumed[0], 50);
    assert!(resumed[1] < overdue[1]);
    // Leave the holder's ticket range while retaining the owner. Once
    // it retires, only the packed chunk survives, ready for a fresh load.
    let far = ChunkPos::new(17, 2);
    let (distant, _) = world.watch(far)?;
    drop((next, again));
    for _ in 0..32 {
        world.call(far, |_| ())?;
        if world.live.chunk_state(WEST).is_none() {
            break;
        }
    }
    assert!(world.live.chunk_state(WEST).is_none());
    assert!(world.call(far, |chunks| !chunks.dormant.contains_key(&WEST))?);
    drop(distant);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn tick_lists_distinguish_demotion_and_queue_only_columns() {
    let mut lists = TickLists::default();
    let [entity, block, queue, idle] = [0, 1, 2, 3].map(|x| ChunkPos::new(x, 0));
    lists.record(entity, FullChunkStatus::EntityTicking, false);
    lists.record(block, FullChunkStatus::BlockTicking, false);
    lists.record(queue, FullChunkStatus::Full, true);
    lists.record(idle, FullChunkStatus::Full, false);
    assert_eq!(lists.entities.as_slice(), &[entity]);
    assert_eq!(lists.ticking.as_slice(), &[entity, block]);
    assert_eq!(lists.clocks.as_slice(), &[entity, block, queue]);
    let capacity = lists.ticking.capacity();
    lists.clear();
    lists.record(entity, FullChunkStatus::Full, false);
    assert!(lists.entities.is_empty() && lists.ticking.is_empty());
    assert_eq!(lists.ticking.capacity(), capacity);
}

#[test]
fn terrain_maps_refresh_publications_changed_during_and_between_passes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (_view, _) = world.watch(CENTER)?;
    world.call(CENTER, |chunks| {
        for kind in [TerrainKind::Residents, TerrainKind::Gameplay] {
            let first = chunks.take_terrain(kind, |_, _| true);
            let len = first.len();
            let data = &chunks[&CENTER].chunk;
            let fresh = Arc::new((*first[&CENTER]).clone());
            *data.write().unwrap() = fresh.clone();
            chunks.return_terrain(kind, first);
            let second = chunks.take_terrain(kind, |_, _| true);
            assert!(Arc::ptr_eq(&second[&CENTER], &fresh));
            assert_eq!(second.len(), len);
            chunks.return_terrain(kind, second);
            *data.write().unwrap() = Arc::new((*fresh).clone());
            let third = chunks.take_terrain(kind, |_, _| true);
            assert!(!Arc::ptr_eq(&third[&CENTER], &fresh));
            assert_eq!(third.len(), len);
        }
    })?;
    executor.shutdown().unwrap();
    Ok(())
}
