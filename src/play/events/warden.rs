use super::{Arc, ChunkData, HitMob, TickWorld};

/// Returning None cancels Warden.increaseAngerAt. The reply is an
/// absolute level for the identified target, not an increment.
pub type WardenAngerEvents = Arc<dyn Fn(WardenAngerEvent) -> Option<i32> + Send + Sync>;

pub struct WardenAngerEvent {
    pub entity: i32,
    pub mob: HitMob,
    pub target: i32,
    /// None identifies a player in this dimension.
    pub target_mob: Option<HitMob>,
    pub old: i32,
    pub new: i32,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}
