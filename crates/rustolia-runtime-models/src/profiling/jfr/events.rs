//! Canvas event names and payloads used by the Rust recording format.
use super::stats::{CpuLoadStat, FileIOStat, GcHeapStat, ThreadAllocationStat};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkGenerationEvent {
    pub world_pos_x: i32,
    pub world_pos_z: i32,
    pub chunk_pos_x: i32,
    pub chunk_pos_z: i32,
    pub status: String,
    pub level: String,
}

impl ChunkGenerationEvent {
    pub fn new((x, z): (i32, i32), level: impl Into<String>, status: impl Into<String>) -> Self {
        Self {
            world_pos_x: x.wrapping_mul(16),
            world_pos_z: z.wrapping_mul(16),
            chunk_pos_x: x,
            chunk_pos_z: z,
            level: level.into(),
            status: status.into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkRegionIoEvent {
    pub region_pos_x: i32,
    pub region_pos_z: i32,
    pub local_pos_x: i32,
    pub local_pos_z: i32,
    pub chunk_pos_x: i32,
    pub chunk_pos_z: i32,
    pub level: String,
    pub dimension: String,
    #[serde(rename = "type")]
    pub storage_type: String,
    pub compression: String,
    pub bytes: i32,
}

impl ChunkRegionIoEvent {
    pub fn new(
        (x, z): (i32, i32),
        level: impl Into<String>,
        dimension: impl Into<String>,
        storage_type: impl Into<String>,
        compression_id: i32,
        bytes: i32,
    ) -> Self {
        Self {
            region_pos_x: x >> 5,
            region_pos_z: z >> 5,
            local_pos_x: x & 31,
            local_pos_z: z & 31,
            chunk_pos_x: x,
            chunk_pos_z: z,
            level: level.into(),
            dimension: dimension.into(),
            storage_type: storage_type.into(),
            compression: format!("standard:{compression_id}"),
            bytes,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ChunkRegionReadEvent(pub ChunkRegionIoEvent);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ChunkRegionWriteEvent(pub ChunkRegionIoEvent);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClientFpsEvent {
    pub fps: i32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSummaryEvent {
    pub remote_address: String,
    pub sent_bytes: i64,
    pub sent_packets: i32,
    pub received_bytes: i64,
    pub received_packets: i32,
}

impl NetworkSummaryEvent {
    pub fn track_sent_packet(&mut self, bytes: i32) {
        self.sent_packets = self.sent_packets.wrapping_add(1);
        self.sent_bytes = self.sent_bytes.wrapping_add(i64::from(bytes));
    }

    pub fn track_received_packet(&mut self, bytes: i32) {
        self.received_packets = self.received_packets.wrapping_add(1);
        self.received_bytes = self.received_bytes.wrapping_add(i64::from(bytes));
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PacketEvent {
    pub protocol_id: String,
    pub packet_direction: String,
    pub packet_id: String,
    pub remote_address: String,
    pub bytes: i32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct PacketReceivedEvent(pub PacketEvent);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
pub struct PacketSentEvent(pub PacketEvent);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerTickTimeEvent {
    #[serde(rename = "averageTickDuration")]
    pub average_tick_duration_nanos: i64,
}

impl ServerTickTimeEvent {
    pub fn from_millis(millis: f32) -> Self {
        Self {
            average_tick_duration_nanos: (millis * 1_000_000.0_f32) as i64,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureGenerationEvent {
    pub chunk_pos_x: i32,
    pub chunk_pos_z: i32,
    pub structure: String,
    pub level: String,
    pub success: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorldLoadFinishedEvent {}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "name", content = "data")]
pub enum Event {
    #[serde(rename = "minecraft.ChunkGeneration")]
    ChunkGeneration(ChunkGenerationEvent),
    #[serde(rename = "minecraft.ChunkRegionRead")]
    ChunkRegionRead(ChunkRegionReadEvent),
    #[serde(rename = "minecraft.ChunkRegionWrite")]
    ChunkRegionWrite(ChunkRegionWriteEvent),
    #[serde(rename = "minecraft.ClientFps")]
    ClientFps(ClientFpsEvent),
    #[serde(rename = "minecraft.NetworkSummary")]
    NetworkSummary(NetworkSummaryEvent),
    #[serde(rename = "minecraft.PacketReceived")]
    PacketReceived(PacketReceivedEvent),
    #[serde(rename = "minecraft.PacketSent")]
    PacketSent(PacketSentEvent),
    #[serde(rename = "minecraft.ServerTickTime")]
    ServerTickTime(ServerTickTimeEvent),
    #[serde(rename = "minecraft.StructureGeneration")]
    StructureGeneration(StructureGenerationEvent),
    #[serde(rename = "minecraft.LoadWorld")]
    WorldLoadFinished(WorldLoadFinishedEvent),
    #[serde(rename = "jdk.CPULoad")]
    CpuLoad(CpuLoadStat),
    #[serde(rename = "jdk.FileRead")]
    FileRead(FileIOStat),
    #[serde(rename = "jdk.FileWrite")]
    FileWrite(FileIOStat),
    #[serde(rename = "jdk.GCHeapSummary")]
    GcHeap(GcHeapStat),
    #[serde(rename = "jdk.GarbageCollection")]
    GarbageCollection,
    #[serde(rename = "jdk.ThreadAllocationStatistics")]
    ThreadAllocation(ThreadAllocationStat),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedEvent {
    pub start_nanos: i64,
    pub end_nanos: i64,
    pub event: Event,
}

impl RecordedEvent {
    pub fn duration_nanos(&self) -> i64 {
        self.end_nanos.saturating_sub(self.start_nanos)
    }
}
