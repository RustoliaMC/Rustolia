use super::{GameplayActor, HitMob, PlayerLocation};
use crate::{
    auxiliary::EntityPose, chunk::ChunkData, player_data::Item, region::ChunkPos,
    scheduler::TickWorld,
};
use std::collections::HashMap;
use std::sync::Arc;

pub type FailMoveEvents = Arc<dyn Fn(FailMove) -> Option<FailMoveDecision> + Send + Sync>;
pub type ConductEvents = Arc<dyn Fn(i32, Option<String>) -> Option<String> + Send + Sync>;
pub type DragonFlameEvents = Arc<dyn Fn(DragonFlame) -> bool + Send + Sync>;
pub type LootGenerateEvents =
    Arc<dyn Fn(LootGenerate<'_>, Vec<Item>) -> Option<Vec<Item>> + Send + Sync>;
pub type LungeEvents = Arc<dyn Fn(GameplayActor, i32) -> Option<i32> + Send + Sync>;
pub type NaturalSpawnEvents = Arc<dyn Fn(GameplayActor, i32) -> Option<i32> + Send + Sync>;
pub type CriterionRevokeEvents = Arc<dyn Fn(i32, &str, &str) -> bool + Send + Sync>;
pub type LoomSelectEvents = Arc<dyn Fn(GameplayActor, &str) -> Option<String> + Send + Sync>;
pub type StonecutterSelectEvents = Arc<dyn Fn(GameplayActor, &str) -> Option<String> + Send + Sync>;
pub type OrbMergeEvents = Arc<dyn Fn(OrbMerge<'_>) -> bool + Send + Sync>;
pub type AgeLockEvents = Arc<dyn Fn(AgeLock<'_>) -> bool + Send + Sync>;
pub type DragonPhaseEvents = Arc<dyn Fn(DragonPhaseChange) -> Option<i32> + Send + Sync>;
pub type DragonFireballHitEvents = Arc<dyn Fn(DragonFireballHit<'_>) -> bool + Send + Sync>;
pub type SheepDyeEvents = Arc<dyn Fn(SheepWool<'_>, i32, u8) -> Option<u8> + Send + Sync>;
pub type SheepRegrowEvents = Arc<dyn Fn(SheepWool<'_>) -> bool + Send + Sync>;
pub type SlimeGoalEvents = Arc<dyn Fn(SlimeGoalEvent) -> SlimeGoalDecision + Send + Sync>;

#[derive(Clone, Default)]
pub struct PaperEvents {
    pub fail_move: Option<FailMoveEvents>,
    pub conduct: Option<ConductEvents>,
    pub dragon_flame: Option<DragonFlameEvents>,
    pub loot_generate: Option<LootGenerateEvents>,
    pub recipe_predicate: Option<crate::crafting::RecipePredicate>,
    pub lunge: Option<LungeEvents>,
    pub natural_spawn: Option<NaturalSpawnEvents>,
    pub criterion_revoke: Option<CriterionRevokeEvents>,
    pub loom_select: Option<LoomSelectEvents>,
    pub stonecutter_select: Option<StonecutterSelectEvents>,
    pub orb_merge: Option<OrbMergeEvents>,
    pub age_lock: Option<AgeLockEvents>,
    pub dragon_phase: Option<DragonPhaseEvents>,
    pub dragon_fireball_hit: Option<DragonFireballHitEvents>,
    pub sheep_dye: Option<SheepDyeEvents>,
    pub sheep_regrow: Option<SheepRegrowEvents>,
    pub slime_goal: Option<SlimeGoalEvents>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlimeGoal {
    Target,
    Swim,
    Wander,
    ChangeDirection(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlimeGoalDecision {
    Allow,
    Cancel,
    Yaw(f32),
}

pub struct SlimeGoalEvent {
    pub goal: SlimeGoal,
    pub id: i32,
    pub mob: HitMob,
    pub size: u8,
    pub target: Option<i32>,
    pub chunk: Arc<ChunkData>,
    pub owner: Arc<TickWorld>,
}

pub struct AgeLock<'a> {
    pub player: i32,
    pub entity: i32,
    pub mob: HitMob,
    pub age: i32,
    pub proposed: bool,
    pub offhand: bool,
    pub item: &'a Item,
    pub owner: &'a Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}

pub struct DragonPhaseChange {
    pub id: i32,
    pub dragon: HitMob,
    pub previous: i32,
    pub proposed: i32,
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}

pub struct DragonFireballHit<'a> {
    pub fireball_id: i32,
    pub fireball_uuid: [u8; 16],
    pub fireball_pose: EntityPose,
    pub shooter_id: i32,
    pub shooter_snapshot: Option<HitMob>,
    pub shooter: [u8; 16],
    pub cloud: &'a super::CloudProposal,
    pub players: &'a [i32],
    pub mobs: &'a [(i32, HitMob)],
    pub owner: &'a Arc<TickWorld>,
    pub chunks: HashMap<ChunkPos, Arc<ChunkData>>,
}

pub struct OrbMerge<'a> {
    pub world: crate::level::BuiltinDimension,
    pub target: &'a crate::experience::Orb,
    pub source: &'a crate::experience::Orb,
    pub chunks: [Arc<ChunkData>; 2],
}

pub struct SheepWool<'a> {
    pub id: i32,
    pub mob: HitMob,
    pub color: u8,
    pub sheared: bool,
    pub baby: bool,
    pub chunk: Arc<ChunkData>,
    pub owner: &'a Arc<TickWorld>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FailMoveReason {
    MovedIntoUnloadedChunk,
    MovedTooQuickly,
    MovedWrongly,
    ClippedIntoBlock,
}

#[derive(Clone, Copy)]
pub struct FailMove {
    pub player: GameplayActor,
    pub reason: FailMoveReason,
    pub from: PlayerLocation,
    pub to: PlayerLocation,
    pub log_warning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FailMoveDecision {
    pub allowed: bool,
    pub log_warning: bool,
}

pub struct DragonFlame {
    pub dragon_id: i32,
    pub dragon_uuid: [u8; 16],
    pub dragon_pose: EntityPose,
    pub dragon_health: f32,
    pub cloud_id: i32,
    pub cloud_uuid: [u8; 16],
    pub cloud_pos: [f64; 3],
    pub owner: Arc<TickWorld>,
    pub chunk: Arc<ChunkData>,
}

pub struct LootGenerate<'a> {
    pub pos: [i32; 3],
    pub table: &'a str,
    pub definition: Option<serde_json::Value>,
    pub source: Option<(i32, f32)>,
    pub vehicle: Option<&'a super::MoveInventory>,
    pub owner: &'a Arc<TickWorld>,
    pub chunk: &'a ChunkData,
}
