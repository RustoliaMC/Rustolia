//! Additional player ticking beyond the synchronous movement window.
//! A single worker per mounted world builds the union of requested areas.
//! Only the owning region installs columns. FULL borders do not tick entities.
use super::*;
use crate::ticket::FULL_CHUNK_LEVEL;
use std::collections::HashSet;
use std::thread::{self, JoinHandle};

#[derive(Default)]
pub(super) struct Loader {
    level: std::sync::OnceLock<Weak<World>>,
    tiles: Mutex<HashMap<ChunkPos, Weak<Tile>>>,
    worker: Mutex<Option<Worker>>,
}

struct Worker {
    shared: Arc<Shared>,
    wake: mpsc::SyncSender<()>,
    join: JoinHandle<()>,
}

struct Shared {
    ticket: u32,
    live: Arc<TickWorld>,
    desired: Mutex<Desired>,
    stopped: AtomicBool,
}

#[derive(Default)]
struct Desired {
    views: HashMap<u32, (Area, Arc<streaming::Budget>)>,
    ticking: HashSet<ChunkPos>,
    covered: HashMap<ChunkPos, Coverage>,
}

// A shift of the clipped edge can replace a tile before its successor
// subscribes. Keep the exact 5x5 neighborhoods named by active tickets
// across that handoff, independent of the packet subscribers. At most 25
// distinct ticking columns overlap any one publication.
struct Coverage {
    publication: Published,
    count: u8,
}

impl Drop for Coverage {
    fn drop(&mut self) {
        self.publication.simulating.store(false, Ordering::Release);
    }
}

pub(super) struct Lease {
    shared: Arc<Shared>,
    wake: mpsc::SyncSender<()>,
    key: u32,
    pub(super) center: ChunkPos,
    pub(super) radius: u8,
    pub(super) load: u8,
    pub(super) generate: bool,
}

#[derive(Clone, Copy)]
struct Area {
    center: ChunkPos,
    radius: u8,
    load: u8,
    generate: bool,
}

impl Area {
    fn bounds(self) -> streaming::Load {
        streaming::Load {
            center: self.center,
            radius: self.load,
        }
    }

    fn distance(self, pos: ChunkPos) -> u32 {
        self.center
            .x
            .abs_diff(pos.x)
            .max(self.center.z.abs_diff(pos.z))
    }

    fn wants(self, pos: ChunkPos) -> bool {
        // Retain prepared inner cells too. When the next player window
        // moves one column, its outgoing edge stays hot without waiting
        // for this worker to finish any concurrent terrain generation.
        self.distance(pos) <= u32::from(self.radius)
    }

