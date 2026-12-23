//! Send distant terrain without expanding the synchronous interaction window.
//! Mirrors RegionizedPlayerChunkLoader.wantChunkSent and the client's chunk
//! batch feedback. No stream job can delay a foreground terrain handshake.
use super::*;
use crate::chunk::ChunkData;
use crate::play::roster::StreamDiagnostics;
use crate::protocol::PreparedFrame;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use world::streaming::{Column, Job, Limiter, Load, Stamp};

mod spectator;

pub(super) fn report_terrain_error(task: &str, error: &io::Error) {
    report_terrain_error_at(task, None, error);
}

pub(super) fn report_terrain_error_at(task: &str, pos: Option<ChunkPos>, error: &io::Error) {
    static LAST_WARNING: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST_WARNING.lock().unwrap();
    let now = Instant::now();
    if last.is_none_or(|previous| now.duration_since(previous) >= Duration::from_secs(5)) {
        *last = Some(now);
        drop(last);
        let location = pos.map_or_else(String::new, |p| format!(" at chunk ({}, {})", p.x, p.z));
        crate::util_runtime::eventlog::log_error(&format!(
            "[WARN] {task} failed{location}: {error}"
        ));
    }
}

fn retry_delay(attempt: u8) -> Duration {
    match attempt {
        1 => Duration::from_millis(250),
        2 => Duration::from_secs(1),
        3 => Duration::from_secs(2),
        _ => Duration::from_secs(5),
    }
}

fn record_failure(failures: &mut HashMap<ChunkPos, (u8, Instant)>, pos: ChunkPos) {
    let now = Instant::now();
    let (attempt, until) = failures.entry(pos).or_insert((0, now));
    *attempt = attempt.saturating_add(1);
    *until = now + retry_delay(*attempt);
}

pub(super) fn send_chunk_batch<'a>(
    conn: &mut Socket,
    frames: impl ExactSizeIterator<Item = &'a PreparedFrame>,
) -> io::Result<bool> {
    let count = frames.len();
    if count == 0 {
        return Ok(false);
    }
    let mut size = Vec::new();
    put_varint(&mut size, count);
    let start = conn.prepare(12, &[])?;
    let finish = conn.prepare(11, &size)?;
    conn.send_prepared(&start)?;
    for frame in frames {
        conn.send_prepared(frame)?;
    }
    conn.send_prepared(&finish)?;
    Ok(true)
}

const MAX_IN_FLIGHT_JOBS: usize = 48;
const MAX_BATCHES_PER_POLL: usize = 4;
const COLUMNS_PER_TILE: usize = 9;
const TILE_PROBE_INTERVAL: Duration = Duration::from_millis(4);

pub(super) fn delivery(settings: &PlaySettings) -> crate::config::ChunkDelivery {
    let mut delivery = settings.chunk_delivery;
    let Some(paper) = &settings.paper else {
        return delivery;
    };
    let document = &paper.global.loaded.document;
    let defaults = crate::config::ChunkDelivery::default();
    // Preserve explicit runtime overrides while recovering Paper's original
    // rates from values normalized by the legacy YAML loader.
    for (key, base, rate) in [
        ("player-max-chunk-send-rate", None, &mut delivery.send_rate),
        (
            "player-max-chunk-load-rate",
            Some(defaults.load_rate),
            &mut delivery.load_rate,
        ),
        (
            "player-max-chunk-generate-rate",
            Some(defaults.generate_rate),
            &mut delivery.generate_rate,
        ),
    ] {
        if let Some(configured) = document
            .get(&["chunk-loading-basic", key])
            .and_then(crate::paper_config_runtime::Node::as_f64)
            .filter(|rate| rate.is_finite())
        {
            let normalized = if configured <= 0. {
                10_000.
            } else {
                configured.clamp(1., 10_000.)
            };
            if base == Some(*rate) || *rate == normalized {
                *rate = configured;
            }
        }
    }
    for (key, limit) in [
        (
            "player-max-concurrent-chunk-loads",
            &mut delivery.concurrent_loads,
        ),
        (
            "player-max-concurrent-chunk-generates",
            &mut delivery.concurrent_generates,
        ),
    ] {
        if *limit == 0
            && let Some(configured) = document
                .get(&["chunk-loading-advanced", key])
                .and_then(crate::paper_config_runtime::Node::as_i32)
        {
            *limit = configured;
        }
    }
    delivery
}

