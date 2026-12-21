use super::*;
use crate::canvas_runtime::spark::plugin::{
    AbstractFoliaChunkInfo, ChunkRegionCenter, FoliaTickStatistics, TpsWindow,
};
use crate::canvas_runtime::threadedregions::world::TickReportData;
use crate::canvas_runtime::world::region_bar::RegionBarSample;
use crate::scheduler::chunks::ENTITY_HOLD;
use crate::scheduler::metrics::CompletedTicks;
use crate::scheduler::profiler::{
    RegionProfiler, SparkRegionSnapshot, SparkSnapshot, SparkWorldSnapshot,
};
use crate::tick::TickWindow;

struct RegionSource {
    id: RegionId,
    deadline_ns: i64,
    timings: Timings,
    players: usize,
    control: TickSender,
}

impl RegionSource {
    fn read(world: &Scheduler, id: RegionId) -> Option<Self> {
        let (deadline_ns, timings, players, control) =
            if let Some(active) = world.in_flight.get(&id) {
                (
                    active.deadline,
                    active.timings.clone(),
                    active.players + active.entities.players,
                    active.control.clone(),
                )
            } else {
                let handle = world.handles.get(&id)?;
                (
                    handle.schedule.next,
                    handle.timings.clone(),
                    handle.entities.players,
                    handle.state.sender(),
                )
            };
        Some(Self {
            id,
            deadline_ns,
            timings,
            players,
            control,
        })
    }
}

struct RegionTopology {
    state: RegionState,
    chunks: Vec<ChunkPos>,
    tracked_entities: usize,
}

impl RegionTopology {
    fn read(world: &Scheduler, id: RegionId) -> Self {
        let chunks: Vec<_> = world.regions.chunks(id).collect();
        // Each registered entity holds its current chunk, even during a claim.
        let tracked_entities = chunks
            .iter()
            .filter_map(|&chunk| world.holds.get(&(chunk, ENTITY_HOLD)))
            .sum();
        Self {
            state: world.regions.state(id),
            chunks,
            tracked_entities,
        }
    }

    fn center(&self, id: RegionId) -> ChunkRegionCenter {
        if self.chunks.is_empty() {
            return ChunkRegionCenter::UNKNOWN;
        }
        // Use the Regionizer's upper median in Z, then X, outside the topology lock.
        let mut chunks = self.chunks.clone();
        let middle = chunks.len() / 2;
        let (_, center, _) = chunks.select_nth_unstable_by_key(middle, |chunk| (chunk.z, chunk.x));
        ChunkRegionCenter::from_chunk(id as i64, center.x, center.z)
    }
}

fn region_sources(
    world: &Scheduler,
    entities: HashMap<ChunkPos, usize>,
) -> Vec<(RegionSource, RegionTopology)> {
    let mut simulated = HashMap::<RegionId, usize>::new();
    for (pos, count) in entities {
        if let Some(id) = world.regions.owner(pos) {
            *simulated.entry(id).or_default() += count;
        }
    }
    world
        .regions
        .region_ids()
        .filter_map(|id| {
            let source = RegionSource::read(world, id)?;
            let mut topology = RegionTopology::read(world, id);
            topology.tracked_entities += simulated.remove(&id).unwrap_or_default();
            Some((source, topology))
        })
        .collect()
}

fn world_snapshot(
    sources: Vec<(RegionSource, RegionTopology)>,
    epoch: Instant,
    rate: TickRate,
) -> SparkWorldSnapshot {
    SparkWorldSnapshot::from_regions(
        sources
            .into_iter()
            .map(|(source, topology)| {
                let sprinting = source.control.is_sprinting();
                let frozen = source.control.is_frozen();
                // Keep percentile sorting and chunk formatting outside both scheduler locks.
                let (metrics, completed) =
                    source
                        .timings
                        .lock()
                        .ok()
                        .map_or(([None; 3], None), |times| {
                            let now = nanos(epoch);
                            let reports = [
                                TpsWindow::FiveSeconds,
                                TpsWindow::TenSeconds,
                                TpsWindow::OneMinute,
                            ]
                            .map(|window| {
                                times.window_report(
                                    now,
                                    rate,
                                    source.players,
                                    sprinting,
                                    window.nanos(),
                                )
                            });
                            (reports, Some(times.completed_ticks(now, rate)))
                        });
                let [metrics, metrics_15s, metrics_1m] = metrics;
                let center = topology.center(source.id);
                SparkRegionSnapshot {
                    id: source.id,
                    state: topology.state,
                    deadline_ns: source.deadline_ns,
                    center,
                    chunks: topology
                        .chunks
                        .into_iter()
                        .map(|chunk| AbstractFoliaChunkInfo::new(chunk.x, chunk.z, center))
                        .collect(),
                    players: source.players,
                    tracked_entities: topology.tracked_entities,
                    metrics,
                    metrics_15s,
                    metrics_1m,
                    sprinting,
                    frozen,
                    tick_statistics: completed.map_or_else(
                        || FoliaTickStatistics::for_handle(rate.tps(), |_| None),
                        |completed| completed.statistics(rate.tps()),
                    ),
                }
            })
            .collect(),
    )
}

impl TickWorld {
    fn region_source(
        &self,
        owner: impl FnOnce(&Regionizer) -> Option<RegionId>,
    ) -> Option<(RegionSource, TickRate)> {
        let batch = self.batch.lock().ok()?;
        if batch.stopped {
            return None;
        }
        let world = &batch.world;
        Some((
            RegionSource::read(world, owner(&world.regions)?)?,
            world.rate,
        ))
    }

