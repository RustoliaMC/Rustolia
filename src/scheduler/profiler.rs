//! Live region timing and Spark world metadata.

use super::{Executor, RegionMetrics, RuntimeStats, SchedulerPolicy, TickWorld};
use crate::canvas_runtime::spark::plugin::{AbstractFoliaChunkInfo, ChunkRegionCenter};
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
    pub metrics: Option<RegionMetrics>,
}

#[derive(Debug)]
pub struct SparkWorldSnapshot {
    pub players: usize,
    pub chunks: usize,
    pub regions: Vec<SparkRegionSnapshot>,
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

#[derive(Default)]
pub struct RegionProfiler {
    grouper: ByNameThreadGrouper,
    dumper: RegionThreadDumper,
}

impl RegionProfiler {
    /// Sample the live world using the normal five-second region tick reports.
    pub fn snapshot(&self, world: &TickWorld) -> Option<SparkSnapshot> {
        world.profile_snapshot(self)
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
