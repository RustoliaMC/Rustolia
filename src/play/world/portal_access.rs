//! A portal search runs on the connection thread. Destination workers
//! hand back immutable snapshots. They never load files or wait for an owner.
use super::*;
use crate::portal::{Frame, Search, Unavailable};
use crate::ticket::{FULL_CHUNK_LEVEL, MAX_TICKET_LEVEL};
use std::collections::HashSet;

type Columns = Arc<Vec<(ChunkPos, u8)>>;

/// Keep the EMPTY search and optional FULL creation tickets until the
/// destination subscription takes over, including on early returns.
pub(in crate::play) struct PortalSnapshot {
    pub(super) live: Arc<TickWorld>,
    pub(super) search: Option<Search>,
    pub(super) activation: std::sync::OnceLock<Arc<Window>>,
    ticket: u32,
    pub(super) columns: Columns,
    pub(super) data: HashMap<ChunkPos, Arc<ChunkData>>,
    pub(super) empty: HashSet<ChunkPos>,
    pub(super) fresh: HashSet<ChunkPos>,
}

impl Drop for PortalSnapshot {
    fn drop(&mut self) {
        let _ = self.live.column_tickets(self.ticket, &self.columns, false);
    }
}

impl PortalSnapshot {
    pub(in crate::play) fn chunk(&self, pos: ChunkPos) -> Option<&ChunkData> {
        self.data.get(&pos).map(Arc::as_ref)
    }

    pub(in crate::play) fn block(&self, [x, y, z]: [i32; 3]) -> Option<BlockState> {
        self.chunk(ChunkPos::new(x >> 4, z >> 4))?
            .block(x, y, z)
            .cloned()
    }

    pub(in crate::play) fn find(&self, search: &Search) -> Result<Option<Frame>, Unavailable> {
        search.find_in(|pos| self.chunk(pos), |pos| self.empty.contains(&pos))
    }

    /// Release decoded chunk snapshots while keeping the column tickets
    /// pinned until a replacement snapshot installs its own coverage.
    pub(in crate::play) fn release_data(&mut self) {
        self.data.clear();
        self.data.shrink_to_fit();
        self.empty.clear();
        self.empty.shrink_to_fit();
        self.fresh.clear();
        self.fresh.shrink_to_fit();
    }
}

impl World {
    /// TeleportTransition.PLACE_PORTAL_TICKET renews the destination
    /// chunk's radius-three ticket for 300 region ticks. Views use
    /// positive IDs. All portal arrivals at a given chunk share ID zero.
    pub(in crate::play) fn retain_portal(&self, center: ChunkPos) -> io::Result<()> {
        self.live
            .add_ticket(center, 0, FULL_CHUNK_LEVEL - 3, 300)
            .map_err(io::Error::other)?;
        Ok(())
    }

    pub(in crate::play) fn portal_fluids(&self) -> Option<&crate::fluids::Fluids> {
        self.liquid
            .get()
            .map(|flow| flow.tables.as_ref())
            .or(self.copied_materials.as_deref())
    }

    pub(in crate::play) fn portal_snapshot(&self, search: &Search) -> io::Result<PortalSnapshot> {
        self.portal_access(search, false)
    }

    pub(in crate::play) fn portal_creation_snapshot(
        &self,
        search: &Search,
    ) -> io::Result<PortalSnapshot> {
        self.portal_access(search, true)
    }

    fn portal_access(&self, search: &Search, create: bool) -> io::Result<PortalSnapshot> {
        let [x, _, z] = search.target;
        if TickWorld::is_worker()
            || search.destination() != self.dimension()
            || !(0..=Search::MAX_SEARCH_RADIUS).contains(&search.radius)
            || create
                && !(0..=Search::MAX_CREATE_RADIUS).contains(&self.portal_settings.create_radius)
            || [x, z].iter().any(|p| p.unsigned_abs() > 30_000_000)
        {
            return Err(invalid("invalid portal destination request"));
        }
        // Entity.findOrCreatePortalAsync adds two chunks of padding to
        // each radius. EMPTY admission never generates missing terrain.
        let axis =
            |coord: i32, radius: i32| ((coord - radius - 32) >> 4)..=((coord + radius + 32) >> 4);
        let create_radius = self.portal_settings.create_radius;
        let radius = if create {
            search.radius.max(create_radius)
        } else {
            search.radius
        };
        let mut columns = Vec::new();
        for cz in axis(z, radius) {
            for cx in axis(x, radius) {
                let full = create
                    && axis(x, create_radius).contains(&cx)
                    && axis(z, create_radius).contains(&cz);
                columns.push((
                    ChunkPos::new(cx, cz),
                    if full {
                        FULL_CHUNK_LEVEL
                    } else {
                        MAX_TICKET_LEVEL
                    },
                ));
            }
        }
        // Serialize destination snapshots per world before reserving any
        // tickets or file stripes. A return to the Overworld can decode
        // hundreds of columns, then request FULL generation on a miss.
        // Tick workers are rejected above, so contention stays off-owner.
        let _load = self.nether_portal_load.lock().unwrap();
        let mut snapshot = self.portal_columns(ChunkPos::new(x >> 4, z >> 4), columns)?;
        snapshot.search = create.then_some(*search);
        Ok(snapshot)
    }

