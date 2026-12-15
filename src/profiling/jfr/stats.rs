//! Aggregation of timing, allocation, and I/O events.
use super::super::results::{java_bucket, java_hash};
use super::Percentiles;
use super::events::{ChunkRegionIoEvent, PacketEvent};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Java HashMap encounter order feeds the stable sorts in the summaries.
pub(super) struct SummaryGroups<K, V>(BTreeMap<K, (usize, V)>);

impl<K: Ord, V: Default> SummaryGroups<K, V> {
    pub(super) fn new() -> Self {
        Self(BTreeMap::new())
    }

    pub(super) fn get_or_insert(&mut self, key: K) -> &mut V {
        let position = self.0.len();
        &mut self
            .0
            .entry(key)
            .or_insert_with(|| (position, V::default()))
            .1
    }

    pub(super) fn into_java_order(self, hash: impl Fn(&K) -> i32) -> impl Iterator<Item = (K, V)> {
        let len = self.0.len();
        let mut entries: Vec<_> = self.0.into_iter().collect();
        entries.sort_by_key(|(key, (position, _))| (java_bucket(hash(key), len), *position));
        entries.into_iter().map(|(key, (_, value))| (key, value))
    }
}

impl ChunkIdentification {
    pub(super) fn java_hash(&self) -> i32 {
        [
            java_hash(&self.level),
            java_hash(&self.dimension),
            self.x,
            self.z,
        ]
        .into_iter()
        .fold(0_i32, |hash, value| {
            hash.wrapping_mul(31).wrapping_add(value)
        })
    }
}

