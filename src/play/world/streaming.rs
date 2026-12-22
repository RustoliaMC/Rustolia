//! Off-owner terrain for the outer part of a viewer's send distance.
//! One bounded queue per level avoids tying up a region or creating a
//! generation pool per login. The foreground view owns interactive chunks.
//!
//! 1. Dequeue live requests and serialize overlapping work per tile.
//! 2. Reserve and install the halo, then prepare light without file guards.
//! 3. Release the tile and encode snapshots outside the cache shard locks.
//! 4. Deliver the result once, unless the connection cancelled the request.
use super::*;
use crate::chunk_wire::{ChunkAntiXray, ChunkIds, ChunkPackets, LightPacket};
use crate::generation::{SHARDS, chunk_cache_shard};
#[cfg(test)]
use crate::protocol::Connection;
use crate::protocol::PreparedFrame;
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Condvar;
use std::thread::{self, JoinHandle};

mod limits;
pub(super) use limits::Permit;
pub(in crate::play) use limits::{Budget, Limiter};

/// Moonrise loads the API view plus one column, with a further neighbor
/// for sending and ticking. Align interior tiles globally for reuse, and
/// shift only edge tiles inward so their five-wide halo stays in bounds.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(in crate::play) struct Load {
    pub(super) center: ChunkPos,
    pub(super) radius: u8,
}

impl Load {
    pub(in crate::play) fn contains(self, center: ChunkPos) -> bool {
        self.center
            .x
            .abs_diff(center.x)
            .max(self.center.z.abs_diff(center.z))
            <= u32::from(self.radius)
    }

    pub(in crate::play) fn covers(self, p: ChunkPos) -> bool {
        self.center.x.abs_diff(p.x).max(self.center.z.abs_diff(p.z)) <= u32::from(self.radius) + 1
    }

    pub(in crate::play) fn tile(self, p: ChunkPos) -> ChunkPos {
        let r = i32::from(self.radius);
        let align = |p: i32, c: i32| (p.div_euclid(3) * 3 + 1).clamp(c - r, c + r);
        ChunkPos::new(align(p.x, self.center.x), align(p.z, self.center.z))
    }
}

impl View {
    pub(in crate::play) fn load_bounds(&self, send: u8) -> Load {
        Load {
            center: self.center,
            radius: self.expansion.as_ref().map_or(send, |lease| lease.load),
        }
    }
}

/// Read-only visibility for tracker snapshots. Entity interactions and
/// mutation paths continue to take a live, region-owned View.
#[derive(Clone, Copy)]
pub(in crate::play) struct TrackingView<'a> {
    pub center: ChunkPos,
    pub radius: i32,
    pub core: Option<&'a HashMap<ChunkPos, u64>>,
    pub sent: Option<&'a HashMap<ChunkPos, Stamp>>,
}

impl From<ChunkPos> for TrackingView<'_> {
    fn from(center: ChunkPos) -> Self {
        Self {
            center,
            radius: i32::from(VIEW_RADIUS),
            core: None,
            sent: None,
        }
    }
}

impl TrackingView<'_> {
    pub fn visible(self, pos: ChunkPos) -> bool {
        self.radius > 0
            && super::visible(self.center, pos)
            && self.core.is_none_or(|core| core.contains_key(&pos))
            || self.sent.is_some_and(|sent| sent.contains_key(&pos))
    }

    pub fn grid(self) -> impl Iterator<Item = ChunkPos> {
        let r = self.radius;
        (-r..=r)
            .flat_map(move |dz| {
                (-r..=r).map(move |dx| ChunkPos::new(self.center.x + dx, self.center.z + dz))
            })
            .filter(move |&p| self.visible(p))
    }
}

type PluginChunkWork = Box<dyn FnOnce(Option<&World>) + Send>;

enum Work {
    Terrain(Request),
    Plugin(PluginChunkWork),
}

const QUEUE_CAPACITY: usize = 256;
const TILE_PRUNE_THRESHOLD: usize = 1024;

#[derive(Default)]
struct ChunkPipelineMetrics {
    active_workers: AtomicUsize,
    completed_tiles: AtomicU64,
    cancelled_tiles: AtomicU64,
}

struct ActiveWorker<'a>(&'a AtomicUsize);

impl Drop for ActiveWorker<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl ChunkPipelineMetrics {
    fn enter(&self) -> ActiveWorker<'_> {
        self.active_workers.fetch_add(1, Ordering::Relaxed);
        ActiveWorker(&self.active_workers)
    }

    fn cancel(&self) {
        self.cancelled_tiles.fetch_add(1, Ordering::Relaxed);
    }
}

impl WorldAccess {
    /// Active terrain workers, completed nonempty tile deliveries and cancelled
    /// requests since this level's streaming pool started. Excludes plugin jobs.
    pub fn chunk_pipeline_metrics(&self) -> (usize, u64, u64) {
        let Some(world) = self.world.upgrade() else {
            return (0, 0, 0);
        };
        let pool = world.stream_worker.lock().unwrap();
        let Some(queue) = pool.as_ref().and_then(|worker| worker.queue.upgrade()) else {
            return (0, 0, 0);
        };
        let metrics = &queue.metrics;
        (
            metrics.active_workers.load(Ordering::Relaxed),
            metrics.completed_tiles.load(Ordering::Relaxed),
            metrics.cancelled_tiles.load(Ordering::Relaxed),
        )
    }
}

#[derive(Default)]
struct WorkQueue {
    metrics: ChunkPipelineMetrics,
    state: Mutex<QueueState>,
    available: Condvar,
}

#[derive(Default)]
struct QueueState {
    pending: VecDeque<Work>,
    retries: VecDeque<(Instant, Request)>,
    closed: bool,
}

impl WorkQueue {
    fn len(&self) -> usize {
        let state = self.state.lock().unwrap();
        state.pending.len() + state.retries.len()
    }

