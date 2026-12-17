//! Send distant terrain without expanding the synchronous interaction window.
//! Mirrors RegionizedPlayerChunkLoader.wantChunkSent and the client's chunk
//! batch feedback. No stream job can delay a foreground terrain handshake.
use super::*;
use std::collections::{BTreeSet, HashMap, VecDeque};
use world::streaming::{Column, Job, Limiter, Load, Stamp};

mod spectator;

const MAX_IN_FLIGHT_JOBS: usize = 12;
const COLUMNS_PER_TILE: usize = 9;

fn distance(center: ChunkPos, pos: ChunkPos) -> (u32, u64, ChunkPos) {
    let x = center.x.abs_diff(pos.x);
    let z = center.z.abs_diff(pos.z);
    (
        x.max(z),
        u64::from(x).pow(2).saturating_add(u64::from(z).pow(2)),
        pos,
    )
}

fn visible(center: ChunkPos, p: ChunkPos, radius: u8) -> bool {
    let x = p.x.abs_diff(center.x);
    let z = p.z.abs_diff(center.z);
    let r = u32::from(radius);
    x.max(z) <= r + 1 && x.saturating_sub(2).pow(2) + z.saturating_sub(2).pow(2) < r * r
}

pub(super) struct Stream {
    send_limit: Limiter,
    pub(super) fringe: world::streaming::Fringe,
    location: Option<(ChunkPos, u8, Load)>,
    sent: HashMap<ChunkPos, Stamp>,
    waiting: VecDeque<ChunkPos>,
    refresh: VecDeque<ChunkPos>,
    ready: VecDeque<(ChunkPos, Column)>,
    jobs: Vec<Job>,
    last_tick: Option<i64>,
    rate: f32,
    quota: f32,
    pending: u32,
    limit: u32,
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            fringe: Default::default(),
            send_limit: Limiter::default(),
            location: None,
            sent: Default::default(),
            waiting: Default::default(),
            refresh: Default::default(),
            ready: Default::default(),
            jobs: Vec::new(),
            last_tick: None,
            rate: 9.,
            quota: 0.,
            pending: 0,
            limit: 1,
        }
    }
}

impl Stream {
    pub(super) fn joining() -> Self {
        Self {
            rate: 24.,
            ..Self::default()
        }
    }

    pub(super) fn acknowledged(&mut self, rate: f32) {
        self.pending = self.pending.saturating_sub(1);
        self.rate = if rate.is_nan() {
            0.01
        } else {
            rate.clamp(0.01, 64.)
        };
        if self.pending == 0 {
            self.quota = 1.;
        }
        self.limit = 10;
    }

    pub(super) fn sent_batch(&mut self) {
        self.pending = self.pending.saturating_add(1);
    }

    #[cfg(test)]
    pub(super) fn sent_columns(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.sent.keys().copied()
    }

    pub(super) fn reset(&mut self, conn: &mut Socket, core: Option<ChunkPos>) -> io::Result<()> {
        // Retained columns can overlap the old synchronous view.
        let forget = self
            .sent
            .keys()
            .copied()
            .chain(core.into_iter().flat_map(world::grid))
            .collect::<BTreeSet<_>>();
        for pos in forget {
            conn.send(38, &pos.packed().to_be_bytes())?;
        }
        *self = Self {
            rate: self.rate,
            pending: self.pending,
            limit: self.limit,
            ..Self::default()
        };
        Ok(())
    }

    pub(super) fn retain_core_column(
        &mut self,
        center: ChunkPos,
        old: ChunkPos,
        radius: u8,
    ) -> bool {
        if !visible(center, old, radius) {
            return false;
        }
        self.sent.entry(old).or_default();
        true
    }

