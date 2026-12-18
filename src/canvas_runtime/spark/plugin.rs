//! Folia Spark chunk metadata, tick callbacks, and tick statistics.

use super::super::lock;
use super::super::threadedregions::scheduler::SchedulerCallbacks;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkRegionCenter {
    pub id: i64,
    pub center_block_x: i32,
    pub center_block_z: i32,
}

impl ChunkRegionCenter {
    pub const UNKNOWN: Self = Self {
        id: -1,
        center_block_x: 0,
        center_block_z: 0,
    };

    pub fn from_chunk(id: i64, x: i32, z: i32) -> Self {
        Self {
            id,
            center_block_x: x.wrapping_mul(16).wrapping_add(8),
            center_block_z: z.wrapping_mul(16).wrapping_add(8),
        }
    }

    pub fn hash_code(self) -> i32 {
        let id_hash = (self.id ^ ((self.id as u64 >> 32) as i64)) as i32;
        id_hash
            .wrapping_mul(31)
            .wrapping_add(self.center_block_x)
            .wrapping_mul(31)
            .wrapping_add(self.center_block_z)
    }
}

impl fmt::Display for ChunkRegionCenter {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "ChunkRegionCenter[id={}, centerBlockX={}, centerBlockZ={}]",
            self.id, self.center_block_x, self.center_block_z
        )
    }
}

/// The coordinates and region ID shared by concrete chunk info providers.
/// The concrete world provider supplies entity counts and entity type names.
#[derive(Clone, Copy, Debug)]
pub struct AbstractFoliaChunkInfo {
    pub x: i32,
    pub z: i32,
    folia_region_id: i64,
}

impl AbstractFoliaChunkInfo {
    pub fn new(x: i32, z: i32, center: ChunkRegionCenter) -> Self {
        Self {
            x,
            z,
            folia_region_id: center.id,
        }
    }

    pub fn get_x(self) -> i32 {
        self.x
    }

    pub fn get_z(self) -> i32 {
        self.z
    }

    pub fn folia_region_id(self) -> i64 {
        self.folia_region_id
    }

    pub fn hash_code(self) -> i32 {
        self.x ^ self.z
    }

    /// Object.toString uses the concrete subclass's binary name.
    pub fn java_to_string(self, class_name: &str) -> String {
        format!("{class_name}@{:x}", self.hash_code())
    }
}

impl PartialEq for AbstractFoliaChunkInfo {
    fn eq(&self, other: &Self) -> bool {
        (self.x, self.z) == (other.x, other.z)
    }
}

impl Eq for AbstractFoliaChunkInfo {}

impl Hash for AbstractFoliaChunkInfo {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash_code().hash(state);
    }
}

pub type TickCallback<T> = Arc<dyn Fn(T) + Send + Sync>;

struct TickCallbacks<T>(Mutex<Arc<Vec<TickCallback<T>>>>);

impl<T> Default for TickCallbacks<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T> TickCallbacks<T> {
    fn add(&self, callback: TickCallback<T>) {
        let mut callbacks = lock(&self.0);
        if !callbacks.iter().any(|entry| Arc::ptr_eq(entry, &callback)) {
            Arc::make_mut(&mut callbacks).push(callback);
        }
    }

    fn remove(&self, callback: &TickCallback<T>) {
        let mut callbacks = lock(&self.0);
        if let Some(index) = callbacks
            .iter()
            .position(|entry| Arc::ptr_eq(entry, callback))
        {
            let removed = Arc::make_mut(&mut callbacks).remove(index);
            drop(callbacks);
            drop(removed);
        }
    }

    fn snapshot(&self) -> Arc<Vec<TickCallback<T>>> {
        Arc::clone(&lock(&self.0))
    }
}

pub(super) fn is_profiling_tick(
    callbacks: &dyn SchedulerCallbacks,
    thread_id: u64,
    thread_name: &str,
) -> bool {
    callbacks.is_region_profiling() && callbacks.is_profiling_thread(thread_id, thread_name)
}

#[derive(Default)]
pub struct FoliaTickHook {
    callbacks: TickCallbacks<i32>,
    tick: AtomicI32,
}

impl FoliaTickHook {
    pub fn start(&self) {}

    pub fn close(&self) {}

