//! Additional player ticking beyond the synchronous movement window.
//! A coordinator builds the union of requested areas and admits FULL tiles.
//! Only the owning region installs columns. FULL borders do not tick entities.
use super::*;
use crate::ticket::FULL_CHUNK_LEVEL;
use std::collections::HashSet;
use std::thread::{self, JoinHandle};

type TileCache = Mutex<HashMap<ChunkPos, Weak<Tile>>>;

#[derive(Default)]
pub(super) struct Loader {
    level: std::sync::OnceLock<Weak<World>>,
    tiles: Arc<TileCache>,
    epoch: AtomicU64,
    worker: Mutex<Option<Worker>>,
}

struct Worker {
    shared: Arc<Shared>,
    wake: mpsc::Sender<LoadEvent>,
    join: JoinHandle<()>,
}

struct Shared {
    ticket: u32,
    live: Arc<TickWorld>,
    desired: Mutex<Desired>,
    wake_pending: AtomicBool,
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
    wake: mpsc::Sender<LoadEvent>,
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
        let _ = self.shared.wake(&self.wake);
    }
}

impl World {
    pub(in crate::play) fn bind_simulation(self: &Arc<Self>) {
        let _ = self.simulation_loader.level.set(Arc::downgrade(self));
    }

    pub(in crate::play) fn staged_loading(&self) -> bool {
        self.distances.is_some()
            && self.supports_staged_loading()
            && self.simulation_loader.level.get().is_some()
    }

