//! Converts native recorded events into Canvas summary statistics.
use super::Recording;
use super::events::{Event, RecordedEvent};
use super::serialize::JfrResultJsonSerializer;
use super::stats::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader};
use std::path::Path;

#[derive(Debug)]
pub struct JfrStatsResult {
    pub recording_started_nanos: i64,
    pub recording_ended_nanos: i64,
    pub recording_duration_nanos: i64,
    pub world_creation_duration_nanos: Option<i64>,
    pub fps: Vec<FpsStat>,
    pub server_tick_times: Vec<TickTimeStat>,
    pub cpu_load_stats: Vec<CpuLoadStat>,
    pub heap_summary: GcHeapSummary,
    pub thread_allocation_summary: ThreadAllocationSummary,
    pub received_packets_summary: IoSummary<PacketIdentification>,
    pub sent_packets_summary: IoSummary<PacketIdentification>,
    pub written_chunks: IoSummary<ChunkIdentification>,
    pub read_chunks: IoSummary<ChunkIdentification>,
    pub file_writes: FileIOSummary,
    pub file_reads: FileIOSummary,
    pub chunk_gen_stats: Vec<ChunkGenStat>,
    pub structure_gen_stats: Vec<StructureGenStat>,
}

impl JfrStatsResult {
    pub fn chunk_gen_summary(&self) -> Vec<(&str, TimedStatSummary<'_, ChunkGenStat>)> {
        let mut by_status = BTreeMap::<&str, Vec<_>>::new();
        for stat in &self.chunk_gen_stats {
            by_status.entry(&stat.status).or_default().push(stat);
        }
        let mut result: Vec<_> = by_status
            .into_iter()
            .filter_map(|(status, values)| {
                TimedStatSummary::summary(values).map(|summary| (status, summary))
            })
            .collect();
        result.sort_by_key(|(_, summary)| Reverse(summary.total_duration_nanos));
        result
    }

    pub fn as_json(&self) -> String {
        JfrResultJsonSerializer::format(self)
    }
}

pub struct JfrStatsParser;

impl JfrStatsParser {
    pub fn parse(path: &Path) -> io::Result<JfrStatsResult> {
        let recording: Recording = serde_json::from_reader(BufReader::new(File::open(path)?))?;
        Ok(Self::parse_events(recording.events))
    }

    pub fn parse_events(events: impl IntoIterator<Item = RecordedEvent>) -> JfrStatsResult {
        let (mut started, mut ended) = (0_i64, 0_i64);
        let mut world_creation = None;
        let (mut chunk_gen, mut structure_gen, mut fps, mut ticks, mut cpu) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut received = SummaryGroups::<PacketIdentification, MutableCountAndSize>::new();
        let mut sent = SummaryGroups::<PacketIdentification, MutableCountAndSize>::new();
        let mut read_chunks = SummaryGroups::<ChunkIdentification, MutableCountAndSize>::new();
        let mut written_chunks = SummaryGroups::<ChunkIdentification, MutableCountAndSize>::new();
        let (mut reads, mut writes, mut heap, mut allocations) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut gc_count, mut gc_nanos) = (0_usize, 0_i64);