    pub(super) fn relocate(
        &mut self,
        conn: &mut Socket,
        view: &View,
        radius: u8,
    ) -> io::Result<()> {
        let center = view.anchor();
        let load = view.load_bounds(radius);
        if self.location == Some((center, radius, load)) {
            return Ok(());
        }
        let outer =
            |pos| load.covers(pos) && visible(center, pos, radius) && !world::visible(center, pos);
        for (p, _) in self.sent.extract_if(|p, _| !outer(*p)) {
            // Promoted columns receive the authoritative snapshot immediately.
            if !world::visible(center, p) {
                conn.send(38, &p.packed().to_be_bytes())?;
            }
        }
        for stamp in self.sent.values_mut() {
            stamp.release_outside(load);
        }
        self.ready.retain(|(_, column)| outer(column.pos));
        self.jobs.retain(|job| load.covers(job.center));
        self.order_jobs(center, outer);
        self.ready
            .make_contiguous()
            .sort_unstable_by_key(|(_, column)| distance(center, column.pos));
        let r = i32::from(radius) + 1;
        let mut pending = Vec::new();
        for x in center.x - r..=center.x + r {
            for z in center.z - r..=center.z + r {
                let p = ChunkPos::new(x, z);
                if outer(p)
                    && self.sent.get(&p).is_none_or(|stamp| stamp.changed(p))
                    && !self.ready.iter().any(|(_, column)| column.pos == p)
                {
                    pending.push(p);
                }
            }
        }
        pending.sort_unstable_by_key(|&p| distance(center, p));
        self.waiting = pending.into();
        self.refresh = self.sent.keys().copied().collect();
        self.location = Some((center, radius, load));
        Ok(())
    }

