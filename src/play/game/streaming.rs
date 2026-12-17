//! Send distant terrain without expanding the synchronous interaction window.
//! Mirrors RegionizedPlayerChunkLoader.wantChunkSent and the client's chunk
//! batch feedback. No stream job can delay a foreground terrain handshake.
use super::*;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use world::streaming::{Column, Job, Limiter, Load, Stamp};

mod spectator;

const MAX_IN_FLIGHT_JOBS: usize = 24;
const COLUMNS_PER_TILE: usize = 9;

pub(super) fn delivery(settings: &PlaySettings) -> crate::config::ChunkDelivery {
    let mut delivery = settings.chunk_delivery;
    // The legacy delivery loader normalizes negative rates to 10,000.
    // The Paper document retains the explicit send setting.
    let configured_rate = settings.paper.as_ref().and_then(|paper| {
        paper
            .global
            .loaded
            .document
            .get(&["chunk-loading-basic", "player-max-chunk-send-rate"])
            .and_then(crate::paper_config_runtime::Node::as_f64)
    });
    if let Some(rate) = configured_rate {
        let normalized = if rate <= 0. {
            10_000.
        } else {
            rate.clamp(1., 10_000.)
        };
        if delivery.send_rate != normalized {
            return delivery;
        }
        delivery.send_rate = rate;
    }
    delivery
}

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
    light_job: Option<Job>,
    last_delta_tick: Option<i64>,
    ready: VecDeque<(ChunkPos, Column)>,
    jobs: Vec<Job>,
    // Negotiated at login and retained across view resets.
    compression: Option<i32>,
    refill: bool,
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
            light_job: None,
            last_delta_tick: None,
            ready: Default::default(),
            jobs: Vec::new(),
            compression: None,
            refill: false,
            last_tick: None,
            rate: 9.,
            quota: 0.,
            pending: 0,
            limit: 1,
        }
    }
}

impl Stream {
    pub(super) fn active(&self) -> bool {
        !self.waiting.is_empty()
            || !self.jobs.is_empty()
            || !self.ready.is_empty()
            || self.light_job.is_some()
    }

    pub(super) fn joining(compression: i32) -> Self {
        Self {
            compression: (compression >= 0).then_some(compression),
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
            compression: self.compression,
            ..Self::default()
        };
        Ok(())
    }