        for event in events {
            if started == 0 || event.start_nanos < started {
                started = event.start_nanos;
            }
            if ended == 0 || event.end_nanos > ended {
                ended = event.end_nanos;
            }
            let duration = event.duration_nanos();
            let timestamp = event.start_nanos;
            match event.event {
                Event::ChunkGeneration(event) => chunk_gen.push(ChunkGenStat {
                    duration_nanos: duration,
                    // Both generation readers use chunkPosX for the second coordinate.
                    chunk_pos: (event.chunk_pos_x, event.chunk_pos_x),
                    world_pos: (event.world_pos_x, event.world_pos_z),
                    status: if event.status.contains(':') {
                        event.status
                    } else {
                        format!("minecraft:{}", event.status)
                    },
                    level: event.level,
                }),
                Event::StructureGeneration(event) => structure_gen.push(StructureGenStat {
                    duration_nanos: duration,
                    chunk_pos: (event.chunk_pos_x, event.chunk_pos_x),
                    structure_name: event.structure,
                    level: event.level,
                    success: event.success,
                }),
                Event::WorldLoadFinished(_) => world_creation = Some(duration),
                Event::ClientFps(event) => fps.push(FpsStat { fps: event.fps }),
                Event::ServerTickTime(event) => ticks.push(TickTimeStat {
                    timestamp_nanos: timestamp,
                    current_average_nanos: event.average_tick_duration_nanos,
                }),
                Event::PacketReceived(event) => {
                    increment(&mut received, event.0.bytes, event.0.into())
                }
                Event::PacketSent(event) => increment(&mut sent, event.0.bytes, event.0.into()),
                Event::ChunkRegionRead(event) => {
                    increment(&mut read_chunks, event.0.bytes, event.0.into())
                }
                Event::ChunkRegionWrite(event) => {
                    increment(&mut written_chunks, event.0.bytes, event.0.into())
                }
                Event::CpuLoad(event) => cpu.push(event),
                Event::GcHeap(mut event) => {
                    event.timestamp_nanos = timestamp;
                    heap.push(event);
                }
                Event::ThreadAllocation(mut event) => {
                    event.timestamp_nanos = timestamp;
                    allocations.push(event);
                }
                Event::FileRead(mut event) => {
                    event.duration_nanos = duration;
                    reads.push(event);
                }
                Event::FileWrite(mut event) => {
                    event.duration_nanos = duration;
                    writes.push(event);
                }
                Event::GarbageCollection => {
                    gc_count += 1;
                    gc_nanos = gc_nanos.wrapping_add(duration);
                }
                Event::NetworkSummary(_) => {}
            }
        }
        let duration = ended.saturating_sub(started);
        JfrStatsResult {
            recording_started_nanos: started,
            recording_ended_nanos: ended,
            recording_duration_nanos: duration,
            world_creation_duration_nanos: world_creation,
            fps,
            server_tick_times: ticks,
            cpu_load_stats: cpu,
            heap_summary: GcHeapStat::summary(duration, &heap, gc_nanos, gc_count),
            thread_allocation_summary: ThreadAllocationStat::summary(&allocations),
            received_packets_summary: io_summary(
                duration,
                received,
                PacketIdentification::java_hash,
            ),
            sent_packets_summary: io_summary(duration, sent, PacketIdentification::java_hash),
            written_chunks: io_summary(duration, written_chunks, ChunkIdentification::java_hash),
            read_chunks: io_summary(duration, read_chunks, ChunkIdentification::java_hash),
            file_writes: FileIOStat::summary(duration, &writes),
            file_reads: FileIOStat::summary(duration, &reads),
            chunk_gen_stats: chunk_gen,
            structure_gen_stats: structure_gen,
        }
    }
}

#[derive(Default)]
pub struct MutableCountAndSize(CountAndSize);

impl MutableCountAndSize {
    pub fn increment(&mut self, bytes: i32) {
        self.0.total_count = self.0.total_count.wrapping_add(1);
        self.0.total_size = self.0.total_size.wrapping_add(i64::from(bytes));
    }

    pub fn to_count_and_size(&self) -> CountAndSize {
        self.0
    }
}

fn increment<T: Ord>(map: &mut SummaryGroups<T, MutableCountAndSize>, bytes: i32, key: T) {
    map.get_or_insert(key).increment(bytes);
}

fn io_summary<T: Ord>(
    duration: i64,
    groups: SummaryGroups<T, MutableCountAndSize>,
    hash: impl Fn(&T) -> i32,
) -> IoSummary<T> {
    IoSummary::new(
        duration,
        groups
            .into_java_order(hash)
            .map(|(key, counts)| (key, counts.to_count_and_size()))
            .collect(),
    )
}
