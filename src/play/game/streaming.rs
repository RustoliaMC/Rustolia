//! Send distant terrain without expanding the synchronous interaction window.
//! Mirrors RegionizedPlayerChunkLoader.wantChunkSent and the client's chunk
//! batch feedback. No stream job can delay a foreground terrain handshake.
use super::*;
use std::collections::{BTreeSet, HashMap, VecDeque};
use world::streaming::{Column, Job, Limiter, Load, Stamp};

mod spectator;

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
    job: Option<Job>,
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
            job: None,
            last_tick: None,
            rate: 9.,
            quota: 0.,
            pending: 0,
            limit: 1,
        }
    }
}

impl Stream {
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
        let rate = self.rate;
        *self = Self {
            rate,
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
        if self.job.as_ref().is_some_and(|job| {
            !load.contains(job.center) || !visible(center, job.center, radius + 2)
        }) {
            self.job = None;
        }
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
        pending.sort_unstable_by_key(|p| {
            let x = p.x.abs_diff(center.x);
            let z = p.z.abs_diff(center.z);
            (x + z, x.max(z), p.z, p.x)
        });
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
        let tile = |p| load.tile(p);
        if !generate && self.job.as_ref().is_some_and(|job| job.generate) {
            self.job = None;
        }
        if self.pending >= self.limit {
            return Ok(0);
        }
        let next_tick = self.last_tick != Some(tick);
        if next_tick {
            self.last_tick = Some(tick);
            self.quota = (self.quota + self.rate).min(self.rate.max(1.));
            // Tile revisions include edits in adjacent light columns.
            if (self.waiting.is_empty() || !generate) && self.ready.is_empty() && self.job.is_none()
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
        if let Some(job) = &self.job
            && let Some(columns) = job.poll()?
        {
            let tile = job.center;
            self.job = None;
            for column in columns {
                if visible(center, column.pos, radius) && !world::visible(center, column.pos) {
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
        if self.ready.len() < 9 && self.job.is_none() && !self.waiting.is_empty() {
            let selected = if generate {
                self.waiting.front().copied().map(tile)
            } else if next_tick {
                // Unfinished or absent terrain must not block ready columns
                // farther down the queue. Bound the search per player tick.
                let scan = self.waiting.len().min(96);
                let available =
                    level.first_loaded_tile(self.waiting.iter().take(scan).copied().map(tile));
                if available.is_none() {
                    self.waiting.rotate_left(scan);
                }
                available
            } else {
                None
            };
            if let Some(center) = selected {
                let wanted = self
                    .waiting
                    .iter()
                    .copied()
                    .filter(|p| tile(*p) == center)
                    .collect();
                self.job = level.request_terrain(center, wanted, generate)?;
            }
        }
        Ok(self
            .send_limit
            .take(self.ready.len().min(self.quota as usize), send_rate))
    }
}

impl Session<'_> {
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
