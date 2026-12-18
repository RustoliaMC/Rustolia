//! Aggregation of timing, allocation, and I/O events.
use super::super::results::{java_bucket, java_hash};
use super::Percentiles;
use super::events::{ChunkRegionIoEvent, PacketEvent};
use serde::{Deserialize, Deserializer, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::ops::Add;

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
        let fastest = *sorted.first()?;
        let nanos: Vec<_> = sorted.iter().map(|value| value.duration_nanos()).collect();
        Some(Self {
            fastest,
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
    #[serde(rename = "jvmSystem", deserialize_with = "deserialize_jfr_float")]
    pub jvm: f64,
    #[serde(rename = "jvmUser", deserialize_with = "deserialize_jfr_float")]
    pub user_jvm: f64,
    #[serde(rename = "machineTotal", deserialize_with = "deserialize_jfr_float")]
    pub system: f64,
}

fn deserialize_jfr_float<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    f32::deserialize(deserializer).map(f64::from)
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
        let seconds = whole_seconds(i128::from(duration_nanos));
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum GcTiming {
    #[serde(rename = "Before GC")]
    Before,
    #[serde(rename = "After GC")]
    After,
}

impl<'de> Deserialize<'de> for GcTiming {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let timing = String::deserialize(deserializer)?;
        Ok(if timing.eq_ignore_ascii_case("before gc") {
            Self::Before
        } else {
            Self::After
        })
    }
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
        GcHeapSummary {
            duration_nanos,
            gc_total_duration_nanos,
            total_gcs,
            // Native recordings may omit the heap events needed by the Java calculation.
            allocation_rate_bytes_per_second: Self::allocation_rate(heap_stats).unwrap_or(f64::NAN),
        }
    }

    fn allocation_rate(heap_stats: &[Self]) -> Option<f64> {
        let first = heap_stats.get(1)?;
        let last = heap_stats.last()?;
        let mut before = heap_stats
            .iter()
            .filter(|event| event.timing == GcTiming::Before);
        let mut after = heap_stats
            .iter()
            .filter(|event| event.timing == GcTiming::After);
        // Pair BEFORE[i] with AFTER[i - 1] in the encounter order of each group.
        before.next()?;
        let bytes = before.try_fold(0_i64, |sum, before| {
            let after = after.next()?;
            Some(sum.wrapping_add(before.heap_used.wrapping_sub(after.heap_used)))
        })?;
        Some(bytes as f64 / elapsed_seconds(first.timestamp_nanos, last.timestamp_nanos))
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

impl Add for CountAndSize {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self {
            total_count: self.total_count.wrapping_add(rhs.total_count),
            total_size: self.total_size.wrapping_add(rhs.total_size),
        }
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
        let total = contributors
            .iter()
            .fold(CountAndSize::default(), |total, (_, contribution)| {
                total + *contribution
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
        self.get_total_size() as f64 / whole_seconds(i128::from(self.recording_duration_nanos))
    }

    pub fn counts_per_second(&self) -> f64 {
        self.get_total_count() as f64 / whole_seconds(i128::from(self.recording_duration_nanos))
    }

    pub fn get_total_count(&self) -> i64 {
        self.total.total_count
    }

    pub fn get_total_size(&self) -> i64 {
        self.total.total_size
    }

    pub fn get_counts_per_second(&self) -> f64 {
        self.counts_per_second()
    }

    pub fn get_size_per_second(&self) -> f64 {
        self.size_per_second()
    }

    pub fn largest_size_contributors(&self) -> &[(T, CountAndSize)] {
        &self.largest_size_contributors
    }
}

fn whole_seconds(nanos: i128) -> f64 {
    nanos.div_euclid(1_000_000_000) as f64
}

fn elapsed_seconds(first_nanos: i64, last_nanos: i64) -> f64 {
    whole_seconds(i128::from(last_nanos) - i128::from(first_nanos))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAllocationStat {
    pub timestamp_nanos: i64,
    #[serde(
        default = "unknown_thread",
        deserialize_with = "deserialize_thread_name"
    )]
    pub thread_name: String,
    #[serde(rename = "allocated")]
    pub total_bytes: i64,
}

fn unknown_thread() -> String {
    "unknown".into()
}

fn deserialize_thread_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Option::<String>::deserialize(deserializer).map(|name| name.unwrap_or_else(unknown_thread))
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
                .and_modify(|pair: &mut (&Self, Option<&Self>)| pair.1 = Some(stat))
                .or_insert((stat, None));
        }
        let allocations_per_second_by_thread = threads
            .into_iter()
            .filter_map(|(name, (first, last))| {
                let last = last?;
                let seconds = elapsed_seconds(first.timestamp_nanos, last.timestamp_nanos);
                if seconds <= 0.0 {
                    eprintln!("Thread allocation stat timestamps are not in chronological order for thread {name}, skipping it");
                    return None;
                }
                Some((
                    name.clone(),
                    last.total_bytes.wrapping_sub(first.total_bytes) as f64 / seconds,
                ))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiling::jfr::events::{
        ChunkGenerationEvent, ClientFpsEvent, Event, RecordedEvent, ServerTickTimeEvent,
        StructureGenerationEvent,
    };
    use crate::profiling::jfr::parse::JfrStatsParser;

    const SECOND: i64 = 1_000_000_000;

    #[test]
    fn chunk_gen_and_structure_gen_read_the_canvas_fields() {
        let result = JfrStatsParser::parse_events([
            RecordedEvent {
                start_nanos: 10,
                end_nanos: 30,
                event: Event::ChunkGeneration(ChunkGenerationEvent::new((3, -9), "world", "full")),
            },
            RecordedEvent {
                start_nanos: 30,
                end_nanos: 45,
                event: Event::StructureGeneration(StructureGenerationEvent {
                    chunk_pos_x: -4,
                    chunk_pos_z: 7,
                    structure: "minecraft:fortress".into(),
                    level: "nether".into(),
                    success: false,
                }),
            },
        ]);

        let chunk = &result.chunk_gen_stats[0];
        assert_eq!(TimedStat::duration_nanos(chunk), 20);
        assert_eq!(chunk.chunk_pos, (3, 3));
        assert_eq!(chunk.world_pos, (48, -144));
        assert_eq!(chunk.status, "minecraft:full");
        assert_eq!(chunk.level, "world");

        let structure = &result.structure_gen_stats[0];
        assert_eq!(TimedStat::duration_nanos(structure), 15);
        assert_eq!(structure.chunk_pos, (-4, -4));
        assert_eq!(structure.structure_name, "minecraft:fortress");
        assert_eq!(structure.level, "nether");
        assert!(!structure.success);
    }

    #[test]
    fn chunk_identification_uses_level_dimension_and_distinct_coordinates() {
        let event = ChunkRegionIoEvent::new((-33, 60), "world", "nether", "chunk", 2, 80);
        let id = ChunkIdentification::from(event);
        assert_eq!(
            id,
            ChunkIdentification {
                level: "world".into(),
                dimension: "nether".into(),
                x: -33,
                z: 60,
            }
        );
        assert_ne!(
            id,
            ChunkIdentification {
                x: 60,
                z: -33,
                ..id.clone()
            }
        );
    }

    #[test]
    fn packet_identification_uses_direction_protocol_and_packet_id() {
        let id = PacketIdentification::from(PacketEvent {
            protocol_id: "play".into(),
            packet_direction: "clientbound".into(),
            packet_id: "minecraft:ping".into(),
            remote_address: "localhost".into(),
            bytes: 42,
        });
        assert_eq!(
            id,
            PacketIdentification {
                direction: "clientbound".into(),
                protocol_id: "play".into(),
                packet_id: "minecraft:ping".into(),
            }
        );
        assert_ne!(
            id,
            PacketIdentification {
                direction: "serverbound".into(),
                ..id.clone()
            }
        );
    }

    #[test]
    fn cpu_load_widens_jfr_float_fields() {
        let stat: CpuLoadStat =
            serde_json::from_str(r#"{"jvmSystem":0.1,"jvmUser":0.2,"machineTotal":0.3}"#).unwrap();
        assert_eq!(stat.jvm, f64::from(0.1_f32));
        assert_eq!(stat.user_jvm, f64::from(0.2_f32));
        assert_eq!(stat.system, f64::from(0.3_f32));
    }

    #[test]
    fn fps_and_tick_time_read_the_canvas_fields() {
        let result = JfrStatsParser::parse_events([
            RecordedEvent {
                start_nanos: 400,
                end_nanos: 405,
                event: Event::ClientFps(ClientFpsEvent { fps: 144 }),
            },
            RecordedEvent {
                start_nanos: 420,
                end_nanos: 430,
                event: Event::ServerTickTime(ServerTickTimeEvent::from_millis(12.5)),
            },
        ]);
        assert_eq!(result.fps[0].fps, 144);
        assert_eq!(result.server_tick_times[0].timestamp_nanos, 420);
        assert_eq!(
            result.server_tick_times[0].current_average_nanos,
            12_500_000
        );
    }

    #[derive(Debug)]
    struct Sample(i64, &'static str);

    impl TimedStat for Sample {
        fn duration_nanos(&self) -> i64 {
            self.0
        }
    }

    #[test]
    fn timed_stat_summary_handles_empty_and_singleton_input() {
        assert!(TimedStatSummary::<Sample>::summary(&[]).is_none());
        let values = [Sample(13, "only")];
        let summary = TimedStatSummary::summary(&values).unwrap();
        assert!(std::ptr::eq(summary.fastest, &values[0]));
        assert!(std::ptr::eq(summary.slowest, &values[0]));
        assert!(summary.second_slowest.is_none());
        assert_eq!(summary.count, 1);
        assert_eq!(
            summary.percentiles_nanos,
            [(99, 13.0), (90, 13.0), (75, 13.0), (50, 13.0)]
        );
        assert_eq!(summary.total_duration_nanos, 13);
    }

    #[test]
    fn timed_stat_summary_preserves_ties_and_interpolates_guava_percentiles() {
        let values = [
            Sample(40, "first"),
            Sample(10, "fastest"),
            Sample(30, "middle"),
            Sample(40, "last"),
        ];
        let summary = TimedStatSummary::summary(&values).unwrap();
        assert_eq!(summary.fastest.1, "fastest");
        assert_eq!(summary.slowest.1, "last");
        assert_eq!(summary.second_slowest.unwrap().1, "first");
        assert_eq!(summary.count, 4);
        assert_eq!(summary.total_duration_nanos, 120);
        assert_eq!(
            summary.percentiles_nanos,
            [(99, 40.0), (90, 40.0), (75, 40.0), (50, 35.0)]
        );

        let pair = [Sample(100, "slow"), Sample(0, "fast")];
        let summary = TimedStatSummary::summary(&pair).unwrap();
        assert_eq!(summary.second_slowest.unwrap().1, "fast");
        assert_eq!(
            summary.percentiles_nanos,
            [(99, 99.0), (90, 90.0), (75, 75.0), (50, 50.0)]
        );
    }

    #[test]
    fn file_io_summary_aggregates_paths_and_ranks_the_top_ten() {
        let mut samples: Vec<_> = (1..=12)
            .map(|n| FileIOStat {
                duration_nanos: 3,
                path: Some(format!("file-{n}")),
                bytes: n,
            })
            .collect();
        samples.extend([
            FileIOStat {
                duration_nanos: 5,
                path: Some("file-1".into()),
                bytes: 20,
            },
            FileIOStat {
                duration_nanos: 7,
                path: None,
                bytes: 40,
            },
        ]);
        let summary = FileIOStat::summary(2 * SECOND + SECOND / 2, &samples);
        assert_eq!(summary.total_bytes, 138);
        assert_eq!(summary.counts, 14);
        assert_eq!(summary.bytes_per_second, 69.0);
        assert_eq!(summary.counts_per_second, 7.0);
        assert_eq!(summary.time_spent_in_io_nanos, 48);
        let expected: Vec<_> = [1, 12, 11, 10, 9, 8, 7, 6, 5, 4]
            .into_iter()
            .map(|n| (format!("file-{n}"), if n == 1 { 21 } else { n }))
            .collect();
        assert_eq!(summary.top_ten_contributors_by_total_bytes, expected);
    }

    #[test]
    fn file_io_summary_preserves_java_zero_second_division() {
        let empty = FileIOStat::summary(0, &[]);
        assert_eq!(empty.total_bytes, 0);
        assert_eq!(empty.counts, 0);
        assert_eq!(empty.time_spent_in_io_nanos, 0);
        assert!(empty.bytes_per_second.is_nan());
        assert!(empty.counts_per_second.is_nan());
        assert!(empty.top_ten_contributors_by_total_bytes.is_empty());

        let samples = [FileIOStat {
            duration_nanos: 1,
            path: None,
            bytes: 2,
        }];
        let subsecond = FileIOStat::summary(SECOND - 1, &samples);
        assert_eq!(subsecond.bytes_per_second, f64::INFINITY);
        assert_eq!(subsecond.counts_per_second, f64::INFINITY);
    }

    fn heap(timestamp_nanos: i64, heap_used: i64, timing: GcTiming) -> GcHeapStat {
        GcHeapStat {
            timestamp_nanos,
            heap_used,
            timing,
        }
    }

    #[test]
    fn gc_heap_decodes_before_case_insensitively_and_defaults_other_timings_to_after() {
        let before: GcHeapStat =
            serde_json::from_str(r#"{"timestampNanos":42,"heapUsed":512,"when":"bEfOrE gC"}"#)
                .unwrap();
        assert_eq!(before.timestamp_nanos, 42);
        assert_eq!(before.heap_used, 512);
        assert_eq!(before.timing, GcTiming::Before);
        assert_eq!(
            serde_json::from_str::<GcTiming>(r#""other""#).unwrap(),
            GcTiming::After
        );
        assert_eq!(
            serde_json::to_string(&GcTiming::After).unwrap(),
            r#""After GC""#
        );
    }

    #[test]
    fn gc_heap_summary_pairs_before_with_previous_after_and_uses_whole_seconds() {
        use GcTiming::{After, Before};
        let samples = [
            heap(0, 100, Before),
            heap(SECOND, 40, After),
            heap(2 * SECOND, 150, Before),
            heap(4 * SECOND, 60, After),
            heap(7 * SECOND, 190, Before),
            heap(9 * SECOND + SECOND / 2, 20, After),
        ];
        let summary = GcHeapStat::summary(10_900_000, &samples, 2_900_000, 3);
        assert_eq!(summary.duration_nanos, 10_900_000);
        assert_eq!(summary.gc_total_duration_nanos, 2_900_000);
        assert_eq!(summary.total_gcs, 3);
        assert_eq!(summary.allocation_rate_bytes_per_second, 30.0);
        assert_eq!(summary.gc_overhead(), 0.2_f32);
    }

    #[test]
    fn gc_heap_summary_handles_missing_pairs_and_zero_denominators() {
        use GcTiming::{After, Before};
        let incomplete: [&[GcHeapStat]; 5] = [
            &[],
            &[heap(0, 100, Before)],
            &[heap(0, 40, After), heap(SECOND, 20, After)],
            &[heap(0, 100, Before), heap(SECOND, 150, Before)],
            &[
                heap(0, 100, Before),
                heap(SECOND, 40, After),
                heap(2 * SECOND, 150, Before),
                heap(3 * SECOND, 190, Before),
            ],
        ];
        for samples in incomplete {
            let summary = GcHeapStat::summary(0, samples, 0, 0);
            assert!(summary.allocation_rate_bytes_per_second.is_nan());
            assert!(summary.gc_overhead().is_nan());
        }
        let samples = [
            heap(0, 100, Before),
            heap(1, 40, After),
            heap(2, 150, Before),
        ];
        let summary = GcHeapStat::summary(999_999, &samples, 1_000_000, 1);
        assert_eq!(summary.allocation_rate_bytes_per_second, f64::INFINITY);
        assert_eq!(summary.gc_overhead(), f32::INFINITY);
    }

    #[test]
    fn io_summary_totals_every_contributor_and_ranks_size_then_count() {
        let mut contributors: Vec<_> = (1..=12)
            .map(|n| {
                (
                    n,
                    CountAndSize {
                        total_count: n,
                        total_size: n,
                    },
                )
            })
            .collect();
        contributors.extend([
            (
                13,
                CountAndSize {
                    total_count: 100,
                    total_size: 12,
                },
            ),
            (
                14,
                CountAndSize {
                    total_count: 12,
                    total_size: 12,
                },
            ),
        ]);
        contributors.reverse();
        let summary = IoSummary::new(2 * SECOND + 1, contributors);
        assert_eq!(summary.get_total_count(), 190);
        assert_eq!(summary.get_total_size(), 102);
        assert_eq!(summary.get_counts_per_second(), 95.0);
        assert_eq!(summary.get_size_per_second(), 51.0);
        let ids: Vec<_> = summary
            .largest_size_contributors()
            .iter()
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(ids, [13, 14, 12, 11, 10, 9, 8, 7, 6, 5]);
    }

    #[test]
    fn io_summary_and_count_and_size_follow_java_arithmetic() {
        let empty = IoSummary::<()>::new(0, Vec::new());
        assert_eq!(empty.get_total_count(), 0);
        assert_eq!(empty.get_total_size(), 0);
        assert!(empty.counts_per_second().is_nan());
        assert!(empty.size_per_second().is_nan());
        assert!(empty.largest_size_contributors().is_empty());
        assert!(CountAndSize::default().average_size().is_nan());

        let counts = CountAndSize {
            total_count: 2,
            total_size: 5,
        };
        assert_eq!(counts.average_size(), 2.5);
        let zero = IoSummary::new(0, vec![((), counts)]);
        assert_eq!(zero.counts_per_second(), f64::INFINITY);
        assert_eq!(zero.size_per_second(), f64::INFINITY);
        let negative = IoSummary::new(-1, vec![((), counts)]);
        assert_eq!(negative.counts_per_second(), -2.0);
        assert_eq!(negative.size_per_second(), -5.0);
        let sum = CountAndSize {
            total_count: i64::MAX,
            total_size: i64::MAX,
        } + counts;
        assert_eq!(sum.total_count, i64::MIN + 1);
        assert_eq!(sum.total_size, i64::MIN + 4);
    }

    fn thread(name: &str, timestamp_nanos: i64, total_bytes: i64) -> ThreadAllocationStat {
        ThreadAllocationStat {
            timestamp_nanos,
            thread_name: name.into(),
            total_bytes,
        }
    }

    #[test]
    fn thread_allocation_uses_first_and_last_samples_per_thread() {
        let samples = [
            thread("worker", SECOND, 100),
            thread("main", SECOND, 300),
            thread("worker", 20 * SECOND, 10_000),
            thread("single", 0, 100),
            thread("short", 0, 10),
            thread("backward", SECOND, 10),
            thread("same", 0, 10),
            thread("worker", 3 * SECOND + SECOND / 2, 150),
            thread("main", 2 * SECOND, 275),
            thread("short", SECOND - 1, 20),
            thread("backward", 0, 20),
            thread("same", 0, 20),
        ];
        let summary = ThreadAllocationStat::summary(&samples);
        assert_eq!(
            summary.allocations_per_second_by_thread,
            BTreeMap::from([("main".to_owned(), -25.0), ("worker".to_owned(), 25.0)])
        );
        assert!(
            ThreadAllocationStat::summary(&[])
                .allocations_per_second_by_thread
                .is_empty()
        );
    }

    #[test]
    fn thread_allocation_handles_wide_timestamp_differences() {
        let samples = [
            thread("worker", i64::MIN, 0),
            thread("worker", i64::MAX, 18_446_744_073),
        ];
        let summary = ThreadAllocationStat::summary(&samples);
        assert_eq!(summary.allocations_per_second_by_thread["worker"], 1.0);
    }

    #[test]
    fn thread_allocation_decodes_missing_and_null_names_as_unknown() {
        let first: ThreadAllocationStat =
            serde_json::from_str(r#"{"timestampNanos":0,"allocated":10}"#).unwrap();
        let last: ThreadAllocationStat = serde_json::from_str(
            r#"{"timestampNanos":1000000000,"threadName":null,"allocated":30}"#,
        )
        .unwrap();
        let summary = ThreadAllocationStat::summary(&[first, last]);
        assert_eq!(summary.allocations_per_second_by_thread["unknown"], 20.0);
    }
}
