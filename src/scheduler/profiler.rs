//! Live region timing and Spark world metadata.

use super::{Executor, RegionMetrics, RuntimeStats, SchedulerPolicy, TickWorld};
use crate::canvas_runtime::spark::plugin::{
    AbstractFoliaChunkInfo, ChunkRegionCenter, FoliaTickStatistics, TpsWindow,
};
use crate::canvas_runtime::threadedregions::profiler::{ByNameThreadGrouper, RegionThreadDumper};
use crate::canvas_runtime::threadedregions::scheduler::NoOpCallbacks;
use crate::region::{RegionId, RegionState};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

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
    pub metrics_15s: Option<RegionMetrics>,
    pub metrics_1m: Option<RegionMetrics>,
    pub sprinting: bool,
    pub frozen: bool,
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
    pub global_mspt: Option<f64>,
    pub global_util: Option<f64>,
    pub global_report_5s: Option<RegionMetrics>,
    pub global_report_15s: Option<RegionMetrics>,
    pub global_report_1m: Option<RegionMetrics>,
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

    /// Sample completed ticks with an optional host override for global TPS.
    /// An empty handle contributes the current target rate.
    pub fn tick_statistics(
        &self,
        world: &TickWorld,
        scope: SparkTickScope,
        mut global: impl FnMut(TpsWindow) -> Option<f64>,
    ) -> FoliaTickStatistics {
        self.enable_tick_statistics(world);
        let target = world.tick_rate().tps();
        let global = |window| {
            global(window).or_else(|| world.global_report(window).map(|report| report.tps))
        };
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

#[derive(Clone, Copy)]
pub(crate) enum TickPhase {
    Tasks,
    GlobalTasks,
    Players,
    Chunks,
    Entities,
    BlockEntities,
    Autosave,
    JvmBridge,
}

const PHASE_COUNT: usize = 8;
const RATE_BUCKETS: usize = 50;

struct RecentChunks {
    buckets: [AtomicU64; RATE_BUCKETS],
}

impl Default for RecentChunks {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
}

impl RecentChunks {
    fn add(&self, slot: u64, count: u32) {
        // Pack the 100ms epoch and count together so a late writer cannot
        // increment a slot already recycled by a newer writer.
        let bucket = &self.buckets[slot as usize % RATE_BUCKETS];
        let _ = bucket.try_update(Ordering::Relaxed, Ordering::Relaxed, |entry| {
            let epoch = entry >> 32;
            if epoch > slot {
                return None;
            }
            let old = if epoch == slot { entry as u32 } else { 0 };
            Some((slot << 32) | u64::from(old.saturating_add(count)))
        });
    }

    fn rate(&self, slot: u64) -> f64 {
        let count: u64 = self
            .buckets
            .iter()
            .map(|bucket| {
                let entry = bucket.load(Ordering::Relaxed);
                let epoch = entry >> 32;
                if slot
                    .checked_sub(epoch)
                    .is_some_and(|age| age < RATE_BUCKETS as u64)
                {
                    u64::from(entry as u32)
                } else {
                    0
                }
            })
            .sum();
        count as f64 / 5.0
    }
}

/// Cumulative tick costs and a five-second chunk throughput estimate.
/// All updates use fixed storage and relaxed atomics.
pub struct TickPhaseTracker {
    epoch: Instant,
    ticks: AtomicU64,
    region_ticks: AtomicU64,
    total_ns: AtomicU64,
    max_ns: AtomicU64,
    phase_ns: [AtomicU64; PHASE_COUNT],
    loads: RecentChunks,
    generations: RecentChunks,
}

impl Default for TickPhaseTracker {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            ticks: AtomicU64::new(0),
            region_ticks: AtomicU64::new(0),
            total_ns: AtomicU64::new(0),
            max_ns: AtomicU64::new(0),
            phase_ns: Default::default(),
            loads: Default::default(),
            generations: Default::default(),
        }
    }
}

/// Counts both global and region ticks. Bridge and background autosave
/// durations may overlap other phases. Counters are sampled independently.
#[derive(Clone, Copy, Debug, Default)]
pub struct TickPhaseSnapshot {
    pub ticks: u64,
    pub region_ticks: u64,
    pub total_tick_ns: u64,
    pub max_tick_ns: u64,
    pub tasks_ns: u64,
    pub region_tasks_ns: u64,
    pub players_ns: u64,
    pub chunks_ns: u64,
    pub entities_ns: u64,
    pub block_entities_ns: u64,
    pub autosave_ns: u64,
    pub jvm_bridge_ns: u64,
    pub load_rate_per_sec: f64,
    pub gen_rate_per_sec: f64,
}

impl TickPhaseSnapshot {
    pub(crate) fn merge(&mut self, other: Self) {
        self.ticks += other.ticks;
        self.region_ticks += other.region_ticks;
        self.total_tick_ns += other.total_tick_ns;
        self.max_tick_ns = self.max_tick_ns.max(other.max_tick_ns);
        self.tasks_ns += other.tasks_ns;
        self.region_tasks_ns += other.region_tasks_ns;
        self.players_ns += other.players_ns;
        self.chunks_ns += other.chunks_ns;
        self.entities_ns += other.entities_ns;
        self.block_entities_ns += other.block_entities_ns;
        self.autosave_ns += other.autosave_ns;
        self.jvm_bridge_ns += other.jvm_bridge_ns;
        self.load_rate_per_sec += other.load_rate_per_sec;
        self.gen_rate_per_sec += other.gen_rate_per_sec;
    }

