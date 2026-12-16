//! Off-owner terrain for the outer part of a viewer's send distance.
//! One bounded queue per level avoids tying up a region or creating a
//! generation pool per login. The foreground view owns interactive chunks.
use super::*;
use crate::chunk_wire::{ChunkAntiXray, LightPacket};
use std::borrow::Cow;
use std::sync::atomic::AtomicU64;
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
    pub sent: Option<&'a HashMap<ChunkPos, Stamp>>,
}

impl From<ChunkPos> for TrackingView<'_> {
    fn from(center: ChunkPos) -> Self {
        Self {
            center,
            radius: i32::from(VIEW_RADIUS),
            sent: None,
        }
    }
}

impl TrackingView<'_> {
    pub fn visible(self, pos: ChunkPos) -> bool {
        self.radius > 0 && super::visible(self.center, pos)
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

pub(super) fn terrain_workers() -> usize {
    static WORKERS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *WORKERS
        .get_or_init(|| thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 8)))
}

pub(super) fn terrain_batch_size() -> usize {
    terrain_workers() * 2
}

pub(super) struct Worker {
    input: mpsc::SyncSender<Work>,
    joins: Vec<JoinHandle<()>>,
    stopped: Arc<AtomicBool>,
    tiles: HashMap<ChunkPos, Weak<Mutex<()>>>,
}