pub(super) fn distance(center: ChunkPos, pos: ChunkPos) -> (u32, u64, ChunkPos) {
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

struct ChunkEvents {
    handler: PlayerChunkEvents,
    player: i32,
    world: crate::level::BuiltinDimension,
}

impl ChunkEvents {
    fn notify(&self, chunk: ChunkPos, loaded: bool) {
        (self.handler)(PlayerChunkEvent {
            player: self.player,
            world: self.world,
            chunk,
            loaded,
        });
    }
}

fn forget(conn: &mut Socket, pos: ChunkPos, events: Option<&ChunkEvents>) -> io::Result<()> {
    conn.send(38, &pos.packed().to_be_bytes())?;
    if let Some(events) = events {
        events.notify(pos, false);
    }
    Ok(())
}

pub(super) struct Stream {
    events: Option<ChunkEvents>,
    send_limit: Limiter,
    pub(super) fringe: world::streaming::Fringe,
    location: Option<(ChunkPos, u8, Load)>,
    sent: HashMap<ChunkPos, Stamp>,
    waiting: VecDeque<ChunkPos>,
    failures: HashMap<ChunkPos, (u8, Instant)>,
    light_failures: HashMap<ChunkPos, (u8, Instant)>,
    light_job: Option<Job>,
    last_delta_tick: Option<i64>,
    ready: VecDeque<(ChunkPos, Column)>,
    jobs: Vec<Job>,
    // Negotiated at login and retained across view resets.
    compression: Option<i32>,
    refill: bool,
    last_tick: Option<i64>,
    last_tile_probe: Option<Instant>,
    last_loaded_epoch: u64,
    rate: f32,
    quota: f32,
    pending: u32,
    limit: u32,
    blocked_since: Option<Instant>,
    last_stall_warn: Option<Instant>,
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            events: None,
            fringe: Default::default(),
            send_limit: Limiter::default(),
            location: None,
            sent: Default::default(),
            waiting: Default::default(),
            failures: Default::default(),
            light_failures: Default::default(),
            light_job: None,
            last_delta_tick: None,
            ready: Default::default(),
            jobs: Vec::new(),
            compression: None,
            refill: false,
            last_tick: None,
            last_tile_probe: None,
            last_loaded_epoch: 0,
            rate: 9.,
            quota: 0.,
            pending: 0,
            limit: 1,
            blocked_since: None,
            last_stall_warn: None,
        }
    }
}

impl Stream {
    pub(super) fn active(&self) -> bool {
        !self.jobs.is_empty()
            || self.light_job.is_some()
            || (self.pending < self.limit
                && (!self.ready.is_empty() || self.waiting.iter().any(|&pos| self.can_retry(pos))))
    }

    pub(super) fn joining(compression: i32) -> Self {
        Self {
            compression: (compression >= 0).then_some(compression),
            rate: 24.,
            quota: 24.,
            limit: 2,
            send_limit: Limiter::with_initial(64),
            ..Self::default()
        }
    }

    pub(super) fn acknowledged(&mut self, rate: f32) {
        if self.pending != 0 {
            self.pending -= 1;
            self.refill = true;
            self.rate = if rate.is_nan() {
                0.01
            } else {
                rate.clamp(0.01, 64.)
            };
            if self.pending == 0 {
                self.quota = self.quota.max(self.rate.min(24.)).max(1.);
            }
            self.limit = 10;
        }
        if self.pending < self.limit {
            self.blocked_since = None;
            self.last_stall_warn = None;
        }
    }

    pub(super) fn sent_batch(&mut self) {
        debug_assert!(self.pending < self.limit);
        self.pending += 1;
    }

    #[cfg(test)]
    pub(super) fn sent_columns(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.sent.keys().copied()
    }

    pub(super) fn set_events(
        &mut self,
        handler: Option<&PlayerChunkEvents>,
        player: i32,
        world: crate::level::BuiltinDimension,
    ) {
        self.events = handler.map(|handler| ChunkEvents {
            handler: handler.clone(),
            player,
            world,
        });
    }

    pub(super) fn set_dimension(&mut self, world: crate::level::BuiltinDimension) {
        if let Some(events) = &mut self.events {
            events.world = world;
        }
    }

    pub(super) fn forget(&self, conn: &mut Socket, pos: ChunkPos) -> io::Result<()> {
        forget(conn, pos, self.events.as_ref())
    }

