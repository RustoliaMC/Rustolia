use super::{Arc, ChunkData, HitMob, TickWorld};

/// Only RaidTriggerEvent is cancellable. All other actions are notifications.
pub type RaidEvents = Arc<dyn Fn(RaidEvent) -> bool + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidStatus {
    Ongoing,
    Victory,
    Loss,
    Stopped,
}

pub enum RaidAction {
    Trigger(i32),
    Finish(Vec<i32>),
    Stop(&'static str),
    SpawnWave { leader: i32, members: Vec<i32> },
}

/// Owner snapshot. The roster contains the locally loaded raiders and
/// SpawnWave refers to members by id, preserving identity across list views.
pub struct RaidEvent {
    pub id: i32,
    pub center: [i32; 3],
    pub started: bool,
    pub active_ticks: i64,
    pub omen: i32,
    pub groups: i32,
    pub waves: i32,
    pub health: f32,
    pub active: bool,
    pub progress: f32,
    pub remaining: i32,
    pub viewers: Vec<i32>,
    pub status: RaidStatus,
    pub heroes: Vec<[u8; 16]>,
    /// Entity id, snapshot, wave and captain flag.
    pub raiders: Vec<(i32, HitMob, i32, bool)>,
    pub action: RaidAction,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