    pub(in crate::play) fn loaded_tiles_epoch(&self) -> u64 {
        self.simulation_loader.epoch.load(Ordering::Acquire)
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
                wake_pending: AtomicBool::new(false),
                stopped: AtomicBool::new(false),
            });
            let (wake, rx) = mpsc::channel();
            let completions = wake.clone();
            let state = shared.clone();
            let join = thread::Builder::new()
                .name("simulation-loader".into())
                .spawn(move || maintain(level, state, rx, completions))?;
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
        match worker.shared.wake(&worker.wake) {
            Ok(()) => Ok(lease),
            Err(_) => Err(io::Error::other("simulation loader stopped")),
        }
    }

    pub(in crate::play) fn stop_simulation(&self) -> io::Result<()> {
        if let Some(worker) = self.simulation_loader.worker.lock().unwrap().take() {
            worker.shared.stopped.store(true, Ordering::Release);
            let _ = worker.wake.send(LoadEvent::Changed);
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
    cache: Weak<TileCache>,
    pub(super) center: ChunkPos,
    live: Arc<TickWorld>,
    ticket: u32,
    columns: Vec<(ChunkPos, u8)>,
    active: Arc<Subscribers>,
    pub(super) visible: HashMap<ChunkPos, Published>,
}

impl Tile {
    pub(super) fn changes(&self) -> &streaming::TileChanges {
        self.active.1.as_ref().unwrap()
    }
}

impl Drop for Tile {
    fn drop(&mut self) {
        // A newer lease may already have replaced this center.
        if let Some(cache) = self.cache.upgrade() {
            let mut cache = cache.lock().unwrap();
            if cache
                .get(&self.center)
                .is_some_and(|old| std::ptr::eq(old.as_ptr(), self))
            {
                cache.remove(&self.center);
                shrink_sparse(&mut cache);
            }
        }
        let _ = self.live.column_tickets(self.ticket, &self.columns, false);
    }
}

type Tiles = HashMap<ChunkPos, Arc<Tile>>;

#[derive(Clone)]
struct LoadRequest {
    retry_at: Option<Instant>,
    distance: u32,
    area: Area,
    budget: Arc<streaming::Budget>,
}

impl Shared {
    fn wake(&self, sender: &mpsc::Sender<LoadEvent>) -> Result<(), mpsc::SendError<LoadEvent>> {
        if !self.wake_pending.swap(true, Ordering::AcqRel)
            && let Err(error) = sender.send(LoadEvent::Changed)
        {
            self.wake_pending.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(())
    }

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
        if cancelled() {
            return Ok(None);
        }
        self.activate_tile(center, generate, reserved.prepared)
            .map(Some)
    }

    fn activate_tile(
        &self,
        center: ChunkPos,
        generate: bool,
        prepared: Vec<save::Prepared>,
    ) -> io::Result<Arc<Tile>> {
        // File stripes are still held by the caller's reservation.
        if let Some(ready) = self.cached_tile(center) {
            return Ok(ready);
        }
        let tiles = &self.simulation_loader.tiles;
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        let columns: Vec<_> = grid(center).map(|p| (p, FULL_CHUNK_LEVEL)).collect();
        self.live
            .column_tickets(ticket, &columns, true)
            .map_err(io::Error::other)?;
        let mut tile = Tile {
            cache: Arc::downgrade(tiles),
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
            prepared,
            tile.active.clone(),
            Activation::Tile { generate },
        )?;
        tile.changes().track_active(self.active_tiles.clone());
        let tile = Arc::new(tile);
        let mut cache = tiles.lock().unwrap();
        if let Some(active) = cache.get(&center).and_then(Weak::upgrade) {
            return Ok(active);
        }
        cache.insert(center, Arc::downgrade(&tile));
        self.simulation_loader.epoch.fetch_add(1, Ordering::Release);
        Ok(tile)
    }
}

impl Shared {
    fn cancelled(&self, center: ChunkPos, request: &LoadRequest) -> bool {
        self.stopped.load(Ordering::Acquire)
            || !self
                .desired
                .lock()
                .unwrap()
                .views
                .values()
                .any(|(area, budget)| {
                    Arc::ptr_eq(&request.budget, budget)
                        && (!request.area.generate || area.generate)
                        && area.bounds().contains(center)
                })
    }
}

// The reservation worker retains its thread-affine file guards and
// overlapping leases through owner installation.
enum LoadEvent {
    Changed,
    Retry,
    Activated {
        center: ChunkPos,
        tile: io::Result<Option<Arc<Tile>>>,
        limited: bool,
    },
}

type RequestQueue = Mutex<mpsc::Receiver<(ChunkPos, LoadRequest)>>;

fn reservation_worker(
    level: &Weak<World>,
    state: &Shared,
    queue: &RequestQueue,
    completions: &mpsc::Sender<LoadEvent>,
) {
    loop {
        let request = queue.lock().unwrap().recv();
        let Ok((center, request)) = request else {
            return;
        };
        let Some(world) = level.upgrade() else { return };
        // Only this pool admits staged loads. A busy checkpoint returns
        // WouldBlock to the coordinator without publishing a partial halo.
        let permit = request.budget.permit(center, request.area.load);
        let tile = world.full_tile(center, request.area.generate, Some(&permit), || {
            state.cancelled(center, &request)
        });
        if completions
            .send(LoadEvent::Activated {
                center,
                tile,
                limited: permit.limited.get(),
            })
            .is_err()
        {
            return;
        }
    }
}

fn maintain(
    level: Weak<World>,
    state: Arc<Shared>,
    events: mpsc::Receiver<LoadEvent>,
    completions: mpsc::Sender<LoadEvent>,
) {
    let workers = streaming::terrain_workers();
    let (input, queue) = mpsc::sync_channel(workers);
    let queue = Mutex::new(queue);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| reservation_worker(&level, &state, &queue, &completions));
        }
        coordinate(&level, &state, &events, &input, workers);
        drop(events);
        drop(input);
    });
}