impl Worker {
    fn start(level: Weak<World>) -> io::Result<Self> {
        let count = terrain_workers();
        let (input, queue) = mpsc::sync_channel::<Work>(256);
        let queue = Arc::new(Mutex::new(queue));
        let mut pool = Self {
            input,
            joins: Vec::with_capacity(count),
            stopped: Arc::new(AtomicBool::new(false)),
            tiles: HashMap::new(),
        };
        for i in 0..count {
            let (level, queue, stopped) = (level.clone(), queue.clone(), pool.stopped.clone());
            match thread::Builder::new()
                .name(format!("terrain-stream-{i}"))
                .spawn(move || {
                    loop {
                        // Release the receiver before preparing a tile.
                        let request = queue.lock().unwrap().recv();
                        let Ok(work) = request else { break };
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
                        let cancelled = || {
                            request.cancelled.load(Ordering::Acquire)
                                || stopped.load(Ordering::Acquire)
                        };
                        if cancelled() {
                            continue;
                        }
                        let Some(world) = level.upgrade() else { break };
                        // Viewers can request different subsets of the same tile.
                        // Serialize those requests while allowing other tiles to run.
                        let _tile = request.tile.lock().unwrap();
                        if !cancelled() {
                            let result = world.prepare_terrain(&request, &stopped);
                            let _ = request.reply.send(result);
                        }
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

    fn stop(self) -> io::Result<()> {
        self.stopped.store(true, Ordering::Release);
        drop(self.input);
        let mut result = Ok(());
        for join in self.joins {
            if join.join().is_err() {
                result = Err(io::Error::other("terrain worker failed"));
            }
        }
        result
    }
}

struct Request {
    center: ChunkPos,
    wanted: Arc<[ChunkPos]>,
    tile: Arc<Mutex<()>>,
    generate: bool,
    reply: mpsc::Sender<io::Result<Vec<Column>>>,
    cancelled: Arc<AtomicBool>,
}

pub(in crate::play) struct Column {
    pub pos: ChunkPos,
    payload: ColumnPayload,
    pub stamp: Stamp,
    biome_revision: u64,
}

enum ColumnPayload {
    Encoded(Vec<u8>),
    // The connection checks the current permission when it drains this batch.
    Pending {
        light: LightPacket,
        chunks: Arc<[Arc<ChunkData>]>,
        index: usize,
    },
}

impl Column {
    pub(in crate::play) fn payload(
        &self,
        world: &World,
        bypass: bool,
    ) -> io::Result<Cow<'_, [u8]>> {
        match &self.payload {
            ColumnPayload::Encoded(payload) => Ok(Cow::Borrowed(payload)),
            ColumnPayload::Pending {
                light,
                chunks,
                index,
            } => {
                let registry = world
                    .registry
                    .as_deref()
                    .ok_or_else(|| invalid("terrain registry unavailable"))?;
                let controller = world
                    .anti_xray
                    .as_deref()
                    .ok_or_else(|| invalid("terrain Anti-Xray controller unavailable"))?;
                let anti_xray = ChunkAntiXray::from_snapshots(
                    controller,
                    world.dimension(),
                    self.pos,
                    chunks,
                    bypass,
                )?;
                Ok(Cow::Owned(light.chunk_with_anti_xray(
                    &chunks[*index],
                    registry,
                    anti_xray,
                )?))
            }
        }
    }

    pub(in crate::play) fn stale_biomes(&self) -> bool {
        self.stamp.tile.as_ref().is_none_or(|tile| {
            tile.visible[&self.pos]
                .biome_revision
                .load(Ordering::Acquire)
                != self.biome_revision
        })
    }
}

// A block's light can reach the next column but cannot cross all sixteen
// blocks of the halo. Track the nine packet interiors once for all viewers
// without creating more per-player message queues or scanning idle chunks.
pub(super) struct TileChanges {
    center: ChunkPos,
    changes: [[AtomicU64; 3]; 3],
}

impl TileChanges {
    pub(super) fn new(center: ChunkPos) -> Self {
        Self {
            center,
            changes: Default::default(),
        }
    }

    pub(super) fn changed(&self, [x, _, z]: [i32; 3], relight: bool) {
        let x = (x >> 4) - self.center.x;
        let z = (z >> 4) - self.center.z;
        let r = i32::from(relight);
        for dz in (z - r).max(-1)..=(z + r).min(1) {
            for dx in (x - r).max(-1)..=(x + r).min(1) {
                self.changes[(dz + 1) as usize][(dx + 1) as usize].fetch_add(1, Ordering::Release);
            }
        }
    }

    pub(super) fn revision(&self, pos: ChunkPos) -> u64 {
        self.changes[(pos.z - self.center.z + 1) as usize][(pos.x - self.center.x + 1) as usize]
            .load(Ordering::Acquire)
    }
}

#[derive(Default)]
pub(in crate::play) struct Stamp {
    // Last sent column, cancelled job or session drop releases this lease.
    tile: Option<Arc<simulation::Tile>>,
    revision: u64,
}

impl Stamp {
    pub(in crate::play) fn release_outside(&mut self, load: Load) {
        if self
            .tile
            .as_ref()
            .is_some_and(|tile| !load.contains(tile.center))
        {
            self.tile = None;
        }
    }

    pub(in crate::play) fn changed(&self, pos: ChunkPos) -> bool {
        // A column leaving the interactive window initially has no lease.
        self.tile
            .as_ref()
            .is_none_or(|tile| tile.revision(pos) != self.revision)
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

impl World {
    pub(in crate::play) fn request_terrain(
        self: &Arc<Self>,
        center: ChunkPos,
        wanted: Vec<ChunkPos>,
        generate: bool,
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
        pool.tiles.retain(|_, tile| tile.strong_count() != 0);
        let entry = pool.tiles.entry(center).or_default();
        let tile = entry.upgrade().unwrap_or_else(|| {
            let tile = Arc::new(Mutex::new(()));
            *entry = Arc::downgrade(&tile);
            tile
        });
        let (reply, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let wanted: Arc<[_]> = wanted.into();
        let request = Request {
            center,
            wanted: wanted.clone(),
            tile,
            generate,
            reply,
            cancelled: cancelled.clone(),
        };
        match pool.input.try_send(Work::Terrain(request)) {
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
                    .input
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

    fn prepare_terrain(
        &self,
        request: &Request,
        stopped: &Arc<AtomicBool>,
    ) -> io::Result<Vec<Column>> {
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
            return Ok(Vec::new());
        };
        if cancelled() || !self.before_send(request, &tile, stopped)? || cancelled() {
            return Ok(Vec::new());
        }
        // Capture revisions before reading the publications. A concurrent
        // block edit dirties this packet even if it only affects lighting
        // through an adjacent chunk or changes sign text in place.
        let revisions: Vec<_> = request
            .wanted
            .iter()
            .map(|&pos| {
                (
                    tile.revision(pos),
                    tile.visible[&pos].biome_revision.load(Ordering::Acquire),
                )
            })
            .collect();
        let chunks: Vec<_> = grid(request.center)
            .map(|pos| tile.visible[&pos].read().unwrap().clone())
            .collect();
        let dim = self.dimension();
        let lights = crate::lighting::compute(
            chunks.iter().map(AsRef::as_ref),
            registry,
            dim.sections(),
            dim.skylight(),
        )?;
        if cancelled() {
            return Ok(Vec::new());
        }
        self.publish_light(chunks.iter(), &lights);
        let snapshots = self
            .anti_xray
            .as_ref()
            .map(|_| Arc::<[_]>::from(chunks.as_slice()));
        let mut packets = Vec::with_capacity(request.wanted.len());
        for (pos, (revision, biome_revision)) in request.wanted.iter().zip(revisions) {
            let i = chunks
                .iter()
                .position(|c| c.pos() == *pos)
                .ok_or_else(|| invalid("terrain column not prepared"))?;
            let light = LightPacket::new(&lights[i]);
            packets.push(Column {
                pos: *pos,
                biome_revision,
                stamp: Stamp {
                    tile: Some(tile.clone()),
                    revision,
                },
                payload: if let Some(chunks) = &snapshots {
                    ColumnPayload::Pending {
                        light,
                        chunks: chunks.clone(),
                        index: i,
                    }
                } else {
                    ColumnPayload::Encoded(light.chunk(&chunks[i], registry)?)
                },
            });
        }
        Ok(packets)
    }
}

#[cfg(test)]
mod tests;