    pub(super) fn tracking(&self, center: ChunkPos, radius: u8) -> world::TrackingView<'_> {
        world::TrackingView {
            center,
            radius: i32::from(radius),
            sent: Some(&self.sent),
        }
    }

    pub(super) fn contains(&self, pos: ChunkPos) -> bool {
        self.sent.contains_key(&pos)
    }

    fn order_jobs(&mut self, center: ChunkPos, outer: impl Fn(ChunkPos) -> bool) {
        self.jobs.sort_unstable_by_key(|job| {
            let nearest = job
                .wanted
                .iter()
                .copied()
                .filter(|&p| outer(p))
                .map(|p| distance(center, p))
                .min();
            (nearest.is_none(), nearest)
        });
    }

    fn poll(
        &mut self,
        level: &Arc<World>,
        tick: i64,
        send_rate: f64,
        generate: bool,
    ) -> io::Result<usize> {
        let Some((center, radius, load)) = self.location else {
            return Ok(0);
        };
        let outer =
            |pos| load.covers(pos) && visible(center, pos, radius) && !world::visible(center, pos);
        if !generate {
            self.jobs.retain(|job| !job.generate);
        }
        let blocked = self.pending >= self.limit;
        if blocked && generate {
            return Ok(0);
        }
        let next_tick = self.last_tick != Some(tick);
        if next_tick {
            self.last_tick = Some(tick);
            if !blocked {
                self.quota = (self.quota + self.rate).min(self.rate.max(1.));
            }
            // Tile revisions include edits in adjacent light columns.
            if (self.waiting.is_empty() || !generate)
                && self.ready.is_empty()
                && self.jobs.is_empty()
            {
                for _ in 0..self.refresh.len().min(96) {
                    let p = self.refresh.pop_front().unwrap();
                    self.refresh.push_back(p);
                    if load.covers(p)
                        && self.sent[&p].changed(p)
                        && (generate || !self.waiting.contains(&p))
                    {
                        self.waiting.push_back(p);
                    }
                }
            }
        }
        // Drain in priority order even when a farther worker finishes first.
        while let Some(job) = self.jobs.first()
            && let Some(columns) = job.poll()?
        {
            let tile = self.jobs.remove(0).center;
            for column in columns {
                if outer(column.pos)
                    && !self.ready.iter().any(|(_, ready)| ready.pos == column.pos)
                    && self
                        .sent
                        .get(&column.pos)
                        .is_none_or(|stamp| stamp.changed(column.pos))
                {
                    self.waiting.retain(|p| *p != column.pos);
                    self.ready.push_back((tile, column));
                }
            }
        }
        // A biome packet may have gone out to current viewers while
        // these initial columns were waiting on client batch credit.
        self.ready.retain(|(_, column)| {
            if !column.stale_biomes() {
                return true;
            }
            self.waiting.push_front(column.pos);
            false
        });
        if generate || next_tick {
            self.fill_pipeline(level, load, generate)?;
            self.order_jobs(center, outer);
        }
        if blocked {
            return Ok(0);
        }
        self.ready
            .make_contiguous()
            .sort_unstable_by_key(|(_, column)| distance(center, column.pos));
        Ok(self
            .send_limit
            .take(self.ready.len().min(self.quota as usize), send_rate))
    }

    fn fill_pipeline(&mut self, level: &Arc<World>, load: Load, generate: bool) -> io::Result<()> {
        let scan = if generate {
            self.waiting.len()
        } else {
            // The simulation loader owns generation in mounted worlds.
            // Look past unfinished tiles, with a bounded search each tick.
            self.waiting.len().min(96)
        };
        // Completed columns use the same per-player budget as queued tiles.
        while self.jobs.len() + self.ready.len().div_ceil(COLUMNS_PER_TILE) < MAX_IN_FLIGHT_JOBS {
            let available = |p| !self.jobs.iter().any(|job| job.wanted.contains(&p));
            let mut candidates = self
                .waiting
                .iter()
                .take(scan)
                .copied()
                .filter(|&p| available(p))
                .map(|p| load.tile(p))
                .filter(|tile| !self.jobs.iter().any(|job| job.center == *tile));
            let selected = if generate {
                candidates.next()
            } else {
                level.first_loaded_tile(candidates)
            };
            let Some(tile) = selected else {
                if !generate && self.jobs.is_empty() {
                    self.waiting.rotate_left(scan);
                }
                break;
            };
            let wanted = self
                .waiting
                .iter()
                .copied()
                .filter(|&p| load.tile(p) == tile && available(p))
                .collect();
            let Some(job) = level.request_terrain(tile, wanted, generate)? else {
                break;
            };
            self.jobs.push(job);
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(super) fn send_join_terrain(
        &mut self,
        chunks: &[Arc<crate::chunk::ChunkData>],
    ) -> io::Result<()> {
        // The foreground window already owns its columns. Send it as one
        // batch before player setup, independently of the outer loader's budget.
        self.relight(chunks)?;
        self.conn.flush_packets()?;
        self.stream_terrain()
    }

    pub(super) fn flush_biomes(&mut self) -> io::Result<()> {
        let current = self.world.biome_revision();
        if self.view.biome_revision == current {
            return Ok(());
        }
        if self.send_distance() != 0 {
            let changed = self
                .world
                .changed_biomes(self.tracking_view(), self.view.biome_revision);
            for batch in changed.chunks(512) {
                let data = crate::chunk_wire::biome_updates(
                    batch,
                    self.registry,
                    self.world.dimension().sections(),
                )?;
                self.conn.send(13, &data)?;
            }
        }
        self.view.biome_revision = current;
        Ok(())
    }

    pub(super) fn tracking_view(&self) -> world::TrackingView<'_> {
        self.stream
            .tracking(self.view.anchor(), self.send_distance())
    }

    pub(super) fn sent_chunk(&self, pos: ChunkPos) -> bool {
        self.send_distance() != 0
            && (world::visible(self.view.anchor(), pos) || self.stream.contains(pos))
    }

    /// A plugin can suppress sending entirely by requesting zero. Keep
    /// the owner subscription alive so resuming can publish a fresh view.
    pub(super) fn transition_send_distance(&mut self, radius: u8) -> io::Result<()> {
        if radius == 0 {
            self.stream.reset(self.conn, None)?;
            for pos in self.lights.keys() {
                self.conn.send(38, &pos.packed().to_be_bytes())?;
            }
            self.lights.clear();
            self.revisions.clear();
        } else {
            self.stream.relocate(self.conn, &self.view, radius)?;
            if self.lights.is_empty() {
                let chunks = world::grid(self.view.anchor())
                    .map(|p| self.view.chunk(p).expect("subscribed chunk"))
                    .collect::<Vec<_>>();
                self.relight(&chunks)?;
            }
        }
        Ok(())
    }

    pub(super) fn stream_terrain(&mut self) -> io::Result<()> {
        let Some(mounted) = self.worlds.and_then(|w| w.get(self.world.dimension())) else {
            return Ok(());
        };
        let radius = self.send_distance();
        if radius == 0 {
            return Ok(());
        }
        self.stream.relocate(self.conn, &self.view, radius)?;
        let count = self.stream.poll(
            &mounted.world,
            self.slot.tick(),
            self.delivery.send_rate,
            !self.world.staged_loading(),
        )?;
        if count > 0 {
            let controller = self.world.current_anti_xray();
            let bypass = self.anti_xray_bypass(controller.as_deref())?;
            let startup = match (&self.world.anti_xray, &controller) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            let load = self.view.load_bounds(radius);
            let mut snapshots = HashMap::new();
            self.conn.send(12, &[])?;
            for _ in 0..count {
                let (center, mut column) = self.stream.ready.pop_front().unwrap();
                if startup {
                    self.conn.send(46, &column.payload(self.world, bypass)?)?;
                } else {
                    let inputs = match snapshots.entry(center) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            entry.insert(self.world.terrain_snapshots(center)?)
                        }
                    };
                    self.send_reloaded_column(column.pos, inputs, controller.as_deref(), bypass)?;
                }
                column.stamp.release_outside(load);
                if self.stream.sent.insert(column.pos, column.stamp).is_none() {
                    self.stream.refresh.push_back(column.pos);
                }
            }
            self.conn.send(11, &[count as u8])?;
            self.stream.sent_batch();
            self.stream.quota -= count as f32;
        }
        self.refresh_fringe()
    }
}