    // Moonrise's load distance is the API view plus one. Load another
    // column around it for the neighbor check, supplied by the tile halo.
    fn tiles(self) -> impl Iterator<Item = ChunkPos> {
        let extent = i32::from(self.load) + 1;
        let bounds = move |c: i32| (c - extent).div_euclid(3)..=(c + extent).div_euclid(3);
        bounds(self.center.z).flat_map(move |z| {
            bounds(self.center.x)
                .map(move |x| self.bounds().tile(ChunkPos::new(3 * x + 1, 3 * z + 1)))
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        // Revoke promotions immediately, even during slow generation. Only
        // withdraw the last covering request, preserving overlapping players.
        let mut desired = self.shared.desired.lock().unwrap();
        let Desired {
            views,
            ticking,
            covered,
        } = &mut *desired;
        let Some((old, budget)) = views.remove(&self.key) else {
            return;
        };
        // The normal case is a one-column move. Compare first with this
        // login's successor and touch only the vacated strip, even when
        // the level has many distant regions.
        let successor = views
            .values()
            .find_map(|(area, other)| Arc::ptr_eq(&budget, other).then_some(*area));
        let radius = i32::from(old.radius);
        let mut obsolete = Vec::new();
        for z in old.center.z - radius..=old.center.z + radius {
            for x in old.center.x - radius..=old.center.x + radius {
                let pos = ChunkPos::new(x, z);
                if successor.is_some_and(|s| s.wants(pos)) || !ticking.contains(&pos) {
                    continue;
                }
                if !views.values().any(|(area, _)| area.wants(pos)) {
                    ticking.remove(&pos);
                    obsolete.push((pos, ENTITY_TICKING_LEVEL));
                }
            }
        }
        if !obsolete.is_empty() {
            let _ = self
                .shared
                .live
                .column_tickets(self.shared.ticket, &obsolete, false);
            for (pos, _) in obsolete {
                for neighbor in grid(pos) {
                    let coverage = covered.get_mut(&neighbor).unwrap();
                    coverage.count -= 1;
                    if coverage.count == 0 {
                        covered.remove(&neighbor);
                    }
                }
            }
        }
        drop(desired);
        let _ = self.wake.try_send(());
    }
}

impl World {
    pub(in crate::play) fn bind_simulation(self: &Arc<Self>) {
        let _ = self.simulation_loader.level.set(Arc::downgrade(self));
    }

    pub(in crate::play) fn staged_loading(&self) -> bool {
        self.distances.is_some() && !self.copied() && self.simulation_loader.level.get().is_some()
    }

    pub(super) fn expand_simulation(
        &self,
        center: ChunkPos,
        load: u8,
        radius: u8,
        generate: bool,
        budget: &Arc<streaming::Budget>,
    ) -> io::Result<Lease> {
        let loader = &self.simulation_loader;
        let mut slot = loader.worker.lock().unwrap();
        if slot.is_none() {
            let level = loader
                .level
                .get()
                .ok_or_else(|| invalid("unmounted simulation world"))?
                .clone();
            let shared = Arc::new(Shared {
                ticket: self.next.fetch_add(1, Ordering::Relaxed),
                live: self.live.clone(),
                desired: Default::default(),
                stopped: AtomicBool::new(false),
            });
            let (wake, rx) = mpsc::sync_channel(1);
            let state = shared.clone();
            let join = thread::Builder::new()
                .name("simulation-loader".into())
                .spawn(move || maintain(level, state, rx))?;
            *slot = Some(Worker { shared, wake, join });
        }
        let worker = slot.as_ref().unwrap();
        let key = self.next.fetch_add(1, Ordering::Relaxed);
        let lease = Lease {
            shared: worker.shared.clone(),
            wake: worker.wake.clone(),
            key,
            center,
            radius,
            load,
            generate,
        };
        worker.shared.desired.lock().unwrap().views.insert(
            key,
            (
                Area {
                    center,
                    radius,
                    load,
                    generate,
                },
                budget.clone(),
            ),
        );
        match worker.wake.try_send(()) {
            Ok(()) | Err(mpsc::TrySendError::Full(_)) => Ok(lease),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                Err(io::Error::other("simulation loader stopped"))
            }
        }
    }

    pub(in crate::play) fn stop_simulation(&self) -> io::Result<()> {
        if let Some(worker) = self.simulation_loader.worker.lock().unwrap().take() {
            worker.shared.stopped.store(true, Ordering::Release);
            let _ = worker.wake.try_send(());
            worker
                .join
                .join()
                .map_err(|_| io::Error::other("simulation loader failed"))?;
        }
        Ok(())
    }
}

// The simulation and send queues share this FULL-only lease. Only promote()
// adds entity-ticking tickets, independently of the number of viewers.
pub(super) struct Tile {
    pub(super) center: ChunkPos,
    live: Arc<TickWorld>,
    ticket: u32,
    columns: Vec<(ChunkPos, u8)>,
    active: Arc<Subscribers>,
    pub(super) visible: HashMap<ChunkPos, Published>,
}

impl Tile {
    pub(super) fn revision(&self, pos: ChunkPos) -> u64 {
        self.active.1.as_ref().unwrap().revision(pos)
    }
}

impl Drop for Tile {
    fn drop(&mut self) {
        let _ = self.live.column_tickets(self.ticket, &self.columns, false);
    }
}

type Tiles = HashMap<ChunkPos, Arc<Tile>>;

struct LoadRequest {
    retry_at: Option<Instant>,
    distance: u32,
    area: Area,
    budget: Arc<streaming::Budget>,
}

impl Shared {
    fn wanted(&self) -> HashMap<ChunkPos, LoadRequest> {
        let areas: Vec<_> = self
            .desired
            .lock()
            .unwrap()
            .views
            .values()
            .cloned()
            .collect();
        let mut wanted = HashMap::<_, LoadRequest>::new();
        for (area, budget) in areas {
            for pos in area.tiles() {
                let distance = area.center.x.abs_diff(pos.x) + area.center.z.abs_diff(pos.z);
                // Prefer a login allowed to generate for shared tiles.
                // A spectator cannot spend a distant player's allocation.
                let key = (!area.generate, distance);
                if wanted
                    .get(&pos)
                    .is_none_or(|old| key < (!old.area.generate, old.distance))
                {
                    wanted.insert(
                        pos,
                        LoadRequest {
                            retry_at: None,
                            distance,
                            area,
                            budget: budget.clone(),
                        },
                    );
                }
            }
        }
        wanted
    }