fn coordinate(
    level: &Weak<World>,
    state: &Shared,
    events: &mpsc::Receiver<LoadEvent>,
    input: &mpsc::SyncSender<(ChunkPos, LoadRequest)>,
    workers: usize,
) {
    let mut tiles = Tiles::new();
    let mut wanted = HashMap::<ChunkPos, LoadRequest>::new();
    let mut in_flight = HashMap::<ChunkPos, LoadRequest>::new();
    let mut blocked = HashMap::new();
    let Ok(mut event) = events.recv() else { return };
    loop {
        if state.stopped.load(Ordering::Acquire) || state.live.is_stopped() {
            return;
        }
        let Some(world) = level.upgrade() else { return };
        match event {
            LoadEvent::Changed => {
                state.wake_pending.store(false, Ordering::Release);
                // Drop surplus leases and retry against the current view union.
                wanted = state.wanted();
                tiles.retain(|pos, _| wanted.contains_key(pos));
                shrink_sparse(&mut tiles);
                blocked.clear();
                for &center in tiles.keys() {
                    if let Err(error) = state.promote(center, &tiles) {
                        eprintln!("Simulation promotion at {center:?} failed. {error}");
                    }
                }
            }
            LoadEvent::Retry => {}
            LoadEvent::Activated {
                center,
                tile,
                limited,
            } => {
                let request = in_flight.remove(&center).unwrap();
                if let Some(next) = wanted.get_mut(&center)
                    && !state.cancelled(center, &request)
                {
                    let result = tile.and_then(|tile| {
                        let Some(tile) = tile else {
                            return Ok(false);
                        };
                        tiles.insert(center, tile);
                        state.promote(center, &tiles)?;
                        Ok(true)
                    });
                    if matches!(result, Ok(true)) {
                        next.retry_at = None;
                    } else if matches!(&result, Err(error) if error.kind() == io::ErrorKind::WouldBlock)
                    {
                        next.retry_at = Some(Instant::now() + Duration::from_millis(50));
                    } else if limited {
                        blocked.insert(
                            Arc::as_ptr(&request.budget),
                            Instant::now() + Duration::from_millis(50),
                        );
                    } else {
                        if let Err(error) = result {
                            eprintln!(
                                "Simulation tile {center:?} in {} failed, retrying. {error}",
                                world.dimension().id()
                            );
                        }
                        next.retry_at = Some(Instant::now() + Duration::from_secs(5));
                    }
                }
            }
        }

        let now = Instant::now();
        blocked.retain(|_, until| *until > now);
        let mut candidates: Vec<_> = wanted
            .iter_mut()
            .filter(|(center, _)| !in_flight.contains_key(center))
            .collect();
        candidates.sort_unstable_by_key(|(center, request)| {
            // Prefer independent halos within each tile-width distance band.
            let overlaps = in_flight
                .keys()
                .any(|p| p.x.abs_diff(center.x).max(p.z.abs_diff(center.z)) <= 4);
            (request.distance / 3, overlaps, request.distance, **center)
        });
        let mut retry = None;
        for (&center, request) in candidates {
            if tiles.contains_key(&center) && request.retry_at.is_none() {
                continue;
            }
            if let Some(ready) = request
                .retry_at
                .filter(|at| *at > now)
                .or_else(|| blocked.get(&Arc::as_ptr(&request.budget)).copied())
            {
                retry = Some(retry.map_or(ready, |next: Instant| next.min(ready)));
                continue;
            }
            if let Some(tile) = world.cached_tile(center) {
                tiles.insert(center, tile);
                request.retry_at = state.promote(center, &tiles).err().map(|_| {
                    let ready = now + Duration::from_secs(5);
                    retry = Some(retry.map_or(ready, |next| next.min(ready)));
                    ready
                });
                continue;
            }
            if in_flight.len() == workers {
                retry = None;
                break;
            }
            // Only the exact center needs to be unique. Adjacent tiles can
            // stage together and subscribe to the same owner publications.
            if input.send((center, request.clone())).is_err() {
                return;
            }
            in_flight.insert(center, request.clone());
        }
        drop(world);
        event = if let Some(retry) = retry {
            match events.recv_timeout(retry.saturating_duration_since(Instant::now())) {
                Ok(event) => event,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // Re-run scheduling without resetting current retry state.
                    // A completed request is not the only source of progress.
                    LoadEvent::Retry
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            let Ok(event) = events.recv() else { return };
            event
        };
    }
}

#[test]
fn parallel_reservations_share_centers_and_promote_only_complete_halos() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let world = Arc::new(world);
    world.bind_simulation();
    let slow = ChunkPos::new(10, 10);
    let fast = ChunkPos::new(70, 10);
    let blocked = world.files[stripe(slow)].lock().unwrap();
    let budget = || {
        Arc::new(streaming::Budget::new(
            crate::config::ChunkDelivery::default(),
        ))
    };
    let first = world.expand_simulation(slow, 3, 1, true, &budget())?;
    let duplicate = world.expand_simulation(slow, 3, 1, true, &budget())?;
    let independent = world.expand_simulation(fast, 3, 1, true, &budget())?;
    let slow_area = Area {
        center: slow,
        load: 3,
        radius: 1,
        generate: true,
    };
    let fast_area = Area {
        center: fast,
        ..slow_area
    };
    let unique: HashSet<_> = slow_area.tiles().chain(fast_area.tiles()).collect();
    assert_eq!(first.shared.wanted().len(), unique.len());

    let deadline = Instant::now() + Duration::from_secs(10);
    let wait_for_level = |pos, level| -> io::Result<()> {
        while world.live.ticket_level(pos) != level {
            if Instant::now() >= deadline {
                return Err(io::Error::other(format!(
                    "simulation did not promote {pos:?} to level {level}"
                )));
            }
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    };
    let wait_for_ticking = |pos| -> io::Result<()> {
        wait_for_level(pos, ENTITY_TICKING_LEVEL)?;
        assert!(grid(pos).all(|p| world.live.ticket_level(p) <= FULL_CHUNK_LEVEL));
        Ok(())
    };
    let fast_ready = wait_for_ticking(fast);
    assert!(world.cached_tile(slow_area.bounds().tile(slow)).is_none());
    drop(blocked);
    fast_ready?;
    wait_for_ticking(slow)?;
    let tile = world.cached_tile(slow_area.bounds().tile(slow)).unwrap();
    drop(first);
    assert_eq!(world.live.ticket_level(slow), ENTITY_TICKING_LEVEL);
    assert!(Arc::ptr_eq(&tile, &world.cached_tile(tile.center).unwrap()));
    // Distance-first loading can promote the center before the next ring.
    wait_for_level(ChunkPos::new(fast.x + 3, fast.z), FULL_CHUNK_LEVEL)?;
    drop((duplicate, independent));
    world.stop_simulation()?;
    let center = tile.center;
    drop(tile);
    assert!(
        !world
            .simulation_loader
            .tiles
            .lock()
            .unwrap()
            .contains_key(&center)
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn mounted_java_reservation_retries_and_reads_the_saved_column() -> io::Result<()> {
    let source = tempfile::tempdir()?;
    let _region = super::tests::java_world(source.path());
    let mount = crate::level::MountedJava::primary(source.path())?;
    let (mut world, executor) = World::open_java(mount, &PlaySettings::default())?;
    world.configure_distances(None)?;
    let world = Arc::new(world);
    world.bind_simulation();
    assert!(world.staged_loading());

    let center = ChunkPos::new(-1, 0);
    let budget = streaming::Budget::new(crate::config::ChunkDelivery::default());
    let permit = budget.permit(center, 32);
    assert_eq!(world.loaded_tiles_epoch(), 0);
    let writer = world.files[stripe(center)].lock().unwrap();
    let blocked = world.full_tile(center, true, Some(&permit), || false);
    assert!(matches!(blocked, Err(e) if e.kind() == io::ErrorKind::WouldBlock));
    assert!(!permit.limited.get());
    assert_eq!(world.loaded_tiles_epoch(), 0);
    drop(writer);

    let tile = world
        .full_tile(center, true, Some(&permit), || false)?
        .unwrap();
    assert_eq!(
        tile.visible[&center].read().unwrap().block(-6, 63, 8),
        Some(&BlockState::new("minecraft:gold_block"))
    );
    assert_eq!(world.loaded_tiles_epoch(), 1);
    let cached = world
        .full_tile(center, true, Some(&permit), || false)?
        .unwrap();
    assert!(Arc::ptr_eq(&tile, &cached));
    assert_eq!(world.loaded_tiles_epoch(), 1);
    drop((tile, cached));
    executor.shutdown().unwrap();
    Ok(())
}