    fn sent_outer(&mut self, pos: ChunkPos, stamp: Stamp) {
        self.sent.insert(pos, stamp);
        if let Some(events) = &self.events {
            events.notify(pos, true);
        }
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
            self.forget(conn, pos)?;
        }
        *self = Self {
            rate: self.rate,
            pending: self.pending,
            limit: self.limit,
            blocked_since: self.blocked_since,
            last_stall_warn: self.last_stall_warn,
            compression: self.compression,
            events: self.events.take(),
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
            // Promoted columns stay installed while the core takes over delivery.
            if !world::visible(center, p) {
                forget(conn, p, self.events.as_ref())?;
            }
        }
        for stamp in self.sent.values_mut() {
            stamp.release_outside(load);
        }
        self.failures.retain(|&pos, _| outer(pos));
        self.light_failures.retain(|&pos, _| outer(pos));
        self.ready.retain(|(_, column)| outer(column.pos));
        self.jobs
            .retain(|job| load.covers(job.center) && job.wanted.iter().copied().any(outer));
        self.ready
            .make_contiguous()
            .sort_unstable_by_key(|(_, column)| distance(center, column.pos));
        let r = i32::from(radius) + 1;
        let ready_pos: HashSet<_> = self.ready.iter().map(|(_, column)| column.pos).collect();
        let mut pending = Vec::new();
        for x in center.x - r..=center.x + r {
            for z in center.z - r..=center.z + r {
                let p = ChunkPos::new(x, z);
                if outer(p)
                    && self.sent.get(&p).is_none_or(|stamp| stamp.changed(p))
                    && !ready_pos.contains(&p)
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
            self.can_retry(p)
                && !self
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

    pub(super) fn promoted_revision(&self, pos: ChunkPos) -> Option<u64> {
        self.sent.get(&pos).map(Stamp::block_revision)
    }

    pub(super) fn tracking<'a>(
        &'a self,
        center: ChunkPos,
        radius: u8,
        core: &'a HashMap<ChunkPos, u64>,
    ) -> world::TrackingView<'a> {
        world::TrackingView {
            center,
            radius: i32::from(radius),
            core: Some(core),
            sent: Some(&self.sent),
        }
    }

    pub(super) fn contains(&self, pos: ChunkPos) -> bool {
        self.sent.contains_key(&pos)
    }

    fn can_retry(&self, pos: ChunkPos) -> bool {
        self.failures
            .get(&pos)
            .is_none_or(|&(_, until)| Instant::now() >= until)
    }

    fn retry_column(&mut self, pos: ChunkPos) {
        record_failure(&mut self.failures, pos);
        if !self.waiting.contains(&pos) {
            self.waiting.push_back(pos);
        }
        self.refill = true;
    }

    pub(super) fn batch_blocked(&mut self) -> bool {
        if self.pending >= self.limit {
            let since = *self.blocked_since.get_or_insert_with(Instant::now);
            let elapsed = since.elapsed();
            if elapsed >= Duration::from_secs(5)
                && self
                    .last_stall_warn
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
            {
                self.last_stall_warn = Some(Instant::now());
                crate::util_runtime::eventlog::log_error(&format!(
                    "[WARN] Chunk stream stalled waiting for batch ACK: pending={}/{} ready={} waiting={} jobs={} blocked={}s",
                    self.pending,
                    self.limit,
                    self.ready.len(),
                    self.waiting.len(),
                    self.jobs.len(),
                    elapsed.as_secs()
                ));
            }
            if elapsed >= Duration::from_secs(5) {
                self.pending = self.limit.saturating_sub(2);
                self.blocked_since = (self.pending >= self.limit).then(Instant::now);
                crate::util_runtime::eventlog::log_error(&format!(
                    "[WARN] Recovering stalled chunk batch window (pending -> {}/{})",
                    self.pending, self.limit
                ));
            }
        }
        let blocked = self.pending >= self.limit;
        if !blocked {
            self.blocked_since = None;
            self.last_stall_warn = None;
        }
        blocked
    }

    fn poll(
        &mut self,
        level: &Arc<World>,
        tick: i64,
        send_rate: f64,
        generate: bool,
    ) -> io::Result<usize> {
        if self.location.is_none() {
            return Ok(0);
        }
        let blocked = self.batch_blocked();
        let next_tick = self.last_tick != Some(tick);
        if next_tick {
            self.last_tick = Some(tick);
            if !blocked {
                self.quota = (self.quota + self.rate).min(self.rate.max(1.).max(self.quota));
            }
        }
        self.poll_pipeline(level, generate, next_tick, blocked)?;
        if blocked {
            return Ok(0);
        }
        Ok(self.next_batch_count(send_rate))
    }