    pub(super) fn retain_core_column(
        &mut self,
        center: ChunkPos,
        old: ChunkPos,
        radius: u8,
        stamp: Stamp,
    ) -> bool {
        if !visible(center, old, radius) {
            return false;
        }
        self.sent.insert(old, stamp);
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
        self.jobs
            .retain(|job| load.covers(job.center) && job.wanted.iter().copied().any(outer));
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
        let priority = |pos| {
            let (ring, squared, _) = distance(center, pos);
            (ring, squared)
        };
        let job_priority = |job: &Job| {
            job.wanted
                .iter()
                .copied()
                .filter(|&p| outer(p))
                .map(priority)
                .min()
                .unwrap()
        };
        self.jobs.sort_by_cached_key(job_priority);
        if let Some(near) = pending.iter().copied().find(|&p| {
            !self
                .jobs
                .iter()
                .any(|job| job.center == load.tile(p) || job.wanted.contains(&p))
        }) {
            while self.jobs.len() > MAX_IN_FLIGHT_JOBS / 2
                && job_priority(self.jobs.last().unwrap()) > priority(near)
            {
                self.jobs.pop();
            }
        }
        self.waiting = pending.into();
        self.light_job = None;
        self.location = Some((center, radius, load));
        self.refill = true;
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
        let next_tick = self.last_tick != Some(tick);
        if next_tick {
            self.last_tick = Some(tick);
            if !blocked {
                self.quota = (self.quota + self.rate).min(self.rate.max(1.));
            }
        }
        let mut progressed = false;
        let mut index = 0;
        while index < self.jobs.len() {
            let Some(columns) = self.jobs[index].poll()? else {
                index += 1;
                continue;
            };
            let tile = self.jobs.swap_remove(index).center;
            progressed |= !columns.is_empty();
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
        let mut requeued = false;
        self.ready.retain(|(_, column)| {
            if !column.stale_biomes() {
                return true;
            }
            self.waiting.push_back(column.pos);
            requeued = true;
            false
        });
        if requeued {
            self.waiting
                .make_contiguous()
                .sort_unstable_by_key(|&p| distance(center, p));
        }
        if progressed {
            self.ready
                .make_contiguous()
                .sort_unstable_by_key(|(_, column)| distance(center, column.pos));
        }
        let refill = std::mem::take(&mut self.refill);
        if (generate && !blocked) || (!generate && (next_tick || progressed || refill)) {
            self.fill_pipeline(level, load, generate)?;
        }
        if blocked {
            return Ok(0);
        }
        if send_rate < 0. {
            return Ok(self.ready.len().min(self.rate.max(1.) as usize));
        }
        Ok(self
            .send_limit
            .take_send(self.ready.len().min(self.quota as usize), send_rate))
    }

    fn collect_changes(&mut self, level: &World, tick: i64) -> Vec<world::Change> {
        if self.last_delta_tick == Some(tick) {
            return Vec::new();
        }
        self.last_delta_tick = Some(tick);
        let mut edits = Vec::new();
        let mut stale = Vec::new();
        for (&pos, stamp) in &mut self.sent {
            if let Some((_, _, load)) = self.location {
                stamp.attach_core_tile(level, load, pos);
            }
            match stamp.deltas(pos) {
                Some(changes) => edits.extend(changes),
                None if !self.waiting.contains(&pos)
                    && !self.ready.iter().any(|(_, column)| column.pos == pos) =>
                {
                    stale.push(pos);
                }
                None => {}
            }
        }
        if !stale.is_empty() {
            self.waiting.extend(stale);
            if let Some((center, _, _)) = self.location {
                self.waiting
                    .make_contiguous()
                    .sort_unstable_by_key(|&pos| distance(center, pos));
            }
        }
        edits
    }

    fn poll_light(&mut self, world: &Arc<World>, tick: i64) -> io::Result<Vec<Column>> {
        if !self.waiting.is_empty() || !self.jobs.is_empty() || !self.ready.is_empty() {
            self.light_job = None;
            return Ok(Vec::new());
        }
        if let Some(job) = &self.light_job {
            let Some(columns) = job.poll()? else {
                return Ok(Vec::new());
            };
            self.light_job = None;
            return Ok(columns
                .into_iter()
                .filter(|column| {
                    !column.stale_biomes()
                        && self
                            .sent
                            .get_mut(&column.pos)
                            .is_some_and(|stamp| stamp.sent_light(&column.stamp, tick))
                })
                .collect());
        }
        if let Some(tile) = self
            .sent
            .iter()
            .find_map(|(&pos, stamp)| stamp.light_due(pos, tick))
        {
            let wanted = self
                .sent
                .iter()
                .filter_map(|(&pos, stamp)| {
                    (stamp.light_due(pos, tick) == Some(tile)).then_some(pos)
                })
                .collect();
            self.light_job = world.request_outer_light(tile, wanted)?;
        }
        Ok(Vec::new())
    }

    fn fill_pipeline(&mut self, level: &Arc<World>, load: Load, generate: bool) -> io::Result<()> {
        // Completed columns use the same per-player budget as queued tiles.
        let slots = MAX_IN_FLIGHT_JOBS
            .saturating_sub(self.jobs.len() + self.ready.len().div_ceil(COLUMNS_PER_TILE));
        if slots == 0 || self.waiting.is_empty() {
            return Ok(());
        }
        let active: HashSet<_> = self.jobs.iter().map(|job| job.center).collect();
        let claimed: HashSet<_> = self.jobs.iter().flat_map(|job| job.wanted.iter()).collect();
        let mut seen = active;
        let available = |p| !claimed.contains(p);
        let mut candidates = self
            .waiting
            .iter()
            .filter(|&p| available(p))
            .map(|&p| load.tile(p))
            .filter(|&center| seen.insert(center));
        let mut selected = Vec::with_capacity(slots);
        for _ in 0..slots {
            let next = if generate {
                candidates.next()
            } else {
                level.first_loaded_tile(candidates.by_ref())
            };
            let Some(tile) = next else {
                break;
            };
            selected.push(tile);
        }
        if selected.is_empty() {
            return Ok(());
        }
        let mut wanted: HashMap<_, Vec<_>> =
            selected.iter().map(|&tile| (tile, Vec::new())).collect();
        for &pos in self.waiting.iter().filter(|&p| available(p)) {
            if let Some(columns) = wanted.get_mut(&load.tile(pos)) {
                columns.push(pos);
            }
        }
        for tile in selected {
            let Some(job) = level.request_stream_terrain(
                tile,
                wanted.remove(&tile).unwrap(),
                generate,
                self.compression,
            )?
            else {
                break;
            };
            self.jobs.push(job);
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(super) fn stream_active(&self) -> bool {
        self.send_distance() != 0 && self.stream.active()
    }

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
        let tick = self.slot.tick();
        for change in self.stream.collect_changes(self.world, tick) {
            send_block_change(self.conn, self.registry, change, |pos| {
                self.world.resident_column(pos)
            })?;
        }
        let count = self.stream.poll(
            &mounted.world,
            tick,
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
                    if let Some(frame) = column.prepared_frame() {
                        self.conn.send_prepared(frame)?;
                    } else {
                        self.conn.send(46, &column.payload(self.world, bypass)?)?;
                    }
                } else {
                    let inputs = match snapshots.entry(center) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            entry.insert(self.world.terrain_snapshots(center)?)
                        }
                    };
                    self.send_reloaded_column(column.pos, inputs, controller.as_deref(), bypass)?;
                    if let Some(chunk) = inputs.iter().find(|chunk| chunk.pos() == column.pos) {
                        column.stamp.set_block_revision(chunk);
                    }
                }
                column.stamp.release_outside(load);
                self.stream.sent.insert(column.pos, column.stamp);
            }
            self.conn.send(11, &[count as u8])?;
            self.stream.sent_batch();
            self.stream.refill = true;
            if self.delivery.send_rate >= 0. {
                self.stream.quota -= count as f32;
            }
        }
        for column in self.stream.poll_light(&mounted.world, tick)? {
            self.conn.send(49, &column.payload(self.world, false)?)?;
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
