use std::collections::HashSet;
use std::num::NonZeroI32;

use super::Vec3;

#[path = "entity_type_ids.rs"]
mod entity_type_ids;
#[path = "spawn_registrations.rs"]
mod spawn_registrations;
pub use entity_type_ids::EntityTypeIds;
pub use spawn_registrations::SPAWN_REGISTRATIONS;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
    pub const fn above(self) -> Self {
        Self {
            y: self.y.wrapping_add(1),
            ..self
        }
    }
    pub const fn below(self) -> Self {
        Self {
            y: self.y.wrapping_sub(1),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntitySpawnReason {
    Natural,
    ChunkGeneration,
    Spawner,
    Structure,
    Breeding,
    MobSummoned,
    Jockey,
    Event,
    Conversion,
    Reinforcement,
    Triggered,
    Bucket,
    SpawnItemUse,
    Command,
    Dispenser,
    Patrol,
    TrialSpawner,
    Load,
    DimensionTravel,
}
impl EntitySpawnReason {
    pub const fn is_spawner(self) -> bool {
        matches!(self, Self::Spawner | Self::TrialSpawner)
    }
    pub const fn ignores_light_requirements(self) -> bool {
        matches!(self, Self::TrialSpawner)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntitySpawnRequest {
    pub reason: EntitySpawnReason,
    pub ignore_checks: bool,
}

pub trait EntityProcessor<T> {
    fn process(&mut self, entity: T) -> Option<T>;
}
impl<T, F: FnMut(T) -> Option<T>> EntityProcessor<T> for F {
    fn process(&mut self, entity: T) -> Option<T> {
        self(entity)
    }
}
pub fn keep_entity<T>(entity: T) -> Option<T> {
    Some(entity)
}

pub trait PostSpawnProcessor<T> {
    fn apply(&mut self, target: &mut T);
    fn and_then(mut self, mut after: impl PostSpawnProcessor<T>) -> impl PostSpawnProcessor<T>
    where
        Self: Sized,
    {
        move |target: &mut T| {
            self.apply(target);
            after.apply(target);
        }
    }
}
impl<T, F: FnMut(&mut T)> PostSpawnProcessor<T> for F {
    fn apply(&mut self, target: &mut T) {
        self(target);
    }
}
pub fn noop_post_spawn<T>(_: &mut T) {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateInterval {
    Never,
    Periodic(NonZeroI32),
}

impl UpdateInterval {
    pub const NEVER: Self = Self::Never;
    pub fn periodic(period: i32) -> Self {
        NonZeroI32::new(period).map_or(Self::Never, Self::Periodic)
    }
    pub fn test(self, tick: i32) -> bool {
        match self {
            Self::Never => false,
            Self::Periodic(period) => tick.wrapping_rem(period.get()) == 0,
        }
    }
    pub fn next_interval(self, tick: i32) -> i32 {
        match self {
            Self::Never => 0,
            Self::Periodic(period) => {
                let period = period.get();
                tick.wrapping_div(period)
                    .wrapping_mul(period)
                    .wrapping_add(period)
            }
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Heightmap {
    MotionBlocking,
    #[default]
    MotionBlockingNoLeaves,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SpawnFluid {
    #[default]
    Empty,
    Water,
    Lava,
    Other,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpawnBlock {
    pub fluid: SpawnFluid,
    pub redstone_conductor: bool,
    pub full_collision: bool,
    pub signal_source: bool,
    pub prevents_spawning_inside: bool,
    pub pathfindable_land: bool,
}

pub trait SpawnLevel {
    fn within_border(&self, pos: BlockPos) -> bool;
    fn block(&self, pos: BlockPos) -> SpawnBlock;
    fn valid_spawn_surface(&self, pos: BlockPos, entity: EntityTypeIds) -> bool;
    fn dangerous_block(&self, pos: BlockPos, entity: EntityTypeIds) -> bool;
}

pub trait SpawnPlacementType {
    fn is_spawn_position_ok(
        &self,
        level: &dyn SpawnLevel,
        pos: BlockPos,
        entity: Option<EntityTypeIds>,
    ) -> bool;
    fn adjust_spawn_position(&self, _level: &dyn SpawnLevel, candidate: BlockPos) -> BlockPos {
        candidate
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SpawnPlacementTypes {
    #[default]
    NoRestrictions,
    InWater,
    InLava,
    OnGround,
}

impl SpawnPlacementType for SpawnPlacementTypes {
    fn is_spawn_position_ok(
        &self,
        level: &dyn SpawnLevel,
        pos: BlockPos,
        entity: Option<EntityTypeIds>,
    ) -> bool {
        if *self == Self::NoRestrictions {
            return true;
        }
        let Some(entity) = entity.filter(|_| level.within_border(pos)) else {
            return false;
        };
        match self {
            Self::NoRestrictions => true,
            Self::InWater => {
                level.block(pos).fluid == SpawnFluid::Water
                    && !level.block(pos.above()).redstone_conductor
            }
            Self::InLava => level.block(pos).fluid == SpawnFluid::Lava,
            Self::OnGround => {
                let can_occupy = |pos| {
                    let block = level.block(pos);
                    !block.full_collision
                        && !block.signal_source
                        && block.fluid == SpawnFluid::Empty
                        && !block.prevents_spawning_inside
                        && !level.dangerous_block(pos, entity)
                };
                level.valid_spawn_surface(pos.below(), entity)
                    && can_occupy(pos)
                    && can_occupy(pos.above())
            }
        }
    }

    fn adjust_spawn_position(&self, level: &dyn SpawnLevel, candidate: BlockPos) -> BlockPos {
        if *self == Self::OnGround && level.block(candidate.below()).pathfindable_land {
            candidate.below()
        } else {
            candidate
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnRegistration {
    pub placement: SpawnPlacementTypes,
    pub heightmap: Heightmap,
    /// The vanilla mob rule to evaluate in the server's level and random context.
    pub predicate: &'static str,
}

pub struct SpawnPlacements;
impl SpawnPlacements {
    pub fn registration(entity: EntityTypeIds) -> Option<SpawnRegistration> {
        SPAWN_REGISTRATIONS
            .iter()
            .find_map(|&(id, data)| (id == entity).then_some(data))
    }
    pub fn placement(entity: EntityTypeIds) -> SpawnPlacementTypes {
        Self::registration(entity)
            .map_or(SpawnPlacementTypes::NoRestrictions, |data| data.placement)
    }
    pub fn heightmap(entity: Option<EntityTypeIds>) -> Heightmap {
        entity
            .and_then(Self::registration)
            .map_or(Heightmap::default(), |data| data.heightmap)
    }
    pub fn is_spawn_position_ok(
        entity: EntityTypeIds,
        level: &dyn SpawnLevel,
        pos: BlockPos,
    ) -> bool {
        Self::placement(entity).is_spawn_position_ok(level, pos, Some(entity))
    }
    pub fn check_spawn_rules(
        entity: EntityTypeIds,
        peaceful: bool,
        reason: EntitySpawnReason,
        pos: BlockPos,
        evaluate: impl FnOnce(&'static str, EntityTypeIds, EntitySpawnReason, BlockPos) -> bool,
    ) -> bool {
        (!peaceful || entity.allowed_in_peaceful())
            && Self::registration(entity)
                .is_none_or(|data| evaluate(data.predicate, entity, reason, pos))
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CollisionRule {
    #[default]
    Always,
    Never,
    PushOwnTeam,
    PushOtherTeams,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct EntitySelection {
    pub position: Vec3,
    pub alive: bool,
    pub living: bool,
    pub vehicle: bool,
    pub passenger: bool,
    pub container: bool,
    pub player: bool,
    pub creative: bool,
    pub spectator: bool,
    pub collidable: bool,
    pub pickable: bool,
    pub pushable: bool,
    pub local_player: bool,
    pub affects_spawning: bool,
    pub collision_rule: CollisionRule,
}

#[derive(Debug, Clone, Copy)]
pub struct PushContext {
    pub client_side: bool,
    pub same_team: bool,
    pub player_collisions: bool,
    pub can_collide_with_each_other: bool,
}

pub struct EntitySelector;
impl EntitySelector {
    pub fn entity_still_alive(entity: &EntitySelection) -> bool {
        entity.alive
    }
    pub fn living_entity_still_alive(entity: &EntitySelection) -> bool {
        entity.alive && entity.living
    }
    pub fn entity_not_being_ridden(entity: &EntitySelection) -> bool {
        entity.alive && !entity.vehicle && !entity.passenger
    }
    pub fn container_entity_selector(entity: &EntitySelection) -> bool {
        entity.alive && entity.container
    }
    pub fn no_creative_or_spectator(entity: &EntitySelection) -> bool {
        !(entity.player && (entity.creative || entity.spectator))
    }
    pub fn no_spectators(entity: &EntitySelection) -> bool {
        !entity.spectator
    }
    pub fn can_be_collided_with(entity: &EntitySelection) -> bool {
        !entity.spectator && entity.collidable
    }
    pub fn can_be_picked(entity: &EntitySelection) -> bool {
        entity.pickable
    }
    pub fn is_insomniac(ticks_since_rest: i32, configured_start: i32) -> bool {
        configured_start > 0 && ticks_since_rest.max(1) >= configured_start
    }
    pub fn player_affects_spawning(entity: &EntitySelection) -> bool {
        entity.player && entity.alive && !entity.spectator && entity.affects_spawning
    }
    pub fn within_distance(center: Vec3, distance: f64) -> impl Fn(&EntitySelection) -> bool {
        move |entity| (entity.position - center).length_squared() <= distance * distance
    }
    pub fn pushable_by(
        owner: &EntitySelection,
        other: &EntitySelection,
        context: PushContext,
    ) -> bool {
        use CollisionRule::*;
        let rules = [owner.collision_rule, other.collision_rule];
        !rules.contains(&Never)
            && !other.spectator
            && other.pushable
            && context.can_collide_with_each_other
            && (!context.client_side || other.player && other.local_player)
            && (!other.player || context.player_collisions)
            && (!rules.contains(&PushOwnTeam) || !context.same_team)
            && (!rules.contains(&PushOtherTeams) || context.same_team)
    }
    pub fn not_riding<I: Copy + Eq + std::hash::Hash>(
        mut input: I,
        target: I,
        mut vehicle_of: impl FnMut(I) -> Option<I>,
    ) -> bool {
        let mut seen = HashSet::new();
        while let Some(vehicle) = vehicle_of(input) {
            if vehicle == target {
                return false;
            }
            if !seen.insert(vehicle) {
                break;
            }
            input = vehicle;
        }
        true
    }
}