    fn try_send(&self, work: Work) -> Result<(), mpsc::TrySendError<Work>> {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return Err(mpsc::TrySendError::Disconnected(work));
        }
        if state.pending.len() + state.retries.len() >= QUEUE_CAPACITY {
            return Err(mpsc::TrySendError::Full(work));
        }
        state.pending.push_back(work);
        drop(state);
        self.available.notify_one();
        Ok(())
    }

    fn recv(&self) -> Option<Work> {
        let mut state = self.state.lock().unwrap();
        loop {
            let work = if state
                .retries
                .front()
                .is_some_and(|(at, _)| state.closed || *at <= Instant::now())
            {
                Work::Terrain(state.retries.pop_front().unwrap().1)
            } else if let Some(work) = state.pending.pop_front() {
                work
            } else if state.closed {
                return None;
            } else {
                state = if let Some(&(at, _)) = state.retries.front() {
                    let delay = at.saturating_duration_since(Instant::now());
                    self.available.wait_timeout(state, delay).unwrap().0
                } else {
                    self.available.wait(state).unwrap()
                };
                continue;
            };
            if let Work::Terrain(request) = &work
                && (state.closed || request.cancelled.load(Ordering::Acquire))
            {
                self.metrics.cancel();
                continue;
            }
            return Some(work);
        }
    }

    // Keep the original reply channel across checkpoint contention. An idle
    // worker can wait on the queue until new work arrives or the retry is due.
    fn defer(&self, request: Request) {
        let mut state = self.state.lock().unwrap();
        if state.closed || request.cancelled.load(Ordering::Acquire) {
            self.metrics.cancel();
            return;
        }
        // At most one additional retry per worker can return to a full queue.
        // A fixed delay and insertion under the mutex keep deadlines ordered.
        let delay = Duration::from_millis(10);
        state.retries.push_back((Instant::now() + delay, request));
        if state.pending.is_empty() && state.retries.len() == 1 {
            // Keep an idle worker available for new arrivals. No file guard
            // survives the failed reservation, even during this short wait.
            let _wait = self
                .available
                .wait_timeout_while(state, delay, |s| {
                    !s.closed && s.pending.is_empty() && s.retries.len() == 1
                })
                .unwrap();
        }
    }

    fn process_tile(
        &self,
        world: &World,
        request: Request,
        stopped: &Arc<AtomicBool>,
        encoded: &EncodedCache,
    ) {
        let cancelled =
            || request.cancelled.load(Ordering::Acquire) || stopped.load(Ordering::Acquire);
        if cancelled() {
            self.metrics.cancel();
            return;
        }
        let tile = request.tile.clone();
        let guard = match tile.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::WouldBlock) => return self.defer(request),
            Err(std::sync::TryLockError::Poisoned(error)) => panic!("{error}"),
        };
        if cancelled() {
            self.metrics.cancel();
            return;
        }
        let active = self.metrics.enter();
        let prepared = world.prepare_terrain_columns(&request, stopped);
        if matches!(&prepared, Err(error) if error.kind() == io::ErrorKind::WouldBlock) {
            drop(active);
            self.defer(request);
            return;
        }
        drop(guard);
        let result = prepared
            .and_then(|terrain| world.encode_terrain(&request, terrain, encoded, cancelled));
        drop(active);
        let completed = result.as_ref().is_ok_and(|columns| !columns.is_empty());
        if cancelled() || request.reply.send(result).is_err() {
            self.metrics.cancel();
        } else if completed {
            self.metrics.completed_tiles.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.available.notify_all();
    }
}

fn tile_lock(tiles: &mut HashMap<ChunkPos, Weak<Mutex<()>>>, center: ChunkPos) -> Arc<Mutex<()>> {
    if let Some(tile) = tiles.get(&center).and_then(Weak::upgrade) {
        return tile;
    }
    if tiles.len() >= TILE_PRUNE_THRESHOLD {
        tiles.retain(|_, tile| tile.strong_count() != 0);
    }
    let tile = Arc::new(Mutex::new(()));
    tiles.insert(center, Arc::downgrade(&tile));
    tile
}

pub(in crate::play) fn terrain_workers() -> usize {
    static WORKERS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *WORKERS.get_or_init(|| thread::available_parallelism().map_or(4, |n| n.get().clamp(4, 16)))
}

pub(super) fn terrain_batch_size() -> usize {
    terrain_workers() * 2
}

pub(super) struct Worker {
    queue: Weak<WorkQueue>,
    joins: Vec<JoinHandle<()>>,
    stopped: Arc<AtomicBool>,
    tiles: HashMap<ChunkPos, Weak<Mutex<()>>>,
}

impl Worker {
    pub(super) fn snapshot(&self) -> (usize, usize) {
        self.queue.upgrade().map_or((0, 0), |queue| {
            (
                queue.len(),
                queue.metrics.active_workers.load(Ordering::Relaxed),
            )
        })
    }

    pub(super) fn queue_depths(&self) -> (usize, usize) {
        self.queue.upgrade().map_or((0, 0), |queue| {
            let state = queue.state.lock().unwrap();
            // Plugin full-column requests use foreground loading. Terrain
            // streaming and its deferred retries use background generation.
            let foreground = state
                .pending
                .iter()
                .filter(|job| matches!(job, Work::Plugin(_)))
                .count();
            (
                foreground,
                state.pending.len() - foreground + state.retries.len(),
            )
        })
    }

    fn start(level: Weak<World>) -> io::Result<Self> {
        let count = terrain_workers();
        let queue = Arc::new(WorkQueue::default());
        let encoded = Arc::new(EncodedCache::default());
        let mut pool = Self {
            queue: Arc::downgrade(&queue),
            joins: Vec::with_capacity(count),
            stopped: Arc::new(AtomicBool::new(false)),
            tiles: HashMap::new(),
        };
        for i in 0..count {
            let (level, queue, stopped, encoded) = (
                level.clone(),
                queue.clone(),
                pool.stopped.clone(),
                encoded.clone(),
            );
            match thread::Builder::new()
                .name(format!("terrain-stream-{i}"))
                .spawn(move || {
                    while let Some(work) = queue.recv() {
                        let request = match work {
                            Work::Terrain(request) => request,
                            Work::Plugin(work) => {
                                let world = level.upgrade();
                                work(
                                    world
                                        .as_deref()
                                        .filter(|_| !stopped.load(Ordering::Acquire)),
                                );
                                continue;
                            }
                        };
                        let Some(world) = level.upgrade() else {
                            queue.metrics.cancel();
                            continue;
                        };
                        queue.process_tile(&world, request, &stopped, &encoded);
                    }
                }) {
                Ok(join) => pool.joins.push(join),
                Err(error) => {
                    let _ = pool.stop();
                    return Err(error);
                }
            }
        }
        Ok(pool)
    }

    fn try_send(&self, work: Work) -> Result<(), mpsc::TrySendError<Work>> {
        match self.queue.upgrade() {
            Some(queue) => queue.try_send(work),
            None => Err(mpsc::TrySendError::Disconnected(work)),
        }
    }

    fn close(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(queue) = self.queue.upgrade() {
            queue.close();
        }
    }

    fn stop(mut self) -> io::Result<()> {
        self.close();
        let mut result = Ok(());
        for join in self.joins.drain(..) {
            if join.join().is_err() {
                result = Err(io::Error::other("terrain worker failed"));
            }
        }
        result
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.close();
    }
}

struct Request {
    center: ChunkPos,
    wanted: Arc<[ChunkPos]>,
    tile: Arc<Mutex<()>>,
    generate: bool,
    light_only: bool,
    compression: Option<i32>,
    reply: mpsc::Sender<io::Result<Vec<Column>>>,
    cancelled: Arc<AtomicBool>,
}

struct PreparedTerrain<'a> {
    registry: &'a RegistrySnapshot,
    tile: Arc<simulation::Tile>,
    chunks: Vec<Arc<ChunkData>>,
    revisions: Vec<(TileRevision, u64)>,
    packets_light: Vec<Option<LightPacket>>,
}

pub(in crate::play) struct Column {
    pub pos: ChunkPos,
    payload: ColumnPayload,
    pub stamp: Stamp,
}