    pub fn current_tick(&self) -> i32 {
        self.tick.load(Ordering::Relaxed)
    }

    pub fn add_callback(&self, callback: TickCallback<i32>) {
        self.callbacks.add(callback);
    }

    pub fn remove_callback(&self, callback: &TickCallback<i32>) {
        self.callbacks.remove(callback);
    }

    pub fn on_tick(&self, callbacks: &dyn SchedulerCallbacks, thread_id: u64, thread_name: &str) {
        if is_profiling_tick(callbacks, thread_id, thread_name) {
            self.notify();
        }
    }

    pub(super) fn notify(&self) {
        let tick = self.current_tick();
        for callback in self.callbacks.snapshot().iter() {
            callback(tick);
        }
        self.tick.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct FoliaTickReporter {
    callbacks: TickCallbacks<f64>,
}

impl FoliaTickReporter {
    pub fn start(&self) {}

    pub fn close(&self) {}

    pub fn add_callback(&self, callback: TickCallback<f64>) {
        self.callbacks.add(callback);
    }

    pub fn remove_callback(&self, callback: &TickCallback<f64>) {
        self.callbacks.remove(callback);
    }

    /// Spark receives milliseconds from the server tick end event.
    pub fn on_tick(
        &self,
        callbacks: &dyn SchedulerCallbacks,
        thread_id: u64,
        thread_name: &str,
        duration_ms: f64,
    ) {
        if is_profiling_tick(callbacks, thread_id, thread_name) {
            self.notify(duration_ms);
        }
    }

    pub(super) fn notify(&self, duration_ms: f64) {
        for callback in self.callbacks.snapshot().iter() {
            callback(duration_ms);
        }
    }

    pub fn on_tick_nanos(
        &self,
        callbacks: &dyn SchedulerCallbacks,
        thread_id: u64,
        thread_name: &str,
        duration_ns: i64,
    ) {
        self.on_tick(
            callbacks,
            thread_id,
            thread_name,
            duration_ns as f64 / 1_000_000.0,
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpsWindow {
    FiveSeconds,
    TenSeconds,
    OneMinute,
    FiveMinutes,
    FifteenMinutes,
}

impl TpsWindow {
    pub const ALL: [Self; 5] = [
        Self::FiveSeconds,
        Self::TenSeconds,
        Self::OneMinute,
        Self::FiveMinutes,
        Self::FifteenMinutes,
    ];

    pub const fn history_seconds(self) -> i32 {
        match self {
            Self::FiveSeconds => 5,
            Self::TenSeconds => 15, // Canvas backs this query with tickTimes15s.
            Self::OneMinute => 60,
            Self::FiveMinutes => 300,
            Self::FifteenMinutes => 900,
        }
    }

    pub const fn nanos(self) -> i64 {
        self.history_seconds() as i64 * 1_000_000_000
    }
}

/// Summary of the completed tick durations in one window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DoubleAverageInfo {
    count: usize,
    mean: f64,
    min: f64,
    median: f64,
    p95: f64,
    max: f64,
}

impl DoubleAverageInfo {
    fn from_nanos(mut samples: Vec<i64>) -> Self {
        let count = samples.len();
        if count == 0 {
            return Self::default();
        }
        let mean = samples.iter().map(|&sample| sample as f64).sum::<f64>() / count as f64 / 1e6;
        samples.sort_unstable();
        Self {
            count,
            mean,
            min: samples[0] as f64 / 1e6,
            median: (samples[(count - 1) / 2] as f64 + samples[count / 2] as f64) / 2e6,
            p95: samples[count - count / 20 - 1] as f64 / 1e6,
            max: samples[count - 1] as f64 / 1e6,
        }
    }

    pub fn sample_count(self) -> usize {
        self.count
    }

    pub fn mean(self) -> f64 {
        self.mean
    }

    pub fn max(self) -> f64 {
        self.max
    }

    pub fn min(self) -> f64 {
        self.min
    }

    pub fn median(self) -> f64 {
        self.median
    }

    pub fn percentile95th(self) -> f64 {
        self.p95
    }

    /// Intermediate percentiles are estimates between the recorded quantiles.
    pub fn percentile(self, fraction: f64) -> f64 {
        if fraction.is_nan() {
            return 0.0;
        }
        let fraction = fraction.clamp(0.0, 1.0);
        let (from, to, progress) = if fraction <= 0.5 {
            (self.min, self.median, fraction / 0.5)
        } else if fraction <= 0.95 {
            (self.median, self.p95, (fraction - 0.5) / (0.95 - 0.5))
        } else {
            (self.p95, self.max, (fraction - 0.95) / (1.0 - 0.95))
        };
        from * (1.0 - progress) + to * progress
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoliaTickStatistics {
    target_tps: f32,
    tps: [f64; 5],
    durations: Option<[DoubleAverageInfo; 5]>,
}

impl FoliaTickStatistics {
    /// Statistics for the selected profiling handle, including the global handle when pinned.
    pub fn for_handle(target_tps: f32, mut average: impl FnMut(TpsWindow) -> Option<f64>) -> Self {
        Self {
            target_tps,
            tps: TpsWindow::ALL.map(|window| average(window).unwrap_or(f64::from(target_tps))),
            durations: None,
        }
    }

    pub(crate) fn for_completed_ticks(
        target_tps: f32,
        tps: [Option<f64>; 5],
        mut samples: impl FnMut(TpsWindow) -> Vec<i64>,
    ) -> Self {
        Self {
            target_tps,
            tps: tps.map(|value| value.unwrap_or(f64::from(target_tps))),
            durations: Some(
                TpsWindow::ALL.map(|window| DoubleAverageInfo::from_nanos(samples(window))),
            ),
        }
    }

    pub(crate) fn with_duration_samples(mut self, samples: [Vec<i64>; 5]) -> Self {
        self.durations = Some(samples.map(DoubleAverageInfo::from_nanos));
        self
    }

    /// Each scheduling handle, including the global tick, contributes one value per window.
    pub fn for_server(
        target_tps: f32,
        global: impl FnMut(TpsWindow) -> Option<f64>,
        regions: impl IntoIterator<Item = Self>,
    ) -> Self {
        let global = Self::for_handle(target_tps, global);
        let mut totals = [(0.0_f64, 0.0, 0.0); 5];
        let mut count = 0;
        for handle in std::iter::once(global).chain(regions) {
            count += 1;
            for ((sum, compensation, simple), value) in totals.iter_mut().zip(handle.tps) {
                // DoubleStream.sum uses compensated summation.
                *simple += value;
                let corrected = value - *compensation;
                let next = *sum + corrected;
                *compensation = (next - *sum) - corrected;
                *sum = next;
            }
        }
        Self {
            target_tps,
            durations: None,
            tps: totals.map(|(sum, compensation, simple)| {
                let sum = sum - compensation;
                let total = if sum.is_nan() && simple.is_infinite() {
                    simple
                } else {
                    sum
                };
                total / f64::from(count)
            }),
        }
    }

    pub fn game_target_tps(&self) -> i32 {
        self.target_tps.round() as i32
    }

    pub fn tps(&self, window: TpsWindow) -> f64 {
        self.tps[window as usize]
    }

    pub fn tps5_sec(&self) -> f64 {
        self.tps(TpsWindow::FiveSeconds)
    }

    pub fn tps10_sec(&self) -> f64 {
        self.tps(TpsWindow::TenSeconds)
    }

    pub fn tps1_min(&self) -> f64 {
        self.tps(TpsWindow::OneMinute)
    }

    pub fn tps5_min(&self) -> f64 {
        self.tps(TpsWindow::FiveMinutes)
    }

    pub fn tps15_min(&self) -> f64 {
        self.tps(TpsWindow::FifteenMinutes)
    }

    pub fn is_duration_supported(&self) -> bool {
        self.durations.is_some()
    }

    pub fn duration(&self, window: TpsWindow) -> DoubleAverageInfo {
        self.durations
            .map_or_else(DoubleAverageInfo::default, |values| values[window as usize])
    }

    pub fn duration10_sec(&self) -> DoubleAverageInfo {
        self.duration(TpsWindow::TenSeconds)
    }

    pub fn duration1_min(&self) -> DoubleAverageInfo {
        self.duration(TpsWindow::OneMinute)
    }

    pub fn duration5_min(&self) -> DoubleAverageInfo {
        self.duration(TpsWindow::FiveMinutes)
    }
}

#[cfg(test)]
#[path = "plugin_tests.rs"]
mod tests;