#[cfg(test)]
mod tests;

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn streaming_join_sends_a_complete_batch_before_budget_and_waits_for_ack() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    let world = Arc::new(world);
    let settings = PlaySettings {
        chunk_delivery: crate::config::ChunkDelivery {
            load_rate: 1.,
            generate_rate: 1.,
            send_rate: 1.,
            concurrent_loads: 1,
            concurrent_generates: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let profile = Profile {
        name: "Joining".into(),
        id: [1; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let center = world.spawn().chunk();
    let (view, chunks) = world.watch_player(&slot, center, None)?;
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    conn.batch_play();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.send_join_terrain(&chunks)?;
    let transport::Transport::Memory(bytes) = session.conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
    assert_eq!(
        client.receive()?,
        Packet {
            id: 12,
            payload: vec![]
        }
    );
    for _ in world::grid(center) {
        assert_eq!(client.receive()?.id, 46);
    }
    let finished = client.receive()?;
    assert_eq!(finished.id, 11);
    assert_eq!(finished.payload, [world::grid(center).count() as u8]);

    let stream = &mut session.stream;
    stream.relocate(session.conn, &session.view, 6)?;
    assert_eq!(stream.pending, 1);
    assert_eq!(stream.limit, 1);
    assert_eq!(stream.poll(&world, 0, -1., true)?, 0);
    assert!(stream.jobs.is_empty());
    stream.acknowledged(2.);
    assert_eq!(stream.pending, 0);
    assert_eq!(stream.poll(&world, 1, -1., true)?, 0);
    assert!(!stream.jobs.is_empty());
    let deadline = Instant::now() + Duration::from_secs(20);
    for tick in 2.. {
        assert!(
            Instant::now() < deadline,
            "outer chunk jobs did not deliver"
        );
        let count = stream.poll(&world, tick, -1., true)?;
        assert!(count <= 2);
        if count != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    stream.sent_batch();
    stream.reset(session.conn, None)?;
    assert_eq!(stream.pending, 1);
    world.stop_streaming()?;
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