enum ColumnPayload {
    Encoded(Arc<EncodedPacket>),
    Light(LightPacket),
    Failed(io::Error),
    // The connection checks the current permission when it drains this batch.
    Pending {
        light: LightPacket,
        chunks: Arc<[Arc<ChunkData>]>,
        index: usize,
    },
}

const ENCODED_COLUMNS: usize = 4096;
const ENCODED_BYTES: usize = 128 * 1024 * 1024;

#[derive(Default)]
struct EncodedPacket {
    payload: Vec<u8>,
    // Prepared frames contain no connection-specific encryption state.
    frame: Option<Arc<PreparedFrame>>,
}

impl EncodedPacket {
    fn cache_bytes(&self) -> usize {
        self.payload.capacity() + self.frame.as_ref().map_or(0, |frame| frame.byte_len())
    }
}

struct EncodedColumn {
    source: Weak<ChunkData>,
    revision: TileRevision,
    biome_revision: u64,
    last_access: u64,
    light_len: usize,
    compression: Option<i32>,
    packet: Arc<EncodedPacket>,
}

#[derive(Default)]
struct EncodedCache {
    shards: [Mutex<EncodedShard>; SHARDS],
}

impl EncodedCache {
    fn encode(
        &self,
        source: &Arc<ChunkData>,
        revisions: (TileRevision, u64),
        light: &LightPacket,
        compression: Option<i32>,
        build: impl FnOnce() -> io::Result<EncodedPacket>,
    ) -> ColumnPayload {
        let hit = self
            .shard(source.pos())
            .get(source, revisions, light, compression);
        if let Some(packet) = hit {
            return ColumnPayload::Encoded(packet);
        }
        // Never serialize or compress a packet under the shard mutex.
        let packet = match build() {
            Ok(packet) => Arc::new(packet),
            Err(error) => return ColumnPayload::Failed(error),
        };
        self.shard(source.pos())
            .insert(source, revisions, light, compression, packet.clone());
        ColumnPayload::Encoded(packet)
    }

    fn shard(&self, pos: ChunkPos) -> std::sync::MutexGuard<'_, EncodedShard> {
        self.shards[chunk_cache_shard(pos)].lock().unwrap()
    }
}

#[derive(Default)]
struct EncodedShard {
    columns: HashMap<ChunkPos, EncodedColumn>,
    recent: BTreeMap<u64, ChunkPos>,
    clock: u64,
    bytes: usize,
}

impl EncodedShard {
    fn get(
        &mut self,
        source: &Arc<ChunkData>,
        revisions: (TileRevision, u64),
        light: &LightPacket,
        compression: Option<i32>,
    ) -> Option<Arc<EncodedPacket>> {
        let entry = self.columns.get_mut(&source.pos())?;
        let layers = light.chunk_layers();
        if entry.source.as_ptr() != Arc::as_ptr(source)
            || (entry.revision, entry.biome_revision) != revisions
            || entry.compression != compression
            || entry.light_len != layers.len()
            || !entry.packet.payload.ends_with(layers)
        {
            return None;
        }
        self.clock += 1;
        self.recent.remove(&entry.last_access);
        entry.last_access = self.clock;
        self.recent.insert(entry.last_access, source.pos());
        Some(entry.packet.clone())
    }

    fn insert(
        &mut self,
        source: &Arc<ChunkData>,
        (revision, biome_revision): (TileRevision, u64),
        light: &LightPacket,
        compression: Option<i32>,
        packet: Arc<EncodedPacket>,
    ) {
        let size = packet.cache_bytes();
        if size > ENCODED_BYTES / SHARDS {
            return;
        }
        let pos = source.pos();
        self.clock += 1;
        self.bytes += size;
        let entry = EncodedColumn {
            source: Arc::downgrade(source),
            revision,
            biome_revision,
            last_access: self.clock,
            light_len: light.chunk_layers().len(),
            compression,
            packet,
        };
        if let Some(old) = self.columns.insert(pos, entry) {
            self.bytes -= old.packet.cache_bytes();
            self.recent.remove(&old.last_access);
        }
        self.recent.insert(self.clock, pos);
        while self.columns.len() > ENCODED_COLUMNS / SHARDS || self.bytes > ENCODED_BYTES / SHARDS {
            let (_, pos) = self.recent.pop_first().unwrap();
            self.bytes -= self.columns.remove(&pos).unwrap().packet.cache_bytes();
        }
    }
}

impl Column {
    pub(in crate::play) fn prepare_chunk(
        &self,
        world: &World,
        bypass: bool,
        compression: Option<i32>,
    ) -> io::Result<Arc<PreparedFrame>> {
        if let ColumnPayload::Failed(error) = &self.payload {
            return Err(io::Error::new(error.kind(), error.to_string()));
        }
        if let ColumnPayload::Encoded(packet) = &self.payload {
            if let Some(frame) = &packet.frame {
                return Ok(frame.clone());
            }
            return crate::protocol::prepare_frame(compression, 46, &packet.payload)
                .map(Arc::new);
        }
        let packets = self.pending_chunk(world, bypass)?;
        PreparedFrame::chunk(compression, &packets).map(Arc::new)
    }

    pub(in crate::play) fn encoding_error(&self) -> Option<&io::Error> {
        match &self.payload {
            ColumnPayload::Failed(error) => Some(error),
            _ => None,
        }
    }

    pub(in crate::play) fn payload(
        &self,
        world: &World,
        bypass: bool,
    ) -> io::Result<Cow<'_, [u8]>> {
        match &self.payload {
            ColumnPayload::Encoded(packet) => Ok(Cow::Borrowed(&packet.payload)),
            ColumnPayload::Light(light) => Ok(Cow::Borrowed(&light.update)),
            ColumnPayload::Failed(error) => Err(io::Error::new(error.kind(), error.to_string())),
            ColumnPayload::Pending { .. } => Ok(Cow::Owned(self.pending_chunk(world, bypass)?.initial)),
        }
    }

    fn pending_chunk(&self, world: &World, bypass: bool) -> io::Result<ChunkPackets> {
        let ColumnPayload::Pending { light, chunks, index } = &self.payload else {
            return Err(invalid("expected pending terrain column"));
        };
        let registry = world.registry.as_deref()
            .ok_or_else(|| invalid("terrain registry unavailable"))?;
        let controller = world.anti_xray.as_deref()
            .ok_or_else(|| invalid("terrain Anti-Xray controller unavailable"))?;
        let anti_xray = ChunkAntiXray::from_snapshots(
            controller, world.dimension(), self.pos, chunks, bypass,
        )?;
        Ok(light.chunk_with_anti_xray(&chunks[*index], registry, anti_xray)?)
    }

    pub(in crate::play) fn stale_biomes(&self) -> bool {
        self.stamp.stale_biomes(self.pos)
    }
}

const DELTA_HISTORY: usize = 64;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) struct TileRevision {
    seq: u64,
    full: u64,
    light: u64,
}

#[derive(Default)]
struct ChunkChanges {
    revision: TileRevision,
    deltas: VecDeque<Change>,
}

