//! AcquirePoi considers at most five candidates. A rejected path backs
//! off independently of other jobs and of the next 20–39 tick scan.
use super::*;

#[derive(Clone, Copy)]
enum Memory {
    Job,
    Home,
    Meeting,
}

impl Memory {
    fn accepts(self, kind: PoiType, career: &str) -> bool {
        match self {
            Self::Home => kind.id == HOME,
            Self::Meeting => kind.id == MEETING,
            Self::Job => {
                kind.id != HOME && kind.id != MEETING && (career == NONE || career == kind.id)
            }
        }
    }

    fn range(self, config: &crate::config::Villagers) -> i32 {
        if match self {
            Self::Home => config.reduce_home_poi_search_range,
            Self::Job => config.reduce_job_site_poi_search_range,
            Self::Meeting => config.reduce_meeting_point_poi_search_range,
        } {
            16
        } else {
            48
        }
    }
}

// Keep the FULL snapshot available for the villager's next scheduled scan.
const POI_LOAD_TICKS: i64 = 80;

pub(in crate::play::world::mobs) type PoiLoads = HashMap<ChunkPos, PoiLoad>;

pub(in crate::play::world::mobs) struct PoiLoad {
    expires: i64,
    tile: Arc<std::sync::OnceLock<Option<Arc<super::super::super::simulation::Tile>>>>,
}

impl Simulation {
    fn poi_chunks_enabled(&self) -> bool {
        self.reload
            .get(self.villagers.villager_acquire_poi_tasks_load_chunks, |s| {
                s.villagers.villager_acquire_poi_tasks_load_chunks
            })
    }

    pub(in crate::play::world::mobs) fn expire_poi_loads(&self) {
        let enabled = self.poi_chunks_enabled();
        let now = self.clock.game_time();
        self.poi_loads.lock().unwrap().retain(|_, load| {
            enabled && now < load.expires && !matches!(load.tile.get(), Some(None))
        });
    }

    fn request_poi_chunk(&self, pos: ChunkPos) {
        let Some(queue) = self.portals.queue.get() else {
            return;
        };
        let mut loads = self.poi_loads.lock().unwrap();
        let std::collections::hash_map::Entry::Vacant(entry) = loads.entry(pos) else {
            return;
        };
        let tile = Arc::new(std::sync::OnceLock::new());
        let pending = Arc::downgrade(&tile);
        if queue.submit(self.dimension, move |world, _| {
            let cancelled = || {
                pending.strong_count() == 0
                    || world.mobs.get().is_none_or(|sim| !sim.poi_chunks_enabled())
            };
            let result = world.full_tile(pos, true, None, cancelled);
            if let Some(tile) = pending.upgrade() {
                let _ = tile.set(result.ok().flatten());
            }
            Ok(())
        }) {
            entry.insert(PoiLoad {
                expires: self.clock.game_time().saturating_add(POI_LOAD_TICKS),
                tile,
            });
        }
    }
}

fn poi_chunks(
    origin: Pos,
    range: i32,
    load_chunks: bool,
    chunks: &Chunks,
    mut request: impl FnMut(ChunkPos),
) -> impl Iterator<Item = &Loaded> {
    let [x, _, z] = origin;
    ((x - range) >> 4..=(x + range) >> 4)
        .flat_map(move |cx| {
            ((z - range) >> 4..=(z + range) >> 4).map(move |cz| ChunkPos::new(cx, cz))
        })
        .filter_map(move |pos| {
            let loaded = chunks.get(&pos);
            if load_chunks && loaded.is_none() {
                request(pos);
            }
            loaded
        })
}

pub(super) fn present(chunks: &Chunks, pos: Pos) -> Option<Site> {
    let loaded = chunks.get(&key(pos))?;
    loaded
        .village_sites
        .points
        .iter()
        .find(|p| p.pos == pos)
        .copied()
}

impl Village {
    fn acquire(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        block: &Read<'_>,
        mob: &mut Mob,
        memory: Memory,
        random: &mut impl RandomSource,
    ) -> Option<Pos> {
        let now = self.now;
        let next = &mut mob.villager.ai.plan().scan[memory as usize];
        if *next == 0 {
            *next = now + i64::from(random.next_bounded(20));
            return None;
        }
        if now < *next {
            return None;
        }
        *next = now + 20 + i64::from(random.next_bounded(20));
        let live = sim.reload.current();
        let config = live.as_deref().map_or(&sim.villagers, |s| &s.villagers);
        let range = memory.range(config);
        let origin @ [x, _, z] = mob.pose.pos.map(|n| n.floor() as i32);
        let career = mob.villager.profession;
        let retry = &mut mob.villager.ai.plan().retry;
        retry.retain(|(_, last, _)| now - *last < 400);
        let mut nearest = Vec::new();
        for loaded in poi_chunks(
            origin,
            range,
            config.villager_acquire_poi_tasks_load_chunks,
            chunks,
            |pos| sim.request_poi_chunk(pos),
        ) {
            if loaded.writing.strong_count() != 0 {
                continue;
            }
            for &site in &loaded.village_sites.points {
                let p = site.pos;
                if !memory.accepts(site.kind, career)
                    || self.tickets.get(&p).copied().unwrap_or_default() >= site.kind.max_tickets
                    || p[0].abs_diff(x) > range as u32
                    || p[2].abs_diff(z) > range as u32
                    || retry
                        .iter()
                        .any(|(other, last, delay)| p == *other && now < *last + *delay)
                {
                    continue;
                }
                let d = distance(center(origin), p);
                if d <= 48. * 48. {
                    nearest.push((d as u32, site));
                }
            }
        }
        nearest.sort_by_key(|(d, site)| (*d, site.pos));
        nearest.truncate(5);
        nearest.retain(|(_, site)| !site.occupied);
        for (_, site) in &nearest {
            if mob.reaches_poi(
                &sim.registry,
                block,
                site.pos,
                site.kind.valid_range.max(1) as u32,
            ) {
                *self.tickets.entry(site.pos).or_default() += 1;
                mob.villager.ai.plan().retry.clear();
                return Some(site.pos);
            }
        }
        let retry = &mut mob.villager.ai.plan().retry;
        for (_, site) in nearest {
            let increase = i64::from(40 + random.next_bounded(40));
            if let Some((_, last, delay)) = retry.iter_mut().find(|(p, _, _)| *p == site.pos) {
                *last = now;
                *delay = (*delay + increase).min(400);
            } else {
                retry.push((site.pos, now, increase))
            }
        }
        None
    }