    pub(super) fn portal_columns(
        &self,
        center: ChunkPos,
        columns: Vec<(ChunkPos, u8)>,
    ) -> io::Result<PortalSnapshot> {
        let mut seen = HashSet::new();
        // Entity.findOrCreatePortalAsync supplies 32 blocks of padding
        // outside the configured radius for both EMPTY and FULL tickets.
        const REACH: u32 = (Search::MAX_SEARCH_RADIUS as u32 + 32).div_ceil(16);
        const FULL: u32 = (Search::MAX_CREATE_RADIUS as u32 + 32).div_ceil(16);
        if TickWorld::is_worker()
            || columns.len() > (2 * REACH + 1).pow(2) as usize
            || columns
                .iter()
                .filter(|(_, level)| *level == FULL_CHUNK_LEVEL)
                .count()
                > (2 * FULL + 1).pow(2) as usize
            || columns.iter().any(|&(pos, level)| {
                !matches!(level, FULL_CHUNK_LEVEL | MAX_TICKET_LEVEL)
                    || pos.x.abs_diff(center.x) > REACH
                    || pos.z.abs_diff(center.z) > REACH
                    || !seen.insert(pos)
            })
            || !seen.contains(&center)
        {
            return Err(invalid("invalid portal ticket area"));
        }
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        self.live
            .column_tickets(ticket, &columns, true)
            .map_err(io::Error::other)?;
        let mut snapshot = PortalSnapshot {
            live: self.live.clone(),
            ticket,
            search: None,
            activation: Default::default(),
            columns: Arc::new(columns),
            data: HashMap::new(),
            empty: HashSet::new(),
            fresh: HashSet::new(),
        };
        let mut stripes = snapshot
            .columns
            .iter()
            .map(|&(pos, _)| stripe(pos))
            .collect::<Vec<_>>();
        stripes.sort_unstable();
        stripes.dedup();
        let guards = stripes
            .into_iter()
            .map(|i| self.files[i].lock().unwrap())
            .collect::<Vec<_>>();
        let files = self.save.portal_files(&snapshot.columns)?;
        snapshot.data = self.portal_publications(center, &snapshot.columns)?;
        drop(guards);
        snapshot.empty = self.save.load_portal(
            files,
            &snapshot.columns,
            &mut snapshot.data,
            &mut snapshot.fresh,
        )?;
        Ok(snapshot)
    }

    fn portal_publications(
        &self,
        center: ChunkPos,
        columns: &Columns,
    ) -> io::Result<HashMap<ChunkPos, Arc<ChunkData>>> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let (out, result) = mpsc::channel();
            let live = Arc::downgrade(&self.live);
            let area = columns.clone();
            let key = self.data_key.clone();
            let dirty = self.dirty.clone();
            let task = self
                .live
                .queue_task_with_data(
                    center,
                    crate::queue::QueueKind::Chunk,
                    crate::queue::Priority::High,
                    move |data| {
                        let Some(owner) = live.upgrade() else { return };
                        if !owner.owns_portal_columns(&area) {
                            let _ = out.send(None);
                            return;
                        }
                        let chunks = data.get(&key).map(RegionChunks::lock);
                        let mut snapshots = HashMap::new();
                        for &(pos, _) in area.iter() {
                            let published =
                                match chunks.as_ref().and_then(|chunks| chunks.get(&pos)) {
                                    Some(loaded) if loaded.editable => loaded.chunk.clone(),
                                    Some(_) => continue,
                                    None => match dirty.pending(pos) {
                                        Some(value) => value,
                                        None => continue,
                                    },
                                };
                            snapshots.insert(pos, published.read().unwrap().clone());
                        }
                        let _ = out.send(Some(snapshots));
                    },
                )
                .map_err(io::Error::other)?;
            match result.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Some(data)) => return Ok(data),
                // A pending merge may still separate the destination owners.
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                _ => {
                    task.cancel();
                    return Err(io::Error::other("portal destination owner unavailable"));
                }
            }
        }
    }
}