impl ChunkChanges {
    fn needs_snapshot(&self, sent: TileRevision) -> bool {
        // A reader can stay caught up even as other readers fall behind.
        self.revision.full != sent.full && self.revision.seq - sent.seq > self.deltas.len() as u64
    }
}

// One bounded history per packet interior, shared by every tile viewer.
pub(super) struct TileChanges {
    center: ChunkPos,
    changes: [[Mutex<ChunkChanges>; 3]; 3],
    seq: [[AtomicU64; 3]; 3],
    light: [[AtomicU64; 3]; 3],
    active: OnceLock<Arc<AtomicUsize>>,
}

impl TileChanges {
    pub(super) fn new(center: ChunkPos) -> Self {
        Self {
            center,
            changes: Default::default(),
            seq: Default::default(),
            light: Default::default(),
            active: OnceLock::new(),
        }
    }

    pub(super) fn track_active(&self, count: Arc<AtomicUsize>) {
        // Account for the published tile until its last subscriber releases it.
        self.active.get_or_init(|| {
            count.fetch_add(1, Ordering::Relaxed);
            count
        });
    }

    fn index(&self, pos: ChunkPos) -> (usize, usize) {
        (
            (pos.z - self.center.z + 1) as usize,
            (pos.x - self.center.x + 1) as usize,
        )
    }

    fn chunk(&self, pos: ChunkPos) -> &Mutex<ChunkChanges> {
        let (z, x) = self.index(pos);
        &self.changes[z][x]
    }

    fn seq(&self, pos: ChunkPos) -> u64 {
        let (z, x) = self.index(pos);
        self.seq[z][x].load(Ordering::Acquire)
    }

    fn light(&self, pos: ChunkPos) -> u64 {
        let (z, x) = self.index(pos);
        self.light[z][x].load(Ordering::Acquire)
    }

    pub(super) fn changed(&self, change: &Change) {
        let [x, _, z] = change.pos;
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let r = i32::from(change.relight);
        for dz in (pos.z - r).max(self.center.z - 1)..=(pos.z + r).min(self.center.z + 1) {
            for dx in (pos.x - r).max(self.center.x - 1)..=(pos.x + r).min(self.center.x + 1) {
                let target = ChunkPos::new(dx, dz);
                let (z, x) = self.index(target);
                let mut chunk = self.changes[z][x].lock().unwrap();
                if change.relight {
                    chunk.revision.light += 1;
                    self.light[z][x].store(chunk.revision.light, Ordering::Release);
                }
                if target == pos {
                    chunk.revision.seq += 1;
                    if chunk.deltas.len() == DELTA_HISTORY {
                        chunk.deltas.pop_front();
                        chunk.revision.full += 1;
                    }
                    chunk.deltas.push_back(change.clone());
                    self.seq[z][x].store(chunk.revision.seq, Ordering::Release);
                }
            }
        }
    }

    pub(super) fn revision(&self, pos: ChunkPos) -> TileRevision {
        self.chunk(pos).lock().unwrap().revision
    }
}

impl Drop for TileChanges {
    fn drop(&mut self) {
        if let Some(count) = self.active.get() {
            count.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
pub(in crate::play) struct Stamp {
    // Last sent column, cancelled job or session drop releases this lease.
    tile: Option<Arc<simulation::Tile>>,
    core: Option<Weak<Snapshot>>,
    revision: TileRevision,
    biome_revision: u64,
    block_revision: u64,
    last_light_tick: Option<i64>,
}

impl Stamp {
    pub(in crate::play) fn block_revision(&self) -> u64 {
        self.block_revision
    }

    pub(in crate::play) fn retained_core(view: &View, pos: ChunkPos, block_revision: u64) -> Self {
        Self {
            core: Some(Arc::downgrade(&view.window.visible[&pos])),
            block_revision,
            biome_revision: view.biome_revision,
            ..Self::default()
        }
    }

    pub(in crate::play) fn attach_core_tile(&mut self, world: &World, load: Load, pos: ChunkPos) {
        let Some(core) = &mut self.core else { return };
        let center = load.tile(pos);
        let Some(tile) = world.cached_tile(center) else {
            return;
        };
        let holder = &tile.visible[&pos];
        let revision = tile.changes().revision(pos);
        let biome = holder.biome_revision.load(Ordering::Acquire);
        *core = Arc::downgrade(holder);
        if biome.wrapping_sub(self.biome_revision) as i64 <= 0
            && holder.read().unwrap().block_revision() == self.block_revision
        {
            self.tile = Some(tile);
            self.core = None;
            self.biome_revision = biome;
            // The foreground and tile keep separate light histories.
            self.revision = TileRevision {
                light: 0,
                ..revision
            };
        }
    }

    pub(in crate::play) fn release_outside(&mut self, load: Load) {
        if self
            .tile
            .as_ref()
            .is_some_and(|tile| !load.contains(tile.center))
        {
            self.tile = None;
        }
    }

    fn stale_biomes(&self, pos: ChunkPos) -> bool {
        self.tile.as_ref().is_none_or(|tile| {
            tile.visible[&pos].biome_revision.load(Ordering::Acquire) != self.biome_revision
        })
    }

    pub(in crate::play) fn invalidate(&mut self) {
        self.tile = None;
        self.core = None;
    }

    pub(in crate::play) fn changed(&self, pos: ChunkPos) -> bool {
        if let Some(core) = &self.core {
            return core.upgrade().is_some_and(|holder| {
                holder
                    .biome_revision
                    .load(Ordering::Acquire)
                    .wrapping_sub(self.biome_revision) as i64
                    > 0
                    || holder.read().unwrap().block_revision() != self.block_revision
            });
        }
        self.stale_biomes(pos)
            || self.tile.as_ref().is_none_or(|tile| {
                let changes = tile.changes();
                changes.seq(pos) != self.revision.seq
                    && changes
                        .chunk(pos)
                        .lock()
                        .unwrap()
                        .needs_snapshot(self.revision)
            })
    }

    /// None requests a fresh snapshot. An empty batch means the reader is current.
    pub(in crate::play) fn deltas(&mut self, pos: ChunkPos) -> Option<Vec<Change>> {
        if self.core.is_some() {
            return (!self.changed(pos)).then(Vec::new);
        }
        let tile = self.tile.as_ref()?;
        if self.stale_biomes(pos) {
            return None;
        }
        let changes = tile.changes();
        if changes.seq(pos) == self.revision.seq {
            return Some(Vec::new());
        }
        let chunk = changes.chunk(pos).lock().unwrap();
        if chunk.needs_snapshot(self.revision) {
            return None;
        }
        let unread = (chunk.revision.seq - self.revision.seq) as usize;
        let changes = chunk
            .deltas
            .iter()
            .skip(chunk.deltas.len() - unread)
            .filter(|change| change.revision.wrapping_sub(self.block_revision) as i64 > 0)
            .cloned()
            .collect();
        self.revision.seq = chunk.revision.seq;
        self.revision.full = chunk.revision.full;
        Some(changes)
    }

    pub(in crate::play) fn light_due(&self, pos: ChunkPos, tick: i64) -> Option<ChunkPos> {
        let tile = self.tile.as_ref()?;
        (self
            .last_light_tick
            .is_none_or(|last| tick.saturating_sub(last) >= 20)
            && tile.changes().light(pos) != self.revision.light)
            .then_some(tile.center)
    }

    pub(in crate::play) fn sent_light(&mut self, other: &Self, tick: i64) -> bool {
        if !self
            .tile
            .as_ref()
            .zip(other.tile.as_ref())
            .is_some_and(|(sent, result)| Arc::ptr_eq(sent, result))
            || other.revision.light <= self.revision.light
        {
            return false;
        }
        self.revision.light = other.revision.light;
        self.last_light_tick = Some(tick);
        true
    }

    pub(in crate::play) fn set_block_revision(&mut self, revision: u64) {
        self.block_revision = revision;
    }
}

/// The interactive 5x5 window shares light with the next ring of FULL
/// columns. Keep only publication identities so the ring cannot pin a
/// retired holder, including while a connection is changing worlds.
#[derive(Default)]
pub(in crate::play) struct Fringe {
    sampled: Option<(ChunkPos, i64)>,
    cells: HashMap<ChunkPos, (Weak<Snapshot>, u64)>,
}

impl Fringe {
    pub(in crate::play) fn sample(
        &mut self,
        world: &World,
        center: ChunkPos,
        tick: i64,
        force: bool,
    ) -> Vec<ChunkPos> {
        if !force && self.sampled == Some((center, tick)) {
            return Vec::new();
        }
        if self.sampled.is_none_or(|(last, _)| last != center) {
            self.cells.clear();
        }
        self.sampled = Some((center, tick));
        let mut changed = Vec::new();
        let r = i32::from(VIEW_RADIUS) + 1;
        let index = world.index.lock().unwrap();
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                let pos = ChunkPos::new(center.x + dx, center.z + dz);
                if let Some(current) = index.get(&pos).and_then(Weak::upgrade) {
                    let revision = current.light.load(Ordering::Acquire);
                    if self.cells.get(&pos).is_some_and(|(old, before)| {
                        old.as_ptr() == Arc::as_ptr(&current) && *before == revision
                    }) {
                        continue;
                    }
                    self.cells.insert(pos, (Arc::downgrade(&current), revision));
                } else if self.cells.remove(&pos).is_none() {
                    continue;
                }
                changed.push(pos);
            }
        }
        changed
    }

    pub(in crate::play) fn inputs(&self) -> impl Iterator<Item = Arc<ChunkData>> + '_ {
        self.cells.values().filter_map(|(cell, _)| {
            let published = cell.upgrade()?;
            Some(published.read().unwrap().clone())
        })
    }
}