    pub(super) fn acquire_pois(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        block: &Read<'_>,
        mob: &mut Mob,
    ) -> io::Result<()> {
        let career = mob.villager.profession;
        // ValidateNearbyPoi only forgets a memory when the villager is
        // close to a loaded target. An unloaded block cannot invalidate it.
        let near = |p: Pos| chunks.contains_key(&key(p)) && distance(mob.pose.pos, p) < 16. * 16.;
        let v = &mut mob.villager;
        if let Some(p) = v.job
            && near(p)
            && present(chunks, p).is_none_or(|site| site.kind.id != career)
        {
            v.job = None;
            self.release(p);
        }
        if let Some(p) = v.potential_job
            && (near(p) && present(chunks, p).is_none_or(|s| !Memory::Job.accepts(s.kind, career))
                || v.ai
                    .plan()
                    .assigned
                    .is_some_and(|since| self.now - since >= 1200))
        {
            v.potential_job = None;
            v.ai.plan().assigned = None;
            self.release(p);
        }
        if let Some(p) = v.home
            && near(p)
            && present(chunks, p)
                .is_none_or(|s| s.kind.id != HOME || s.occupied && v.ai.sleeping != Some(p))
        {
            v.home = None;
            self.release(p);
        }
        if let Some(p) = v.meeting
            && near(p)
            && present(chunks, p).is_none_or(|site| site.kind.id != MEETING)
        {
            v.meeting = None;
            self.release(p);
        }
        let adult = !mob.baby();
        // Give a fresh unemployed claimant one competition pass before
        // promotion, even when already standing beside the workstation.
        let prior_job = mob.villager.potential_job;
        farming::precipitation::with_level_random(|rng| {
            if adult
                && career != NITWIT
                && mob.villager.job.is_none()
                && mob.villager.potential_job.is_none()
            {
                mob.villager.potential_job =
                    self.acquire(sim, chunks, block, mob, Memory::Job, rng);
            }
            if mob.villager.home.is_none()
                && let Some(home) = self.acquire(sim, chunks, block, mob, Memory::Home, rng)
            {
                mob.villager.home = Some(home);
                mob.villager.ai.happy = mob.villager.ai.happy.wrapping_add(1);
            }
            if adult
                && mob.villager.meeting.is_none()
                && let Some(meeting) = self.acquire(sim, chunks, block, mob, Memory::Meeting, rng)
            {
                mob.villager.meeting = Some(meeting);
                mob.villager.ai.happy = mob.villager.ai.happy.wrapping_add(1);
            }
            Ok(())
        })?;
        if let Some(p) = mob.villager.potential_job
            && (career != NONE || prior_job == Some(p))
            && distance(mob.pose.pos, p) < 4.
            && let Some(site) = present(chunks, p)
        {
            // The lease moves before the event, including a plugin veto.
            mob.villager.potential_job = None;
            mob.villager.ai.plan().assigned = None;
            mob.villager.job = Some(p);
            mob.villager.ai.happy = mob.villager.ai.happy.wrapping_add(1);
            if career == NONE {
                Self::career(sim, chunks, mob, "EMPLOYED", site.kind.id)
            }
        }
        if mob.villager.job.is_none()
            && mob.villager.potential_job.is_none()
            && !matches!(mob.villager.profession, NONE | NITWIT)
            && mob.villager.xp == 0
            && mob.villager.level <= 1
        {
            Self::career(sim, chunks, mob, "LOSING_JOB", NONE);
        }
        Ok(())
    }
}

#[test]
fn canvas_0108_poi_scan_queues_missing_chunks_only_when_enabled() {
    let chunks = Chunks::default();
    let mut wanted = Vec::new();
    for (load, count) in [(false, 0), (true, 9)] {
        assert_eq!(
            poi_chunks([-1, 64, 0], 16, load, &chunks, |pos| wanted.push(pos)).count(),
            0
        );
        assert_eq!(wanted.len(), count);
    }
    assert!(wanted.contains(&ChunkPos::new(-2, -1)));
    assert!(wanted.contains(&ChunkPos::new(0, 1)));
}