    pub fn region_average_ms(self, nanos: u64) -> f64 {
        nanos as f64 / self.region_ticks.max(1) as f64 / 1e6
    }

    pub fn average_ms(self, nanos: u64) -> f64 {
        nanos as f64 / self.ticks.max(1) as f64 / 1e6
    }
}

impl TickPhaseTracker {
    fn rate_slot(&self) -> u64 {
        (self.epoch.elapsed().as_millis() / 100) as u64
    }

    pub(crate) fn loaded(&self, count: u32) {
        if count != 0 {
            self.loads.add(self.rate_slot(), count);
        }
    }

    pub(crate) fn generated(&self) {
        self.generations.add(self.rate_slot(), 1);
    }

    pub(crate) fn record_phase(&self, phase: TickPhase, nanos: u64) {
        if nanos != 0 {
            self.phase_ns[phase as usize].fetch_add(nanos, Ordering::Relaxed);
        }
    }

    pub(crate) fn finish_phase(&self, phase: TickPhase, start: &mut Instant) {
        let end = Instant::now();
        self.record_phase(phase, end.duration_since(*start).as_nanos() as u64);
        *start = end;
    }

    pub(super) fn begin_tick(&self) -> PhaseTick<'_> {
        let previous_bridge_ns = JVM_BRIDGE_NS.replace(Some(0));
        PhaseTick {
            tracker: self,
            previous_bridge_ns,
        }
    }

    pub fn snapshot(&self) -> TickPhaseSnapshot {
        let slot = self.rate_slot();
        let phase = |phase: TickPhase| self.phase_ns[phase as usize].load(Ordering::Relaxed);
        let region_tasks_ns = phase(TickPhase::Tasks);
        TickPhaseSnapshot {
            ticks: self.ticks.load(Ordering::Relaxed),
            region_ticks: self.region_ticks.load(Ordering::Relaxed),
            total_tick_ns: self.total_ns.load(Ordering::Relaxed),
            max_tick_ns: self.max_ns.load(Ordering::Relaxed),
            tasks_ns: region_tasks_ns + phase(TickPhase::GlobalTasks),
            region_tasks_ns,
            players_ns: phase(TickPhase::Players),
            chunks_ns: phase(TickPhase::Chunks),
            entities_ns: phase(TickPhase::Entities),
            block_entities_ns: phase(TickPhase::BlockEntities),
            autosave_ns: phase(TickPhase::Autosave),
            jvm_bridge_ns: phase(TickPhase::JvmBridge),
            load_rate_per_sec: self.loads.rate(slot),
            gen_rate_per_sec: self.generations.rate(slot),
        }
    }
}

thread_local! {
    static JVM_BRIDGE_NS: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Measure a synchronous JVM upcall when it runs on a global or region tick.
pub fn measure_jvm_bridge<T>(call: impl FnOnce() -> T) -> T {
    let Some(accumulated) = JVM_BRIDGE_NS.get() else {
        return call();
    };
    // The outer call covers nested upcalls on the same thread.
    JVM_BRIDGE_NS.set(None);
    let start = Instant::now();
    let result = call();
    JVM_BRIDGE_NS.set(Some(accumulated + start.elapsed().as_nanos() as u64));
    result
}

pub(super) struct PhaseTick<'a> {
    tracker: &'a TickPhaseTracker,
    previous_bridge_ns: Option<u64>,
}

impl PhaseTick<'_> {
    pub(super) fn finish_region(self, nanos: u64) {
        self.tracker.region_ticks.fetch_add(1, Ordering::Relaxed);
        self.finish(nanos);
    }

    pub(super) fn finish(self, nanos: u64) {
        self.tracker
            .record_phase(TickPhase::JvmBridge, JVM_BRIDGE_NS.get().unwrap_or(0));
        self.tracker.total_ns.fetch_add(nanos, Ordering::Relaxed);
        self.tracker.max_ns.fetch_max(nanos, Ordering::Relaxed);
        self.tracker.ticks.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for PhaseTick<'_> {
    fn drop(&mut self) {
        JVM_BRIDGE_NS.set(self.previous_bridge_ns);
    }
}

impl TickWorld {
    pub fn tick_phase_tracker(&self) -> &TickPhaseTracker {
        &self.phases
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_averages_exclude_global_ticks_and_global_tasks() {
        let world = TickPhaseTracker::default();
        world.record_phase(TickPhase::Chunks, 5_000_000);
        world.record_phase(TickPhase::Tasks, 2_000_000);
        world.begin_tick().finish_region(7_000_000);
        let mut snapshot = world.snapshot();
        let global = TickPhaseTracker::default();
        global.record_phase(TickPhase::GlobalTasks, 3_000_000);
        for _ in 0..3 {
            global.begin_tick().finish(1_000_000);
        }
        snapshot.merge(global.snapshot());
        assert_eq!(snapshot.region_average_ms(snapshot.chunks_ns), 5.0);
        assert_eq!(snapshot.region_average_ms(snapshot.region_tasks_ns), 2.0);
        assert_eq!(snapshot.average_ms(snapshot.tasks_ns), 1.25);
        assert_eq!(snapshot.average_ms(snapshot.total_tick_ns), 2.5);
    }

    #[test]
    fn chunk_rate_slots_expire_and_reject_late_writers() {
        let chunks = RecentChunks::default();
        chunks.add(0, 2);
        chunks.add(49, 3);
        assert_eq!(chunks.rate(49), 1.0);
        chunks.add(50, 7);
        chunks.add(0, 9);
        assert_eq!(chunks.rate(50), 2.0);
        assert_eq!(chunks.rate(100), 0.0);
    }
}