pub(in crate::play) struct Job {
    pub center: ChunkPos,
    pub generate: bool,
    pub wanted: Arc<[ChunkPos]>,
    receiver: mpsc::Receiver<io::Result<Vec<Column>>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Job {
    #[cfg(test)]
    pub(in crate::play) fn test_channel(
        center: ChunkPos,
        wanted: Vec<ChunkPos>,
    ) -> (Self, mpsc::Sender<io::Result<Vec<Column>>>) {
        let (send, receiver) = mpsc::channel();
        (
            Self {
                center,
                generate: false,
                wanted: wanted.into(),
                receiver,
                cancelled: Arc::default(),
            },
            send,
        )
    }

    pub fn poll(&self) -> io::Result<Option<Vec<Column>>> {
        match self.receiver.try_recv() {
            Ok(result) => result.map(Some),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(io::Error::other("terrain worker stopped"))
            }
        }
    }
}

fn stored_light(chunk: &ChunkData, sections: u16, skylight: bool) -> Option<LightPacket> {
    if chunk.block_revision() != 0 {
        return None;
    }
    let layers = (0..sections + 2).map(|offset| {
        let section = chunk.section(chunk.min_section_y() - 1 + i32::from(offset));
        let block = section.and_then(|section| section.block_light_bytes());
        let sky = section
            .and_then(|section| section.sky_light_bytes())
            .filter(|_| skylight);
        (sky, block)
    });
    // Vanilla's lit flag and the current Starlight marker both allow
    // sparse layers. Older or unmarked chunks need all their arrays.
    if !chunk.is_lit()
        && !layers
            .clone()
            .all(|(sky, block)| block.is_some() && (!skylight || sky.is_some()))
    {
        return None;
    }
    Some(LightPacket::from_layers(chunk.pos(), layers))
}

fn ready_lights(
    save: &Save,
    tile: &simulation::Tile,
    wanted: &[ChunkPos],
    chunks: &[Arc<ChunkData>],
    dim: crate::level::BuiltinDimension,
) -> Vec<Option<LightPacket>> {
    let inputs: HashMap<_, _> = chunks.iter().map(|chunk| (chunk.pos(), chunk)).collect();
    wanted
        .iter()
        .map(|&pos| reusable_light(pos, &inputs, &tile.visible, dim, save, |_| false))
        .collect()
}

fn reusable_light(
    pos: ChunkPos,
    inputs: &HashMap<ChunkPos, &Arc<ChunkData>>,
    holders: &HashMap<ChunkPos, Published>,
    dim: crate::level::BuiltinDimension,
    save: &Save,
    unloaded: impl Fn(ChunkPos) -> bool,
) -> Option<LightPacket> {
    let source = inputs.get(&pos)?;
    let cached = holders
        .get(&pos)?
        .light_data
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|light| light.packet(pos, inputs));
    cached.or_else(|| {
        if save.saved_light_invalidated(pos) {
            return None;
        }
        // An optical edit in any adjacent live column invalidates stored
        // layers, which include incoming light from the whole halo.
        let pristine = (-1..=1).all(|dz| {
            (-1..=1).all(|dx| {
                let p = ChunkPos::new(pos.x + dx, pos.z + dz);
                match (holders.get(&p), inputs.get(&p)) {
                    (Some(holder), Some(input)) => {
                        holder.light.load(Ordering::Acquire) == 0 && input.block_revision() == 0
                    }
                    (None, None) => unloaded(p),
                    _ => false,
                }
            })
        });
        pristine
            .then(|| stored_light(source, dim.sections(), dim.skylight()))
            .flatten()
    })
}

impl World {
    pub(in crate::play) fn reusable_view_lights(
        &self,
        chunks: &[Arc<ChunkData>],
        inputs: &[Arc<ChunkData>],
    ) -> HashMap<ChunkPos, LightPacket> {
        let inputs: HashMap<_, _> = inputs.iter().map(|chunk| (chunk.pos(), chunk)).collect();
        let holders = {
            let index = self.index.lock().unwrap();
            inputs
                .keys()
                .filter_map(|&p| Some((p, index.get(&p)?.upgrade()?)))
                .collect()
        };
        chunks
            .iter()
            .filter_map(|chunk| {
                let pos = chunk.pos();
                // A missing fringe snapshot is safe only if neither the live
                // index nor a pending save has a publication for this column.
                let packet =
                    reusable_light(pos, &inputs, &holders, self.dimension(), &self.save, |p| {
                        self.current_column(p).is_none()
                    })?;
                Some((pos, packet))
            })
            .collect()
    }