    fn promote(&self, center: ChunkPos, tiles: &Tiles) -> io::Result<()> {
        // Moonrise's tickingQueue checks all neighbors out to FULL minus
        // ENTITY_TICKING (2). The four corners of a 3x3 select all of its
        // intersected tiles, each including one further loaded neighbor.
        let mut desired = self.desired.lock().unwrap();
        let mut ready = Vec::new();
        for p in grid(center) {
            if desired.ticking.contains(&p) {
                continue;
            }
            if let Some((area, _)) = desired.views.values().find(|(area, _)| {
                area.wants(p)
                    && [-1, 1].into_iter().all(|x| {
                        [-1, 1].into_iter().all(|z| {
                            tiles.contains_key(&area.bounds().tile(ChunkPos::new(p.x + x, p.z + z)))
                        })
                    })
            }) {
                ready.push((p, area.bounds()));
            }
        }
        if !ready.is_empty() {
            let tickets: Vec<_> = ready
                .iter()
                .map(|&(p, _)| (p, ENTITY_TICKING_LEVEL))
                .collect();
            self.live
                .column_tickets(self.ticket, &tickets, true)
                .map_err(io::Error::other)?;
            for (pos, bounds) in ready {
                desired.ticking.insert(pos);
                for q in grid(pos) {
                    let coverage = desired.covered.entry(q).or_insert_with(|| {
                        let near = ChunkPos::new(
                            q.x.clamp(pos.x - 1, pos.x + 1),
                            q.z.clamp(pos.z - 1, pos.z + 1),
                        );
                        let publication = tiles[&bounds.tile(near)].visible[&q].clone();
                        publication.simulating.store(true, Ordering::Release);
                        Coverage {
                            publication,
                            count: 0,
                        }
                    });
                    coverage.count += 1;
                }
            }
        }
        Ok(())
    }
}

impl World {
    pub(super) fn cached_tile(&self, center: ChunkPos) -> Option<Arc<Tile>> {
        self.simulation_loader
            .tiles
            .lock()
            .unwrap()
            .get(&center)
            .and_then(Weak::upgrade)
    }

    pub(in crate::play) fn first_loaded_tile(
        &self,
        mut centers: impl Iterator<Item = ChunkPos>,
    ) -> Option<ChunkPos> {
        let tiles = self.simulation_loader.tiles.lock().unwrap();
        centers.find(|p| tiles.get(p).is_some_and(|weak| weak.strong_count() != 0))
    }

    // Any two 5x5 windows can overlap up to four chunks apart.
    // Include shifted edge tiles. This neighborhood stays the same size
    // regardless of player count, view distance or loaded world area.
    pub(super) fn retained_tiles(&self, center: ChunkPos) -> Vec<Arc<Tile>> {
        let cache = self.simulation_loader.tiles.lock().unwrap();
        if cache.is_empty() {
            return Vec::new();
        }
        let bounds = |c: i32| (c - 4)..=(c + 4);
        let mut tiles = Vec::new();
        for z in bounds(center.z) {
            for x in bounds(center.x) {
                let p = ChunkPos::new(x, z);
                if let Some(tile) = cache.get(&p).and_then(Weak::upgrade) {
                    tiles.push(tile);
                }
            }
        }
        tiles
    }

