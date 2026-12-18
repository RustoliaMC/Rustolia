//! Live region timing and Spark world metadata.

use super::{Executor, RegionMetrics, RuntimeStats, SchedulerPolicy, TickWorld};
use crate::canvas_runtime::spark::plugin::{
    AbstractFoliaChunkInfo, ChunkRegionCenter, FoliaTickStatistics, TpsWindow,
};
use crate::canvas_runtime::threadedregions::profiler::{ByNameThreadGrouper, RegionThreadDumper};
use crate::canvas_runtime::threadedregions::scheduler::NoOpCallbacks;
use crate::region::{RegionId, RegionState};

#[derive(Debug)]
pub struct SparkRegionSnapshot {
    pub id: RegionId,
    pub state: RegionState,
    /// Scheduled start of the queued or currently claimed tick, relative
    /// to this scheduler's monotonic epoch.
    pub deadline_ns: i64,
    pub center: ChunkRegionCenter,
    pub chunks: Vec<AbstractFoliaChunkInfo>,
    pub players: usize,
    /// Entities registered with the scheduler, including players.
    pub tracked_entities: usize,
    pub metrics: Option<RegionMetrics>,
    pub tick_statistics: FoliaTickStatistics,
}

#[derive(Debug)]
pub struct SparkWorldSnapshot {
    pub players: usize,
    pub chunks: usize,
    pub tracked_entities: usize,
    /// Ready and ticking regions.
    pub active_regions: usize,
    pub regions: Vec<SparkRegionSnapshot>,
}

impl SparkWorldSnapshot {
    pub(super) fn from_regions(regions: Vec<SparkRegionSnapshot>) -> Self {
        Self {
            players: regions.iter().map(|region| region.players).sum(),
            chunks: regions.iter().map(|region| region.chunks.len()).sum(),
            tracked_entities: regions.iter().map(|region| region.tracked_entities).sum(),
            active_regions: regions
                .iter()
                .filter(|region| matches!(region.state, RegionState::Ready | RegionState::Ticking))
                .count(),
            regions,
        }
    }
}

#[derive(Debug)]
pub struct SparkWorker {
    pub name: String,
    pub group: String,
}

#[derive(Debug)]
pub struct SparkSnapshot {
    pub stats: RuntimeStats,
    pub worker_count: usize,
    pub policy: SchedulerPolicy,
    pub pending_tasks: usize,
    pub target_tps: f32,
    pub global_tps: Option<f64>,
    pub global_frozen: bool,
    pub global_sprinting: bool,
    pub stopped: bool,
    pub workers: Vec<SparkWorker>,
    pub world: SparkWorldSnapshot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparkTickScope {
    Server,
    GlobalTick,
    Region(RegionId),
}

#[derive(Default)]
pub struct RegionProfiler {
    grouper: ByNameThreadGrouper,
    dumper: RegionThreadDumper,
}

impl RegionProfiler {
    /// Sample the live world and begin retaining long windows for subsequent reports.
    pub fn snapshot(&self, world: &TickWorld) -> Option<SparkSnapshot> {
        self.enable_tick_statistics(world);
        world.profile_snapshot(self)
    }

    /// Enable long-window region history when Spark telemetry is mounted.
    pub fn enable_tick_statistics(&self, world: &TickWorld) {
        world.enable_region_reports();
    }

    /// Sample completed ticks. The host provides the global handle's window
    /// averages. An empty handle contributes the current target rate.
    pub fn tick_statistics(
        &self,
        world: &TickWorld,
        scope: SparkTickScope,
        global: impl FnMut(TpsWindow) -> Option<f64>,
    ) -> FoliaTickStatistics {
        self.enable_tick_statistics(world);
        let target = world.tick_rate().tps();
        match scope {
            SparkTickScope::Server => {
                let mut durations: Option<[Vec<i64>; 5]> = None;
                let regions = world.region_ids().into_iter().map(|id| {
                    let ticks = world.completed_region_ticks(id);
                    FoliaTickStatistics::for_handle(target, |window| {
                        let ticks = ticks.as_ref()?;
                        durations.get_or_insert_default()[window as usize]
                            .extend_from_slice(ticks.costs(window));
                        ticks.tps(window)
                    })
                });
                let statistics = FoliaTickStatistics::for_server(target, global, regions);
                durations.map_or(statistics, |samples| {
                    statistics.with_duration_samples(samples)
                })
            }
            SparkTickScope::GlobalTick => FoliaTickStatistics::for_handle(target, global),
            SparkTickScope::Region(id) => world.completed_region_ticks(id).map_or_else(
                || FoliaTickStatistics::for_handle(target, |_| None),
                |ticks| ticks.statistics(target),
            ),
        }
    }

    pub(super) fn workers(&self, names: Vec<String>) -> Vec<SparkWorker> {
        names
            .into_iter()
            .enumerate()
            .filter_map(|(slot, name)| {
                let id = slot as u64;
                self.dumper
                    .is_thread_included(&NoOpCallbacks, id, &name)
                    .then(|| {
                        let group = self.grouper.group(id, &name);
                        SparkWorker { name, group }
                    })
            })
            .collect()
    }
}

impl TickWorld {
    pub fn spark_snapshot(&self) -> Option<SparkSnapshot> {
        RegionProfiler::default().snapshot(self)
    }
}

impl Executor {
    pub fn spark_snapshot(&self) -> Option<SparkSnapshot> {
        self.handle().spark_snapshot()
    }
}