    #[cfg(test)]
    pub(in crate::play) fn request_terrain(
        self: &Arc<Self>,
        center: ChunkPos,
        wanted: Vec<ChunkPos>,
        generate: bool,
    ) -> io::Result<Option<Job>> {
        self.request_stream_terrain(center, wanted, generate, None)
    }

    pub(in crate::play) fn request_stream_terrain(
        self: &Arc<Self>,
        center: ChunkPos,
        wanted: Vec<ChunkPos>,
        generate: bool,
        compression: Option<i32>,
    ) -> io::Result<Option<Job>> {
        self.queue_terrain(center, wanted, generate, false, compression)
    }

    pub(in crate::play) fn request_outer_light(
        self: &Arc<Self>,
        center: ChunkPos,
        wanted: Vec<ChunkPos>,
    ) -> io::Result<Option<Job>> {
        self.queue_terrain(center, wanted, false, true, None)
    }

    fn queue_terrain(
        self: &Arc<Self>,
        center: ChunkPos,
        wanted: Vec<ChunkPos>,
        generate: bool,
        light_only: bool,
        compression: Option<i32>,
    ) -> io::Result<Option<Job>> {
        if wanted.len() > 9
            || wanted
                .iter()
                .any(|p| p.x.abs_diff(center.x) > 1 || p.z.abs_diff(center.z) > 1)
        {
            return Err(invalid("terrain request outside the lighting halo"));
        }
        let mut slot = self.stream_worker.lock().unwrap();
        if self.streaming_closed.load(Ordering::Acquire) {
            return Ok(None);
        }
        if slot.is_none() {
            *slot = Some(Worker::start(Arc::downgrade(self))?);
        }
        let pool = slot.as_mut().unwrap();
        let tile = tile_lock(&mut pool.tiles, center);
        let (reply, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let wanted: Arc<[_]> = wanted.into();
        let request = Request {
            center,
            wanted: wanted.clone(),
            tile,
            generate,
            light_only,
            compression,
            reply,
            cancelled: cancelled.clone(),
        };
        match pool.try_send(Work::Terrain(request)) {
            Ok(()) => Ok(Some(Job {
                center,
                generate,
                wanted,
                receiver,
                cancelled,
            })),
            Err(mpsc::TrySendError::Full(_)) => Ok(None),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                Err(io::Error::other("terrain queue closed"))
            }
        }
    }

    pub(super) fn queue_plugin_chunk(
        self: &Arc<Self>,
        work: impl FnOnce(Option<&World>) + Send + 'static,
    ) -> io::Result<()> {
        self.mount
            .while_active(|| {
                let mut slot = self.stream_worker.lock().unwrap();
                if self.streaming_closed.load(Ordering::Acquire) {
                    return Err(io::Error::other("terrain worker is closed"));
                }
                if slot.is_none() {
                    *slot = Some(Worker::start(Arc::downgrade(self))?);
                }
                slot.as_ref()
                    .unwrap()
                    .try_send(Work::Plugin(Box::new(work)))
                    .map_err(|error| io::Error::other(error.to_string()))
            })
            .unwrap_or_else(|| Err(io::Error::other("world is unloading")))
    }

    pub(in crate::play) fn stop_streaming(&self) -> io::Result<()> {
        self.streaming_closed.store(true, Ordering::Release);
        let pool = self.stream_worker.lock().unwrap().take();
        pool.map_or(Ok(()), Worker::stop)
    }

    fn current_column(&self, pos: ChunkPos) -> Option<Published> {
        let visible = self.index.lock().unwrap().get(&pos).and_then(Weak::upgrade);
        visible.or_else(|| self.dirty.pending(pos))
    }

    /// A passive location check takes only an immutable snapshot, never a ticket.
    pub(in crate::play) fn resident_column(&self, pos: ChunkPos) -> Option<Arc<ChunkData>> {
        let publication = self.current_column(pos)?;
        Some(publication.read().unwrap().clone())
    }

    // RegionizedPlayerChunkLoader processes each selected FULL column
    // before its first packet, including columns outside ticking range.
    // The tile keeps the complete one-chunk halo on its owner throughout.
    fn before_send(
        &self,
        request: &Request,
        tile: &simulation::Tile,
        stopped: &Arc<AtomicBool>,
    ) -> io::Result<bool> {
        if self.fluid_post_processing.is_none()
            || self.liquid.get().is_none()
            || self.ground.get().is_none()
            || !request.wanted.iter().any(|p| {
                tile.visible[p]
                    .read()
                    .unwrap()
                    .fluid_post_positions()
                    .is_some()
            })
        {
            return Ok(true);
        }
        let flow = self.liquid.clone();
        let ground = self.ground.clone();
        let wanted = request.wanted.clone();
        let cancelled = request.cancelled.clone();
        let stopped = stopped.clone();
        let result = self.dispatch(request.center, RequestMode::FullTile, move |chunks| {
            if cancelled.load(Ordering::Acquire) || stopped.load(Ordering::Acquire) {
                return Ok(());
            }
            flow.get()
                .unwrap()
                .finish_posts(chunks, ground.get().unwrap(), wanted.iter().copied())
        })?;
        match result {
            // Leave the send queue intact if a staged write still owns the
            // target or a neighbor. Retry after the writer has published.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
            result => result.map(|()| true),
        }
    }

    // Existing streaming fixtures own a synchronized cache.
    #[cfg(test)]
    fn prepare_terrain(
        &self,
        request: &Request,
        stopped: &Arc<AtomicBool>,
        encoded: &Mutex<EncodedCache>,
    ) -> io::Result<Vec<Column>> {
        let terrain = self.prepare_terrain_columns(request, stopped)?;
        self.encode_terrain(request, terrain, &encoded.lock().unwrap(), || {
            request.cancelled.load(Ordering::Acquire) || stopped.load(Ordering::Acquire)
        })
    }