    pub fn region_report(&self, id: RegionId, seconds: i32) -> Option<RegionMetrics> {
        let window = TickWindow::ALL
            .into_iter()
            .find(|window| window.seconds() == seconds)?;
        self.report_for_owner(|_| Some(id), window)
    }

    pub(super) fn report_for_owner(
        &self,
        owner: impl FnOnce(&Regionizer) -> Option<RegionId>,
        window: TickWindow,
    ) -> Option<RegionMetrics> {
        let (source, rate) = self.region_source(owner)?;
        source.timings.lock().ok()?.window_report(
            nanos(self.epoch),
            rate,
            source.players,
            source.control.is_sprinting(),
            i64::from(window.seconds()) * 1_000_000_000,
        )
    }

    /// All windows use the same clock reading and timing history. Release the
    /// history lock before validating that the handle is still live.
    pub fn region_tick_report(&self, id: RegionId) -> Option<TickReportData> {
        let (source, rate) = self.region_source(|_| Some(id))?;
        self.enable_region_reports();
        let times = source.control.tick_times();
        let windows = {
            let timings = source.timings.lock().ok()?;
            let now = nanos(self.epoch);
            let sprinting = source.control.is_sprinting();
            TickWindow::ALL.map(|window| {
                let ns = i64::from(window.seconds()) * 1_000_000_000;
                (
                    window,
                    timings.window_report(now, rate, source.players, sprinting, ns),
                )
            })
        };
        source
            .control
            .same_handle(&self.region_control(id)?)
            .then_some(TickReportData {
                region: id,
                times,
                windows,
            })
    }

    // Sample gameplay stores before taking any scheduler locks. Attribute the
    // resulting sparse counts under the same topology lock as player holds.
    fn simulated_entities(&self) -> HashMap<ChunkPos, usize> {
        self.entity_counts
            .get()
            .map(|sample| sample())
            .unwrap_or_default()
    }

    /// Take an opportunistic bar sample without waiting for the scheduler or Spark.
    pub fn region_bar_snapshot(&self, id: RegionId) -> Option<RegionBarSample> {
        let (source, rate, chunks, tracked_entities) = {
            let batch = self.batch.try_lock().ok()?;
            if batch.stopped {
                return None;
            }
            let world = &batch.world;
            let source = RegionSource::read(world, id)?;
            let mut chunks = 0;
            let mut tracked_entities = 0;
            for chunk in world.regions.chunks(id) {
                chunks += 1;
                tracked_entities += world.holds.get(&(chunk, ENTITY_HOLD)).copied().unwrap_or(0);
            }
            (source, world.rate, chunks, tracked_entities)
        };
        let metrics = source.timings.try_lock().ok()?.report(
            nanos(self.epoch),
            rate,
            source.players,
            source.control.is_sprinting(),
        )?;
        Some(RegionBarSample {
            metrics,
            chunks,
            tracked_entities,
        })
    }

    pub(in crate::scheduler) fn completed_region_ticks(
        &self,
        id: RegionId,
    ) -> Option<CompletedTicks> {
        let (source, rate) = {
            let batch = self.batch.lock().ok()?;
            (RegionSource::read(&batch.world, id)?, batch.world.rate)
        };
        let times = source.timings.lock().ok()?;
        Some(times.completed_ticks(nanos(self.epoch), rate))
    }

    /// Read topology and timing snapshots without entering a region or queuing a task.
    pub fn spark_world_snapshot(&self) -> Option<SparkWorldSnapshot> {
        self.enable_region_reports();
        let entities = self.simulated_entities();
        let (sources, rate) = {
            let batch = self.batch.lock().ok()?;
            if batch.stopped {
                return None;
            }
            (region_sources(&batch.world, entities), batch.world.rate)
        };
        Some(world_snapshot(sources, self.epoch, rate))
    }

    pub(in crate::scheduler) fn profile_snapshot(
        &self,
        profiler: &RegionProfiler,
    ) -> Option<SparkSnapshot> {
        let (global_queue, global_control) = self.global.as_ref()?;
        let entities = self.simulated_entities();
        let (runtime, sources, rate, worker_names) = {
            // Use the resize lock order for a consistent slot count and names.
            let pool = self.pool.as_ref()?.lock().ok()?;
            let batch = self.batch.lock().ok()?;
            let world = &batch.world;
            let runtime = batch.runtime_snapshot(nanos(self.epoch), global_control);
            let names = pool
                .active
                .iter()
                .filter_map(|worker| worker.thread.thread().name().map(str::to_owned))
                .collect();
            (runtime, region_sources(world, entities), world.rate, names)
        };

        Some(SparkSnapshot {
            stats: runtime.stats,
            worker_count: runtime.workers,
            policy: self.policy(),
            pending_tasks: runtime.pending + global_queue.pending(),
            target_tps: runtime.target_tps,
            global_tps: runtime.global_tps,
            global_mspt: runtime.global_mspt,
            global_util: runtime.global_util,
            global_report_5s: runtime.global_report_5s,
            global_report_15s: runtime.global_report_15s,
            global_report_1m: runtime.global_report_1m,
            global_frozen: runtime.global_frozen,
            global_sprinting: runtime.global_sprinting,
            stopped: runtime.stopped,
            workers: profiler.workers(worker_names),
            world: world_snapshot(sources, self.epoch, rate),
        })
    }
}