impl PacketIdentification {
    pub(super) fn java_hash(&self) -> i32 {
        [&self.direction, &self.protocol_id, &self.packet_id]
            .into_iter()
            .fold(0_i32, |hash, value| {
                hash.wrapping_mul(31).wrapping_add(java_hash(value))
            })
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ChunkIdentification {
    pub level: String,
    pub dimension: String,
    pub x: i32,
    pub z: i32,
}

impl From<ChunkRegionIoEvent> for ChunkIdentification {
    fn from(value: ChunkRegionIoEvent) -> Self {
        Self {
            level: value.level,
            dimension: value.dimension,
            x: value.chunk_pos_x,
            z: value.chunk_pos_z,
        }
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PacketIdentification {
    pub direction: String,
    pub protocol_id: String,
    pub packet_id: String,
}

impl From<PacketEvent> for PacketIdentification {
    fn from(value: PacketEvent) -> Self {
        Self {
            direction: value.packet_direction,
            protocol_id: value.protocol_id,
            packet_id: value.packet_id,
        }
    }
}

pub trait TimedStat {
    fn duration_nanos(&self) -> i64;
}

#[derive(Debug)]
pub struct TimedStatSummary<'a, T> {
    pub fastest: &'a T,
    pub slowest: &'a T,
    pub second_slowest: Option<&'a T>,
    pub count: usize,
    pub percentiles_nanos: Vec<(u8, f64)>,
    pub total_duration_nanos: i64,
}

impl<'a, T: TimedStat> TimedStatSummary<'a, T> {
    pub fn summary(values: impl IntoIterator<Item = &'a T>) -> Option<Self> {
        let mut sorted: Vec<_> = values.into_iter().collect();
        sorted.sort_by_key(|value| value.duration_nanos());
        let nanos: Vec<_> = sorted.iter().map(|value| value.duration_nanos()).collect();
        Some(Self {
            fastest: *sorted.first()?,
            slowest: *sorted.last()?,
            second_slowest: sorted.iter().rev().nth(1).copied(),
            count: sorted.len(),
            percentiles_nanos: Percentiles::evaluate_i64(&nanos),
            total_duration_nanos: nanos.into_iter().fold(0, i64::wrapping_add),
        })
    }
}

#[derive(Clone, Debug)]
pub struct ChunkGenStat {
    pub duration_nanos: i64,
    pub chunk_pos: (i32, i32),
    pub world_pos: (i32, i32),
    pub status: String,
    pub level: String,
}

impl TimedStat for ChunkGenStat {
    fn duration_nanos(&self) -> i64 {
        self.duration_nanos
    }
}

#[derive(Clone, Debug)]
pub struct StructureGenStat {
    pub duration_nanos: i64,
    pub chunk_pos: (i32, i32),
    pub structure_name: String,
    pub level: String,
    pub success: bool,
}

impl TimedStat for StructureGenStat {
    fn duration_nanos(&self) -> i64 {
        self.duration_nanos
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct CpuLoadStat {
    #[serde(rename = "jvmSystem")]
    pub jvm: f64,
    #[serde(rename = "jvmUser")]
    pub user_jvm: f64,
    #[serde(rename = "machineTotal")]
    pub system: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileIOStat {
    pub duration_nanos: i64,
    pub path: Option<String>,
    pub bytes: i64,
}

#[derive(Debug)]
pub struct FileIOSummary {
    pub total_bytes: i64,
    pub bytes_per_second: f64,
    pub counts: usize,
    pub counts_per_second: f64,
    pub time_spent_in_io_nanos: i64,
    pub top_ten_contributors_by_total_bytes: Vec<(String, i64)>,
}

impl FileIOStat {
    pub fn summary(duration_nanos: i64, stats: &[Self]) -> FileIOSummary {
        let mut by_path = SummaryGroups::<String, i64>::new();
        let mut total_bytes = 0_i64;
        let mut time_spent_in_io_nanos = 0_i64;
        for stat in stats {
            total_bytes = total_bytes.wrapping_add(stat.bytes);
            time_spent_in_io_nanos = time_spent_in_io_nanos.wrapping_add(stat.duration_nanos);
            if let Some(path) = &stat.path {
                let bytes = by_path.get_or_insert(path.clone());
                *bytes = bytes.wrapping_add(stat.bytes);
            }
        }
        let mut contributors: Vec<_> = by_path.into_java_order(|path| java_hash(path)).collect();
        contributors.sort_by_key(|(_, bytes)| Reverse(*bytes));
        contributors.truncate(10);
        let seconds = whole_seconds(duration_nanos);
        FileIOSummary {
            total_bytes,
            bytes_per_second: total_bytes as f64 / seconds,
            counts: stats.len(),
            counts_per_second: stats.len() as f64 / seconds,
            time_spent_in_io_nanos,
            top_ten_contributors_by_total_bytes: contributors,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FpsStat {
    pub fps: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum GcTiming {
    #[serde(rename = "Before GC")]
    Before,
    #[serde(rename = "After GC")]
    After,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GcHeapStat {
    pub timestamp_nanos: i64,
    pub heap_used: i64,
    #[serde(rename = "when")]
    pub timing: GcTiming,
}

#[derive(Debug)]
pub struct GcHeapSummary {
    pub duration_nanos: i64,
    pub gc_total_duration_nanos: i64,
    pub total_gcs: usize,
    pub allocation_rate_bytes_per_second: f64,
}

impl GcHeapSummary {
    pub fn gc_overhead(&self) -> f32 {
        (self.gc_total_duration_nanos / 1_000_000) as f32 / (self.duration_nanos / 1_000_000) as f32
    }
}

impl GcHeapStat {
    pub fn summary(
        duration_nanos: i64,
        heap_stats: &[Self],
        gc_total_duration_nanos: i64,
        total_gcs: usize,
    ) -> GcHeapSummary {
        let before = heap_stats
            .iter()
            .filter(|event| event.timing == GcTiming::Before)
            .skip(1);
        let after = heap_stats
            .iter()
            .filter(|event| event.timing == GcTiming::After);
        let bytes = before.zip(after).fold(0_i64, |sum, (before, after)| {
            sum.wrapping_add(before.heap_used.wrapping_sub(after.heap_used))
        });
        let allocation_rate_bytes_per_second = match (heap_stats.get(1), heap_stats.last()) {
            (Some(first), Some(last)) => {
                bytes as f64 / whole_seconds(last.timestamp_nanos - first.timestamp_nanos)
            }
            _ => f64::NAN,
        };
        GcHeapSummary {
            duration_nanos,
            gc_total_duration_nanos,
            total_gcs,
            allocation_rate_bytes_per_second,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CountAndSize {
    pub total_count: i64,
    pub total_size: i64,
}

impl CountAndSize {
    pub fn average_size(&self) -> f32 {
        self.total_size as f32 / self.total_count as f32
    }
}

#[derive(Debug)]
pub struct IoSummary<T> {
    pub total: CountAndSize,
    pub largest_size_contributors: Vec<(T, CountAndSize)>,
    pub recording_duration_nanos: i64,
}

impl<T> IoSummary<T> {
    pub fn new(recording_duration_nanos: i64, mut contributors: Vec<(T, CountAndSize)>) -> Self {
        let total =
            contributors
                .iter()
                .fold(CountAndSize::default(), |total, (_, contribution)| {
                    CountAndSize {
                        total_count: total.total_count.wrapping_add(contribution.total_count),
                        total_size: total.total_size.wrapping_add(contribution.total_size),
                    }
                });
        contributors.sort_by_key(|(_, count)| Reverse((count.total_size, count.total_count)));
        contributors.truncate(10);
        Self {
            total,
            largest_size_contributors: contributors,
            recording_duration_nanos,
        }
    }

    pub fn size_per_second(&self) -> f64 {
        self.total.total_size as f64 / whole_seconds(self.recording_duration_nanos)
    }
    pub fn counts_per_second(&self) -> f64 {
        self.total.total_count as f64 / whole_seconds(self.recording_duration_nanos)
    }
}

fn whole_seconds(nanos: i64) -> f64 {
    nanos.div_euclid(1_000_000_000) as f64
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAllocationStat {
    pub timestamp_nanos: i64,
    pub thread_name: String,
    #[serde(rename = "allocated")]
    pub total_bytes: i64,
}

#[derive(Debug)]
pub struct ThreadAllocationSummary {
    pub allocations_per_second_by_thread: BTreeMap<String, f64>,
}

impl ThreadAllocationStat {
    pub fn summary(stats: &[Self]) -> ThreadAllocationSummary {
        let mut threads = BTreeMap::new();
        for stat in stats {
            threads
                .entry(&stat.thread_name)
                .and_modify(|pair: &mut (&Self, &Self)| pair.1 = stat)
                .or_insert((stat, stat));
        }
        let allocations_per_second_by_thread = threads
            .into_iter()
            .filter_map(|(name, (first, last))| {
                let seconds = whole_seconds(last.timestamp_nanos - first.timestamp_nanos);
                (seconds > 0.0).then(|| {
                    (
                        name.clone(),
                        last.total_bytes.wrapping_sub(first.total_bytes) as f64 / seconds,
                    )
                })
            })
            .collect();
        ThreadAllocationSummary {
            allocations_per_second_by_thread,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TickTimeStat {
    pub timestamp_nanos: i64,
    pub current_average_nanos: i64,
}