    fn prepare_terrain_columns(
        &self,
        request: &Request,
        stopped: &Arc<AtomicBool>,
    ) -> io::Result<Option<PreparedTerrain<'_>>> {
        let registry = self
            .registry
            .as_deref()
            .ok_or_else(|| invalid("terrain registry unavailable"))?;
        let cancelled =
            || request.cancelled.load(Ordering::Acquire) || stopped.load(Ordering::Acquire);
        let tile = if request.generate && !self.staged_loading() {
            self.full_tile(request.center, true, None, cancelled)?
        } else {
            // A mounted level's load worker already owns admission and
            // generation. A send request cannot bypass those allowances.
            self.cached_tile(request.center)
        };
        let Some(tile) = tile else {
            return Ok(None);
        };
        if cancelled() || !self.before_send(request, &tile, stopped)? || cancelled() {
            return Ok(None);
        }
        // Capture revisions before reading the publications. A concurrent
        // block edit dirties this packet even if it only affects lighting
        // through an adjacent chunk or changes sign text in place.
        let revisions: Vec<_> = request
            .wanted
            .iter()
            .map(|&pos| {
                (
                    tile.changes().revision(pos),
                    tile.visible[&pos].biome_revision.load(Ordering::Acquire),
                )
            })
            .collect();
        let mut chunks: Vec<_> = grid(request.center)
            .map(|pos| tile.visible[&pos].read().unwrap().clone())
            .collect();
        let dim = self.dimension();
        let mut packets_light = ready_lights(&self.save, &tile, &request.wanted, &chunks, dim);
        if packets_light.iter().any(Option::is_none) {
            #[cfg(test)]
            LIGHT_COMPUTATIONS.set(LIGHT_COMPUTATIONS.get() + 1);
            let lights = crate::lighting::compute(
                chunks.iter().map(AsRef::as_ref),
                registry,
                dim.sections(),
                dim.skylight(),
            )?;
            if cancelled() {
                return Ok(None);
            }
            let missing = lights.iter().filter(|light| {
                // Existing Java terrain may use sparse light arrays or a
                // different light version. Cache packet light on the holder
                // without rewriting those Anvil records during streaming.
                let pos = light.pos();
                request
                    .wanted
                    .iter()
                    .zip(&packets_light)
                    .any(|(&wanted, packet)| wanted == pos && packet.is_none())
                    && (!self.in_place_java() || tile.visible[&pos].generated)
            });
            if let Err(error) = self.persist_stream_light(request.center, &mut chunks, missing) {
                // Persisting newly computed light is an optimization; a transient
                // owner split or timeout must not drop already-computed outer chunks.
                crate::util_runtime::eventlog::log_warn(&format!(
                    "Deferring outer light persistence at ({}, {}): {error}",
                    request.center.x, request.center.z
                ));
            }
            self.publish_light(chunks.iter(), &lights);
            for (&pos, packet) in request.wanted.iter().zip(&mut packets_light) {
                if packet.is_none() {
                    let light = lights
                        .iter()
                        .find(|light| light.pos() == pos)
                        .ok_or_else(|| invalid("terrain light not prepared"))?;
                    *packet = Some(LightPacket::new(light));
                }
            }
        }
        if cancelled() {
            return Ok(None);
        }
        Ok(Some(PreparedTerrain {
            registry,
            tile,
            chunks,
            revisions,
            packets_light,
        }))
    }

    fn encode_terrain(
        &self,
        request: &Request,
        terrain: Option<PreparedTerrain<'_>>,
        encoded: &EncodedCache,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Vec<Column>> {
        let Some(PreparedTerrain {
            registry,
            tile,
            chunks,
            revisions,
            packets_light,
        }) = terrain
        else {
            return Ok(Vec::new());
        };
        let snapshots = self
            .anti_xray
            .as_ref()
            .map(|_| Arc::<[_]>::from(chunks.as_slice()));
        let mut packets = Vec::with_capacity(request.wanted.len());
        for ((pos, (revision, biome_revision)), light) in
            request.wanted.iter().zip(revisions).zip(packets_light)
        {
            if cancelled() {
                return Ok(Vec::new());
            }
            let i = chunks
                .iter()
                .position(|c| c.pos() == *pos)
                .ok_or_else(|| invalid("terrain column not prepared"))?;
            let light = light.unwrap();
            packets.push(Column {
                pos: *pos,
                stamp: Stamp {
                    tile: Some(tile.clone()),
                    core: None,
                    revision,
                    biome_revision,
                    block_revision: chunks[i].block_revision(),
                    last_light_tick: None,
                },
                payload: if request.light_only {
                    ColumnPayload::Light(light)
                } else if let Some(chunks) = &snapshots {
                    ColumnPayload::Pending {
                        light,
                        chunks: chunks.clone(),
                        index: i,
                    }
                } else {
                    encoded.encode(
                        &chunks[i],
                        (revision, biome_revision),
                        &light,
                        request.compression,
                        || {
                            let packets = light.chunk_with_anti_xray(
                                &chunks[i], registry, registry.anti_xray(&chunks[i]),
                            )?;
                            let frame = (request.compression.is_some() || !packets.updates.is_empty())
                                .then(|| PreparedFrame::chunk(request.compression, &packets).map(Arc::new))
                                .transpose()?;
                            Ok(EncodedPacket { payload: packets.initial, frame })
                        },
                    )
                },
            });
        }
        Ok(packets)
    }
}