    /// One complete lighting halo per aligned 3x3 interior. Stage I/O and
    /// terrain generation on a loader thread. Only an owner holding all 25
    /// FULL columns can subscribe the tile and supply publication handles.
    pub(super) fn full_tile(
        &self,
        center: ChunkPos,
        generate: bool,
        permit: Option<&streaming::Permit<'_>>,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Option<Arc<Tile>>> {
        let tiles = &self.simulation_loader.tiles;
        if cancelled() || self.live.is_stopped() {
            return Ok(None);
        }
        if let Some(tile) = self.cached_tile(center) {
            return Ok(Some(tile));
        }
        // Do not let a pending generator advance a holder's FULL mask.
        // As with a player window, acquire live tickets only after terrain
        // is available, with the file stripes held through owner installation.
        let Some(reserved) = self.reserve_columns(
            center,
            grid(center),
            None,
            Activation::Tile { generate },
            permit,
            &cancelled,
        )?
        else {
            return Ok(None);
        };
        // Another loader may have activated the tile while we generated.
        if let Some(ready) = self.cached_tile(center) {
            return Ok(Some(ready));
        }
        if cancelled() {
            return Ok(None);
        }
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        let columns: Vec<_> = grid(center).map(|p| (p, FULL_CHUNK_LEVEL)).collect();
        self.live
            .column_tickets(ticket, &columns, true)
            .map_err(io::Error::other)?;
        let mut tile = Tile {
            center,
            live: self.live.clone(),
            ticket,
            columns,
            active: Arc::new(Subscribers(
                Mutex::default(),
                Some(Box::new(streaming::TileChanges::new(center))),
            )),
            visible: HashMap::new(),
        };

        tile.visible = self.activate_columns(
            center,
            reserved.prepared,
            tile.active.clone(),
            Activation::Tile { generate },
        )?;
        let tile = Arc::new(tile);
        let mut cache = tiles.lock().unwrap();
        if cache.len().is_multiple_of(64) {
            cache.retain(|_, old| old.strong_count() > 0);
        }
        cache.insert(center, Arc::downgrade(&tile));
        Ok(Some(tile))
    }
}

impl Shared {
    fn activate(
        &self,
        world: &World,
        center: ChunkPos,
        request: &LoadRequest,
        permit: &streaming::Permit<'_>,
        tiles: &mut Tiles,
    ) -> io::Result<bool> {
        if let std::collections::hash_map::Entry::Vacant(entry) = tiles.entry(center) {
            let generate = request.area.generate;
            let Some(tile) = world.full_tile(center, generate, Some(permit), || {
                self.stopped.load(Ordering::Acquire)
                    || !self
                        .desired
                        .lock()
                        .unwrap()
                        .views
                        .values()
                        .any(|(area, budget)| {
                            Arc::ptr_eq(&request.budget, budget)
                                && (!generate || area.generate)
                                && area.bounds().contains(center)
                        })
            })?
            else {
                return Ok(false);
            };
            entry.insert(tile);
        }
        self.promote(center, tiles)?;
        Ok(true)
    }
}

fn maintain(level: Weak<World>, state: Arc<Shared>, wake: mpsc::Receiver<()>) {
    let mut tiles = Tiles::new();
    let mut jobs: Vec<(ChunkPos, LoadRequest)> = Vec::new();
    let mut changed = false;
    let mut interval = Duration::ZERO;
    loop {
        if !changed {
            changed = if jobs.is_empty() {
                if wake.recv().is_err() {
                    return;
                }
                true
            } else {
                match wake.recv_timeout(interval) {
                    Ok(()) => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            };
        }
        if state.stopped.load(Ordering::Acquire) || state.live.is_stopped() {
            return;
        }
        if changed {
            let wanted = state.wanted();
            tiles.retain(|pos, _| wanted.contains_key(pos));
            jobs.clear();
            jobs.extend(wanted);
            jobs.sort_unstable_by_key(|(pos, request)| (request.distance, *pos));
            changed = false;
        }
        // Advance each connection independently. When one has no remaining
        // allocations, leave its nearest request first for the next poll.
        let mut blocked = HashSet::new();
        let mut pending = Vec::new();
        let mut logged = false;
        interval = Duration::from_secs(5);
        for (center, mut request) in jobs.drain(..) {
            match wake.try_recv() {
                Ok(()) => {
                    changed = true;
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if state.stopped.load(Ordering::Acquire) || state.live.is_stopped() {
                return;
            }
            if let Some(delay) = request
                .retry_at
                .and_then(|at| at.checked_duration_since(Instant::now()))
            {
                interval = interval.min(delay);
                pending.push((center, request));
                continue;
            }
            let key = Arc::as_ptr(&request.budget);
            if !tiles.contains_key(&center) && blocked.contains(&key) {
                pending.push((center, request));
                continue;
            }
            let Some(world) = level.upgrade() else { return };
            let permit = request.budget.permit(center, request.area.load);
            let result = state.activate(&world, center, &request, &permit, &mut tiles);
            if matches!(result, Ok(true)) {
                continue;
            }
            if permit.limited.get() {
                blocked.insert(key);
                interval = interval.min(Duration::from_millis(50));
            } else {
                if let Err(error) = result
                    && !logged
                {
                    eprintln!(
                        "Simulation tile {center:?} in {} failed, retrying. {error}",
                        world.dimension().id()
                    );
                    logged = true;
                }
                // A spectator may later find missing terrain in a new
                // window. A new subscriber will wake us sooner.
                request.retry_at = Some(Instant::now() + Duration::from_secs(5));
            }
            pending.push((center, request));
        }
        jobs = pending;
    }
}