    fn prewarm_pipeline(&mut self, level: &Arc<World>, generate: bool) -> io::Result<()> {
        // Preparation needs neither an ACK nor send credit.
        self.poll_pipeline(level, generate, false, false)
    }

    fn poll_pipeline(
        &mut self,
        level: &Arc<World>,
        generate: bool,
        next_tick: bool,
        blocked: bool,
    ) -> io::Result<()> {
        let Some((center, radius, load)) = self.location else {
            return Ok(());
        };
        let outer =
            |pos| load.covers(pos) && visible(center, pos, radius) && !world::visible(center, pos);
        if !generate {
            self.jobs.retain(|job| !job.generate);
        }
        let mut progressed = false;
        let mut ready_pos = None;
        let mut received = HashSet::new();
        let mut index = 0;
        while index < self.jobs.len() {
            let result = self.jobs[index].poll();
            if matches!(result, Ok(None)) {
                index += 1;
                continue;
            }
            let job = self.jobs.swap_remove(index);
            let columns = match result {
                Ok(Some(columns)) => columns,
                Err(error) => {
                    report_terrain_error_at(
                        "Preparing outer terrain tile",
                        Some(job.center),
                        &error,
                    );
                    for pos in job.wanted.iter().copied().filter(|&p| outer(p)) {
                        self.retry_column(pos);
                    }
                    continue;
                }
                Ok(None) => unreachable!(),
            };
            progressed |= !columns.is_empty();
            for column in columns {
                if !outer(column.pos) {
                    continue;
                }
                if let Some(error) = column.encoding_error() {
                    report_terrain_error_at(
                        "Encoding outer terrain column",
                        Some(column.pos),
                        error,
                    );
                    self.retry_column(column.pos);
                    continue;
                }
                if self
                    .sent
                    .get(&column.pos)
                    .is_none_or(|stamp| stamp.changed(column.pos))
                    && ready_pos
                        .get_or_insert_with(|| {
                            self.ready
                                .iter()
                                .map(|(_, ready)| ready.pos)
                                .collect::<HashSet<_>>()
                        })
                        .insert(column.pos)
                {
                    received.insert(column.pos);
                    self.ready.push_back((job.center, column));
                }
            }
        }
        if !received.is_empty() {
            self.waiting.retain(|p| !received.contains(p));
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
        let loaded_epoch = if generate {
            self.last_loaded_epoch
        } else {
            level.loaded_tiles_epoch()
        };
        let fill = if generate {
            !blocked
        } else {
            next_tick
                || progressed
                || refill
                || (!self.waiting.is_empty()
                    && (loaded_epoch != self.last_loaded_epoch
                        || self
                            .last_tile_probe
                            .is_none_or(|t| t.elapsed() >= TILE_PROBE_INTERVAL)))
        };
        if fill {
            self.last_loaded_epoch = loaded_epoch;
            self.fill_pipeline(level, load, generate)?;
        }
        Ok(())
    }

    fn next_batch_count(&mut self, send_rate: f64) -> usize {
        if self.batch_blocked() || send_rate == 0. {
            return 0;
        }
        if send_rate < 0. {
            return self.ready.len().min(self.rate.max(1.) as usize);
        }
        self.send_limit
            .take_send(self.ready.len().min(self.quota as usize), send_rate)
    }

    fn collect_changes(&mut self, level: &World, tick: i64) -> Vec<world::Change> {
        if self.last_delta_tick == Some(tick) {
            return Vec::new();
        }
        self.last_delta_tick = Some(tick);
        let now = Instant::now();
        let mut edits = Vec::new();
        let mut stale = Vec::new();
        let mut queued = None;
        for (&pos, stamp) in &mut self.sent {
            if let Some((_, _, load)) = self.location {
                stamp.attach_core_tile(level, load, pos);
            }
            match stamp.deltas(pos) {
                Some(changes) => edits.extend(changes),
                None if self
                    .failures
                    .get(&pos)
                    .is_none_or(|&(_, until)| until <= now) =>
                {
                    let (waiting_set, ready_set) = queued.get_or_insert_with(|| {
                        (
                            self.waiting.iter().copied().collect::<HashSet<_>>(),
                            self.ready
                                .iter()
                                .map(|(_, column)| column.pos)
                                .collect::<HashSet<_>>(),
                        )
                    });
                    if !waiting_set.contains(&pos) && !ready_set.contains(&pos) {
                        stale.push(pos);
                    }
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

    fn poll_light(&mut self, world: &Arc<World>, tick: i64) -> Vec<Column> {
        if !self.waiting.is_empty() || !self.jobs.is_empty() || !self.ready.is_empty() {
            self.light_job = None;
            return Vec::new();
        }
        if let Some(job) = &self.light_job {
            let columns = match job.poll() {
                Ok(None) => return Vec::new(),
                Ok(Some(columns)) => columns,
                Err(error) => {
                    report_terrain_error_at("Preparing outer light", Some(job.center), &error);
                    for &pos in job.wanted.iter() {
                        record_failure(&mut self.light_failures, pos);
                    }
                    Vec::new()
                }
            };
            self.light_job = None;
            return columns
                .into_iter()
                .filter(|column| {
                    let sent = !column.stale_biomes()
                        && self
                            .sent
                            .get_mut(&column.pos)
                            .is_some_and(|stamp| stamp.sent_light(&column.stamp, tick));
                    if sent {
                        self.light_failures.remove(&column.pos);
                    }
                    sent
                })
                .collect();
        }
        let now = Instant::now();
        let due = |pos, stamp: &Stamp| {
            self.light_failures
                .get(&pos)
                .is_none_or(|&(_, until)| until <= now)
                .then(|| stamp.light_due(pos, tick))
                .flatten()
        };
        if let Some(tile) = self.sent.iter().find_map(|(&pos, stamp)| due(pos, stamp)) {
            let wanted: Vec<_> = self
                .sent
                .iter()
                .filter_map(|(&pos, stamp)| (due(pos, stamp) == Some(tile)).then_some(pos))
                .collect();
            match world.request_outer_light(tile, wanted.clone()) {
                Ok(job) => self.light_job = job,
                Err(error) => {
                    report_terrain_error_at("Queueing outer light", Some(tile), &error);
                    for pos in wanted {
                        record_failure(&mut self.light_failures, pos);
                    }
                }
            }
        }
        Vec::new()
    }

    fn fill_pipeline(&mut self, level: &Arc<World>, load: Load, generate: bool) -> io::Result<()> {
        self.last_tile_probe = Some(Instant::now());
        // Completed columns use the same per-player budget as queued tiles.
        let slots = MAX_IN_FLIGHT_JOBS
            .saturating_sub(self.jobs.len() + self.ready.len().div_ceil(COLUMNS_PER_TILE));
        if slots == 0 || self.waiting.is_empty() {
            return Ok(());
        }
        let active: HashSet<_> = self.jobs.iter().map(|job| job.center).collect();
        let claimed: HashSet<_> = self.jobs.iter().flat_map(|job| job.wanted.iter()).collect();
        let mut seen = active;
        let available = |&p: &ChunkPos| !claimed.contains(&p) && self.can_retry(p);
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
            let columns = wanted.remove(&tile).unwrap();
            match level.request_stream_terrain(tile, columns.clone(), generate, self.compression) {
                Ok(Some(job)) => self.jobs.push(job),
                Ok(None) => break,
                Err(error) => {
                    report_terrain_error_at("Queueing outer terrain", Some(tile), &error);
                    for pos in columns {
                        self.retry_column(pos);
                    }
                }
            }
        }
        Ok(())
    }
}

fn join_batches(
    center: ChunkPos,
    chunks: &[Arc<ChunkData>],
) -> (Vec<Arc<ChunkData>>, Vec<Arc<ChunkData>>) {
    let mut sorted = chunks.to_vec();
    sorted.sort_unstable_by_key(|c| distance(center, c.pos()));
    let outer = sorted.split_off(sorted.partition_point(|c| distance(center, c.pos()).0 <= 1));
    (sorted, outer)
}

impl Session<'_> {
    pub(super) fn stream_active(&self) -> bool {
        self.send_distance() != 0 && self.stream.active()
    }

    pub(super) fn stream_prewarming(&self) -> bool {
        self.send_distance() != 0
            && (!self.stream.waiting.is_empty() || !self.stream.jobs.is_empty())
            && self.stream.ready.len().div_ceil(COLUMNS_PER_TILE) < MAX_IN_FLIGHT_JOBS
    }

    pub(super) fn prewarm_stream_terrain(&mut self) -> io::Result<()> {
        let Some(mounted) = self.worlds.and_then(|w| w.get(self.world.dimension())) else {
            return Ok(());
        };
        let radius = self.send_distance();
        if radius != 0 {
            self.stream.relocate(self.conn, &self.view, radius)?;
            self.stream
                .prewarm_pipeline(&mounted.world, !self.world.staged_loading())?;
            self.publish_stream_diagnostics();
        }
        Ok(())
    }

    pub(super) fn send_join_terrain(&mut self, chunks: &[Arc<ChunkData>]) -> io::Result<()> {
        if self.send_distance() != 0 {
            // Both batches need the same complete light and anti-xray halo.
            let inputs = self.light_inputs(chunks);
            let (inner, outer) = join_batches(self.view.anchor(), chunks);
            for batch in [inner, outer] {
                if !batch.is_empty() {
                    self.send_lights(&batch, &inputs, false)?;
                    self.conn.flush_packets()?;
                }
            }
        }
        self.publish_stream_diagnostics();
        Ok(())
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
            .tracking(self.view.anchor(), self.send_distance(), &self.revisions)
    }

    pub(super) fn refresh_plugin_chunk(&mut self, pos: ChunkPos) {
        if self.revisions.contains_key(&pos) {
            self.core_refresh.insert(pos);
        } else if let Some(stamp) = self.stream.sent.get_mut(&pos) {
            stamp.invalidate();
        }
    }

    pub(super) fn sent_chunk(&self, pos: ChunkPos) -> bool {
        self.send_distance() != 0
            && (self.revisions.contains_key(&pos) || self.stream.contains(pos))
    }

    /// A plugin can suppress sending entirely by requesting zero. Keep
    /// the owner subscription alive so resuming can publish a fresh view.
    pub(super) fn transition_send_distance(&mut self, radius: u8) -> io::Result<()> {
        if radius == 0 {
            self.stream.reset(self.conn, None)?;
            for pos in self.revisions.keys() {
                self.stream.forget(self.conn, *pos)?;
            }
            self.lights.clear();
            self.revisions.clear();
            self.core_refresh.clear();
            self.core_retry_at = None;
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
        let result = self.deliver_stream_terrain();
        self.publish_stream_diagnostics();
        result
    }

    fn publish_stream_diagnostics(&self) {
        let center = self.view.anchor();
        self.slot.publish_stream_diagnostics(StreamDiagnostics {
            chunk_x: center.x,
            chunk_z: center.z,
            sent: self.stream.sent.len(),
            waiting: self.stream.waiting.len(),
            jobs: self.stream.jobs.len(),
            ready: self.stream.ready.len(),
            pending: self.stream.pending,
            limit: self.stream.limit,
            blocked_secs: self
                .stream
                .blocked_since
                .map_or(0, |since| since.elapsed().as_secs()),
            failed: self.stream.failures.len() + self.stream.light_failures.len(),
        });
    }

    fn deliver_stream_terrain(&mut self) -> io::Result<()> {
        let Some(mounted) = self.worlds.and_then(|w| w.get(self.world.dimension())) else {
            return Ok(());
        };
        let radius = self.send_distance();
        if radius == 0 {
            return Ok(());
        }
        self.stream.relocate(self.conn, &self.view, radius)?;
        // Give deferred terrain under the player first use of a renewed slot.
        if !self.core_refresh.is_empty() && !self.stream.batch_blocked() {
            let core: Vec<_> = world::grid(self.view.anchor())
                .filter_map(|pos| self.view.chunk(pos))
                .collect();
            self.refresh_core(&core)?;
        }
        let tick = self.slot.tick();
        let mut stale = HashSet::new();
        for change in self.stream.collect_changes(self.world, tick) {
            let pos = ChunkPos::new(change.pos[0] >> 4, change.pos[2] >> 4);
            if stale.contains(&pos) {
                continue;
            }
            match prepare_block_change(self.conn, self.registry, change) {
                Ok(frames) => {
                    for frame in &frames {
                        self.conn.send_prepared(frame)?;
                    }
                }
                Err(error) => {
                    report_terrain_error_at("Preparing outer block update", Some(pos), &error);
                    stale.insert(pos);
                    self.stream.sent.get_mut(&pos).unwrap().invalidate();
                }
            }
        }
        let send_rate = self.delivery.send_rate;
        let first_count = self.stream.poll(
            &mounted.world,
            tick,
            send_rate,
            !self.world.staged_loading(),
        )?;
        if first_count > 0 {
            let controller = self.world.current_anti_xray();
            let bypass = self.anti_xray_bypass(controller.as_deref());
            let startup = match (&self.world.anti_xray, &controller) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            let load = self.view.load_bounds(radius);
            let mut snapshots = HashMap::new();
            let max_batches = if send_rate < 0. {
                MAX_BATCHES_PER_POLL
            } else {
                1
            };
            for batch in 0..max_batches {
                let count = if batch == 0 {
                    first_count
                } else {
                    self.stream.next_batch_count(send_rate)
                };
                if count == 0 {
                    break;
                }
                let mut prepared = Vec::with_capacity(count);
                for _ in 0..count {
                    let (center, mut column) = self.stream.ready.pop_front().unwrap();
                    let pos = column.pos;
                    let frame = (|| {
                        let bypass = *bypass
                            .as_ref()
                            .map_err(|error| io::Error::new(error.kind(), error.to_string()))?;
                        if startup {
                            return column.prepare_chunk(self.world, bypass, self.conn.compression());
                        }
                        let inputs = snapshots
                            .entry(center)
                            .or_insert_with(|| self.world.terrain_snapshots(center))
                            .as_ref()
                            .map_err(|error| io::Error::new(error.kind(), error.to_string()))?;
                        let (frame, revision) = self.prepare_reloaded_column(
                            pos,
                            inputs,
                            controller.as_deref(),
                            bypass,
                        )?;
                        column.stamp.set_block_revision(revision);
                        Ok(frame)
                    })();
                    match frame {
                        Ok(frame) => {
                            column.stamp.release_outside(load);
                            prepared.push((column, frame));
                        }
                        Err(error) => {
                            report_terrain_error_at(
                                "Preparing outer chunk frame",
                                Some(pos),
                                &error,
                            );
                            self.stream.retry_column(pos);
                        }
                    }
                }
                if send_chunk_batch(self.conn, prepared.iter().map(|(_, frame)| frame.as_ref()))? {
                    self.stream.sent_batch();
                    self.stream.refill = true;
                    if send_rate >= 0. {
                        self.stream.quota -= prepared.len() as f32;
                    }
                    for (column, _) in prepared {
                        self.stream.failures.remove(&column.pos);
                        self.stream.light_failures.remove(&column.pos);
                        self.stream.sent_outer(column.pos, column.stamp);
                    }
                }
            }
        }
        for column in self.stream.poll_light(&mounted.world, tick) {
            self.conn.send(49, &column.payload(self.world, false)?)?;
        }
        self.refresh_fringe()
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn stream_active_false_when_blocked_without_jobs() {
        let pos = ChunkPos::new(4, 0);
        let mut stream = Stream::default();
        stream.waiting.push_back(pos);
        assert!(stream.active());
        stream.sent_batch();
        assert!(!stream.active());

        let (job, _reply) = Job::test_channel(pos, vec![pos]);
        stream.jobs.push(job);
        assert!(stream.active());
        stream.jobs.clear();
        stream.acknowledged(1.);
        assert!(stream.active());
    }

    #[test]
    fn stream_recovers_after_backoff_without_permanent_blacklist() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let world = Arc::new(world);
        let center = ChunkPos::new(0, 0);
        let pos = ChunkPos::new(4, 0);
        let (view, _) = world.watch(center)?;
        let load = view.load_bounds(8);
        let mut stream = Stream::default();

        for (index, millis) in [250, 1_000, 2_000, 5_000, 5_000].into_iter().enumerate() {
            let before = Instant::now();
            stream.retry_column(pos);
            let (attempt, until) = stream.failures[&pos];
            assert_eq!(usize::from(attempt), index + 1);
            assert!(until >= before + Duration::from_millis(millis));
            assert_eq!(stream.waiting.iter().copied().collect::<Vec<_>>(), [pos]);
            stream.failures.get_mut(&pos).unwrap().1 = Instant::now() + Duration::from_secs(60);
            stream.fill_pipeline(&world, load, true)?;
            assert!(stream.jobs.is_empty());
            assert!(!stream.active());
            stream.failures.get_mut(&pos).unwrap().1 = Instant::now();
            assert!(stream.active());
        }
        stream.fill_pipeline(&world, load, true)?;
        assert_eq!(stream.jobs.len(), 1);
        assert!(stream.jobs[0].wanted.contains(&pos));
        drop((stream, view));
        world.stop_streaming()?;
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn stream_ack_stall_recovery_decays_pending() {
        for (pending, limit, expected) in [(25, 10, 8), (2, 2, 0), (1, 1, 0)] {
            let mut stream = Stream {
                pending,
                limit,
                ..Stream::default()
            };
            assert!(stream.batch_blocked());
            assert_eq!(stream.pending, pending);
            stream.blocked_since = Instant::now().checked_sub(Duration::from_secs(5));
            assert!(!stream.batch_blocked());
            assert_eq!(stream.pending, expected);
            assert!(stream.blocked_since.is_none());
            assert!(stream.last_stall_warn.is_none());
        }
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn streaming_join_sends_a_complete_batch_before_budget_and_waits_for_ack() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    let world = Arc::new(world);
    let settings = PlaySettings {
        threshold: 256,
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
    conn.set_compression(settings.threshold);
    conn.batch_play();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.send_join_terrain(&chunks)?;
    let transport::Transport::Memory(bytes) = session.conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
    client.set_compression(settings.threshold);
    for (ring, size) in [(1, 9), (2, 16)] {
        assert_eq!(
            client.receive()?,
            Packet {
                id: 12,
                payload: vec![]
            }
        );
        let mut previous = None;
        for i in 0..size {
            let chunk = client.receive()?;
            assert_eq!(chunk.id, 46);
            let pos = ChunkPos::new(
                i32::from_be_bytes(chunk.payload[..4].try_into().unwrap()),
                i32::from_be_bytes(chunk.payload[4..8].try_into().unwrap()),
            );
            let key = distance(center, pos);
            if ring == 1 && i == 0 {
                assert_eq!(pos, center);
            } else {
                assert_eq!(key.0, ring);
            }
            assert!(previous < Some(key));
            previous = Some(key);
        }
        assert_eq!(
            client.receive()?,
            Packet {
                id: 11,
                payload: vec![size]
            }
        );
    }
    assert_eq!(session.lights.len(), 25);
    assert_eq!(session.revisions.len(), 25);
    let stream = &mut session.stream;
    stream.relocate(session.conn, &session.view, 6)?;
    assert_eq!((stream.pending, stream.limit), (2, 2));
    assert_eq!(stream.poll(&world, 0, -1., true)?, 0);
    assert!(stream.jobs.is_empty());
    stream.acknowledged(2.);
    assert_eq!((stream.pending, stream.limit), (1, 10));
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
    assert_eq!(stream.pending, 2);

    let pos = [center.x * 16, 100, center.z * 16];
    let stone = BlockState::new("minecraft:stone");
    let air = BlockState::new("minecraft:air");
    let (new, later) = if session.view.block(pos).as_ref() == Some(&stone) {
        (air, stone)
    } else {
        (stone, air)
    };
    session.conn.flush_packets()?;
    let transport::Transport::Memory(bytes) = session.conn.stream() else {
        unreachable!()
    };
    let start = bytes.get_ref().len();
    // Model a missing delivery revision while the watcher continues publishing.
    session.revisions.remove(&center);
    world.edit(&session.view, pos, Some(new))?;
    session.flush()?;
    assert!(session.core_refresh.is_empty());
    assert_eq!(
        session.revisions[&center],
        session.view.chunk(center).unwrap().block_revision()
    );
    session.conn.flush_packets()?;
    let transport::Transport::Memory(bytes) = session.conn.stream() else {
        unreachable!()
    };
    let next = bytes.get_ref().len();
    let mut client = Connection::new(io::Cursor::new(bytes.get_ref()[start..].to_vec()));
    client.set_compression(settings.threshold);
    assert_eq!(client.receive()?.id, 12);
    assert_eq!(client.receive()?.id, 46);
    assert_eq!(
        client.receive()?,
        Packet {
            id: 11,
            payload: vec![1]
        }
    );

    world.edit(&session.view, pos, Some(later))?;
    session.flush()?;
    session.conn.flush_packets()?;
    let transport::Transport::Memory(bytes) = session.conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(io::Cursor::new(bytes.get_ref()[next..].to_vec()));
    client.set_compression(settings.threshold);
    assert_eq!(client.receive()?.id, 8);
    world.stop_streaming()?;
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn paper_chunk_delivery_loads_all_four_admission_settings() -> io::Result<()> {
    let paper = crate::config::PaperConfig::from_yaml(
        "_version: 31\nchunk-loading-basic:\n  player-max-chunk-load-rate: 7.5\n  player-max-chunk-generate-rate: 2.25\nchunk-loading-advanced:\n  player-max-concurrent-chunk-loads: 3\n  player-max-concurrent-chunk-generates: 1\n",
        "",
        Default::default(),
        &mut crate::paper_config_runtime::migrations::ServerProperties::new(),
        None,
    )?;
    let settings = PlaySettings {
        paper: Some(Arc::new(paper)),
        ..Default::default()
    };
    let delivery = delivery(&settings);
    assert_eq!((delivery.load_rate, delivery.generate_rate), (7.5, 2.25));
    assert_eq!(
        (delivery.concurrent_loads, delivery.concurrent_generates),
        (3, 1)
    );
    Ok(())
}