#[cfg(test)]
thread_local! {
    static LIGHT_COMPUTATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in crate::play) use tests::{outer_stamp, test_column};

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn stored_light_accepts_sparse_vanilla_and_complete_older_starlight() {
        use crate::nbt::Tag;

        let pos = ChunkPos::new(0, 0);
        let mut chunk = ChunkData::new_flat(pos, 0, 1, &[], "minecraft:plains").unwrap();
        chunk
            .set_section_light(0, None, Some(vec![0xff; 2048]))
            .unwrap();
        let mut vanilla = chunk.to_nbt();
        vanilla.insert("isLightOn", Tag::Byte(1));
        let vanilla = ChunkData::from_nbt(vanilla).unwrap();
        assert!(stored_light(&vanilla, 1, true).is_some());

        let older_starlight = |chunk: &ChunkData| {
            let mut nbt = chunk.to_nbt();
            nbt.insert("starlight.light_version", Tag::Int(10));
            ChunkData::from_nbt(nbt).unwrap()
        };
        assert!(stored_light(&older_starlight(&chunk), 1, true).is_none());
        for y in -1..=1 {
            chunk
                .set_section_light(y, Some(vec![0; 2048]), Some(vec![0xff; 2048]))
                .unwrap();
        }
        assert!(stored_light(&older_starlight(&chunk), 1, true).is_some());
    }

    fn terrain_request(center: ChunkPos, tile: Arc<Mutex<()>>) -> (Job, Request) {
        let (job, reply) = Job::test_channel(center, vec![center]);
        let request = Request {
            center,
            wanted: job.wanted.clone(),
            tile,
            generate: true,
            light_only: false,
            compression: None,
            reply,
            cancelled: job.cancelled.clone(),
        };
        (job, request)
    }

    #[test]
    fn cancelled_work_is_discarded_before_tile_lock_and_preparation() {
        let center = ChunkPos::new(10, 10);
        let queue = WorkQueue::default();
        let tile = Arc::new(Mutex::new(()));
        let _held = tile.lock().unwrap();
        let (job, request) = terrain_request(center, tile.clone());
        queue.try_send(Work::Terrain(request)).unwrap();
        queue.try_send(Work::Plugin(Box::new(|_| {}))).unwrap();
        drop(job);

        // The worker must receive the next live item without touching the
        // held tile or passing the cancelled request to terrain preparation.
        assert!(matches!(queue.recv(), Some(Work::Plugin(_))));
        assert_eq!(queue.len(), 0);
        assert_eq!(Arc::strong_count(&tile), 1);
        assert_eq!(queue.metrics.cancelled_tiles.load(Ordering::Relaxed), 1);
        assert_eq!(queue.metrics.active_workers.load(Ordering::Relaxed), 0);
        assert_eq!(queue.metrics.completed_tiles.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn checkpoint_retry_preserves_the_job_and_counts_one_delivery() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
        world.registry = Some(Arc::new(crate::registry::terrain_registry(&[])));
        let center = ChunkPos::new(10, 10);
        let dim = world.dimension();
        let chunks = grid(center)
            .map(|pos| {
                ChunkData::new_flat(
                    pos,
                    dim.min_section(),
                    dim.sections(),
                    &[],
                    "minecraft:plains",
                )
                .map_err(io::Error::other)
            })
            .collect::<io::Result<Vec<_>>>()?;
        world.save.write_group(&chunks.iter().collect::<Vec<_>>())?;

        let queue = WorkQueue::default();
        let stopped = Arc::default();
        let encoded = EncodedCache::default();
        let (job, request) = terrain_request(center, Arc::default());
        let writer = world.files[stripe(center)].lock().unwrap();
        queue.process_tile(&world, request, &stopped, &encoded);
        assert!(job.poll()?.is_none());
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.metrics.active_workers.load(Ordering::Relaxed), 0);
        assert_eq!(queue.metrics.completed_tiles.load(Ordering::Relaxed), 0);
        drop(writer);

        let Some(Work::Terrain(retry)) = queue.recv() else {
            panic!("missing checkpoint retry");
        };
        queue.process_tile(&world, retry, &stopped, &encoded);
        let columns = job.poll()?.expect("missing tile delivery");
        assert_eq!(columns.len(), 1);
        assert_eq!(columns[0].pos, center);
        assert!(columns[0].encoding_error().is_none());
        assert_eq!(queue.metrics.active_workers.load(Ordering::Relaxed), 0);
        assert_eq!(queue.metrics.completed_tiles.load(Ordering::Relaxed), 1);
        assert_eq!(queue.metrics.cancelled_tiles.load(Ordering::Relaxed), 0);
        drop(columns);
        executor.shutdown().unwrap();
        Ok(())
    }

    type TestColumn = (Arc<ChunkData>, LightPacket, Arc<EncodedPacket>);

    #[test]
    fn current_stamp_and_light_checks_skip_the_change_lock() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let center = ChunkPos::new(0, 0);
        let tile = world.full_tile(center, true, None, || false)?.unwrap();
        let changes = tile.changes();
        let neighbor = ChunkPos::new(1, 0);
        changes.changed(&Change {
            revision: 1,
            pos: [16, 64, 0],
            state: BlockState::new("minecraft:stone"),
            fizz: false,
            relight: true,
            sign: None,
            banner: None,
            entity_tag: None,
        });
        assert_eq!(changes.seq(neighbor), changes.revision(neighbor).seq);
        assert_eq!(changes.seq(neighbor), 1);
        assert_eq!(changes.seq(center), 0);
        assert_eq!(changes.light(center), 1);

        thread::scope(|scope| {
            let locked = changes.chunk(center).lock().unwrap();
            let (done, result) = mpsc::channel();
            let mut stamp = Stamp {
                tile: Some(tile.clone()),
                ..Stamp::default()
            };
            scope.spawn(move || {
                let unchanged = !stamp.changed(center);
                let empty = stamp.deltas(center).is_some_and(|batch| batch.is_empty());
                let light_due = stamp.light_due(center, 20);
                done.send((unchanged, empty, light_due)).unwrap();
            });
            let result = result.recv_timeout(Duration::from_secs(2));
            drop(locked);
            assert_eq!(result.unwrap(), (true, true, Some(center)));
        });
        drop(tile);
        executor.shutdown().unwrap();
        Ok(())
    }

    fn cache_column(x: i32, bytes: usize) -> TestColumn {
        let pos = ChunkPos::new(x, 0);
        let source = Arc::new(ChunkData::new_flat(pos, 0, 1, &[], "minecraft:plains").unwrap());
        let light = LightPacket::from_layers(pos, [(None, None); 3].into_iter());
        let mut payload = vec![0; bytes];
        payload.extend_from_slice(light.chunk_layers());
        let packet = Arc::new(EncodedPacket {
            payload: payload.into_boxed_slice().into_vec(),
            frame: None,
        });
        (source, light, packet)
    }

    #[test]
    fn encoded_cache_shards_keep_independent_lru_and_byte_budgets() {
        let cache = EncodedCache::default();
        let revisions = (TileRevision::default(), 0);
        let insert = |(source, light, packet): &TestColumn| {
            cache
                .shard(source.pos())
                .insert(source, revisions, light, None, Arc::clone(packet));
        };
        let hit = |(source, light, packet): &TestColumn| {
            cache
                .shard(source.pos())
                .get(source, revisions, light, None)
                .is_some_and(|found| Arc::ptr_eq(&found, packet))
        };
        let columns: Vec<_> = (0..SHARDS).map(|x| cache_column(x as i32, 0)).collect();
        for column in &columns {
            insert(column);
        }
        assert!(
            cache
                .shards
                .iter()
                .all(|shard| shard.lock().unwrap().columns.len() == 1)
        );
        for column in &columns {
            assert!(hit(column));
        }

        let collision = |i: usize| cache_column((i * SHARDS) as i32, 0);
        let oldest = collision(1);
        insert(&oldest);
        for i in 2..ENCODED_COLUMNS / SHARDS {
            insert(&collision(i));
        }
        assert!(hit(&columns[0])); // Refresh the original entry.
        insert(&collision(ENCODED_COLUMNS / SHARDS));
        assert!(!hit(&oldest));
        assert!(columns.iter().all(hit));

        let bytes = ENCODED_BYTES / SHARDS / 2;
        let first = cache_column(SHARDS as i32, bytes);
        let second = cache_column(2 * SHARDS as i32, bytes);
        insert(&first);
        insert(&second);
        assert!(!hit(&first));
        assert!(hit(&second));
        assert!(columns[1..].iter().all(hit));
        assert!(
            cache
                .shards
                .iter()
                .all(|shard| shard.lock().unwrap().bytes <= ENCODED_BYTES / SHARDS)
        );
    }

    #[test]
    fn tile_pruning_removes_dead_keys_and_preserves_live_locks() {
        let mut tiles = HashMap::new();
        let live_pos = ChunkPos::new(-1, 0);
        let live = tile_lock(&mut tiles, live_pos);
        for x in 0..(TILE_PRUNE_THRESHOLD - 1) as i32 {
            drop(tile_lock(&mut tiles, ChunkPos::new(x, 0)));
        }
        assert_eq!(tiles.len(), TILE_PRUNE_THRESHOLD);
        let new_pos = ChunkPos::new(0, 1);
        let new = tile_lock(&mut tiles, new_pos);
        assert_eq!(tiles.len(), 2);
        assert!(Arc::ptr_eq(&live, &tile_lock(&mut tiles, live_pos)));
        assert!(Arc::ptr_eq(&new, &tile_lock(&mut tiles, new_pos)));
    }
}
