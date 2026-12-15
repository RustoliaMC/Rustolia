//! Simulation boundary for the behavior package.

use super::{
    Memories, MemoryKey, Random, Tick,
    trackers::{PositionTracker, WalkTarget},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}
impl Vec3 {
    pub const ZERO: Self = Self::new(0., 0., 0.);
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    pub fn dot(self, rhs: Self) -> f64 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }
    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }
    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }
    pub fn normalized(self) -> Self {
        let len = self.length();
        if len < 1e-5 || !len.is_finite() {
            Self::ZERO
        } else {
            self * (1. / len)
        }
    }
    pub fn distance_squared(self, rhs: Self) -> f64 {
        (self - rhs).length_squared()
    }
    pub fn block(self) -> BlockPos {
        BlockPos::new(
            self.x.floor() as i32,
            self.y.floor() as i32,
            self.z.floor() as i32,
        )
    }
}
impl std::ops::Add for Vec3 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}
impl std::ops::Sub for Vec3 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}
impl std::ops::Mul<f64> for Vec3 {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
    pub fn offset(self, x: i32, y: i32, z: i32) -> Self {
        Self::new(
            self.x.wrapping_add(x),
            self.y.wrapping_add(y),
            self.z.wrapping_add(z),
        )
    }
    pub fn below(self) -> Self {
        self.offset(0, -1, 0)
    }
    pub fn bottom_center(self) -> Vec3 {
        Vec3::new(
            f64::from(self.x) + 0.5,
            f64::from(self.y),
            f64::from(self.z) + 0.5,
        )
    }
    pub fn center(self) -> Vec3 {
        self.bottom_center() + Vec3::new(0., 0.5, 0.)
    }
    pub fn distance_squared(self, other: Self) -> f64 {
        self.center().distance_squared(other.center())
    }
    pub fn manhattan(self, other: Self) -> i64 {
        i64::from(self.x.abs_diff(other.x))
            + i64::from(self.y.abs_diff(other.y))
            + i64::from(self.z.abs_diff(other.z))
    }
    pub fn section(self) -> Self {
        Self::new(self.x >> 4, self.y >> 4, self.z >> 4)
    }
    pub fn section_center(self) -> Self {
        Self::new((self.x << 4) + 8, (self.y << 4) + 8, (self.z << 4) + 8)
    }
}
/// Canvas's Manhattan shell traversal (positive Z precedes its negative mirror).
pub(crate) fn manhattan_box(
    center: BlockPos,
    x_max: i32,
    y_max: i32,
    z_max: i32,
) -> impl Iterator<Item = BlockPos> {
    let max_depth = x_max.saturating_add(y_max).saturating_add(z_max);
    (0..=max_depth).flat_map(move |depth| {
        let x_bound = x_max.min(depth);
        (-x_bound..=x_bound).flat_map(move |x| {
            let y_bound = y_max.min(depth - x.abs());
            (-y_bound..=y_bound).flat_map(move |y| {
                let z = depth - x.abs() - y.abs();
                [
                    (z <= z_max).then(|| center.offset(x, y, z)),
                    (z > 0 && z <= z_max).then(|| center.offset(x, y, -z)),
                ]
                .into_iter()
                .flatten()
            })
        })
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct EntityId(pub u64);
pub type Dimension = u32;
pub type RaidId = u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlobalPos {
    pub dimension: Dimension,
    pub pos: BlockPos,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Pose {
    #[default]
    Standing,
    Croaking,
    LongJumping,
    Other,
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub position: Vec3,
    pub eye_height: f64,
    pub dimension: Dimension,
    pub kind: &'static str,
    pub category: &'static str,
    pub living: bool,
    pub alive: bool,
    pub dead_or_dying: bool,
    pub baby: bool,
    pub spectator: bool,
    pub vehicle: Option<EntityId>,
    pub root_vehicle: Option<EntityId>,
    pub charge_speed: f32,
    pub kinetic_use_duration: Option<i32>,
    pub using_item: bool,
    pub holds_usable_non_melee_weapon: bool,
    /// Default range of a main-hand projectile weapon the mob can use.
    pub projectile_range: Option<i32>,
    pub on_ground: bool,
    pub in_water: bool,
    pub in_lava: bool,
    pub in_liquid: bool,
    pub on_fire: bool,
    pub pose: Pose,
    pub yaw: f32,
    pub head_yaw: f32,
    pub body_yaw: f32,
    pub view: Vec3,
    pub velocity: Vec3,
    pub width: f32,
    pub gravity: f64,
    pub long_jump_width: f32,
    pub long_jump_height: f32,
    pub jump_strength: f64,
    pub jump_boost: f64,
    pub trading_player: Option<EntityId>,
    pub hurt_recently: bool,
    pub tick_count: Tick,
    pub profession: &'static str,
    pub villager_xp: i32,
    pub villager_level: i32,
    pub excess_food: bool,
    pub wants_food: bool,
    pub main_hand: Option<ItemStack>,
}
impl Default for Entity {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            eye_height: 1.62,
            dimension: 0,
            kind: "",
            category: "",
            living: true,
            alive: true,
            dead_or_dying: false,
            baby: false,
            spectator: false,
            vehicle: None,
            root_vehicle: None,
            charge_speed: 1.,
            kinetic_use_duration: None,
            using_item: false,
            holds_usable_non_melee_weapon: false,
            projectile_range: None,
            on_ground: true,
            in_water: false,
            in_lava: false,
            in_liquid: false,
            on_fire: false,
            pose: Pose::Standing,
            yaw: 0.,
            head_yaw: 0.,
            body_yaw: 0.,
            view: Vec3::new(0., 0., 1.),
            velocity: Vec3::ZERO,
            width: 0.6,
            gravity: 0.08,
            long_jump_width: 0.6,
            long_jump_height: 1.8,
            jump_strength: 0.42,
            jump_boost: 0.,
            trading_player: None,
            hurt_recently: false,
            tick_count: 0,
            profession: "none",
            villager_xp: 0,
            villager_level: 1,
            excess_food: false,
            wants_food: false,
            main_hand: None,
        }
    }
}
impl Entity {
    pub fn eye(&self) -> Vec3 {
        self.position + Vec3::new(0., self.eye_height, 0.)
    }
    pub fn block(&self) -> BlockPos {
        self.position.block()
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemStack {
    pub item: &'static str,
    pub count: u32,
    pub max_stack: u32,
    pub villager_food: bool,
}
#[derive(Clone, Debug)]
pub struct Offer {
    pub cost_a: &'static str,
    pub cost_b: Option<&'static str>,
    pub result: ItemStack,
    pub out_of_stock: bool,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RaidState {
    #[default]
    Active,
    Victory,
    Loss,
    Stopped,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Path {
    pub id: u64,
    pub target: BlockPos,
    pub can_reach: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Poi {
    pub kind: &'static str,
    pub valid_range: i32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Block {
    pub air: bool,
    pub collision: bool,
    pub solid_render: bool,
    pub water_pathfindable: bool,
    pub fluid: Option<&'static str>,
    pub bell: bool,
    pub honey: bool,
    pub jumpable_bed: bool,
    pub immature_crop: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RandomPosition {
    Land {
        horizontal: i32,
        vertical: i32,
    },
    LandVillage {
        horizontal: i32,
        vertical: i32,
    },
    Default {
        horizontal: i32,
        vertical: i32,
    },
    Towards {
        horizontal: i32,
        vertical: i32,
        target: Vec3,
    },
    Away {
        min: f64,
        max: f64,
        vertical: i32,
        target: Vec3,
    },
    AirAndWater {
        horizontal: i32,
        vertical: i32,
        y_offset: i32,
        direction: Vec3,
    },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetReason {
    FollowLeader,
    ClosestPlayer,
    ClosestEntity,
    Invalid,
    Forgot,
    Died,
    OtherLevel,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetDecision {
    Cancel,
    Accept(Option<EntityId>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    NavigateEntity(EntityId, f64),
    NavigatePosition(Vec3, f64),
    NavigatePath(Option<Path>, f32),
    StopNavigation,
    LookAt(Vec3),
    Strafe(f32, f32),
    SetYaw(f32),
    Jump,
    Mount(EntityId),
    Dismount,
    UnRide,
    Aggressive(bool),
    StartUsingMainHand,
    StopUsingItem,
    SwingMainHand,
    MeleeHit(EntityId),
    Pose(Pose),
    DiscardFriction(bool),
    Velocity(Vec3),
    Sound(&'static str, f32, f32),
    UpdateActivityFromSchedule,
    DefaultActivity(&'static str),
    ActivateActivity(&'static str),
    CelebrateSound,
    Firework {
        position: Vec3,
        color: u32,
        flight: u8,
    },
    RingBell(BlockPos),
    DebugPoi(BlockPos),
    ReleasePoi(&'static str, GlobalPos),
    Profession(&'static str),
    RefreshBrain,
    SpawnGolemIfNeeded(Tick, i32),
    Gossip(EntityId, Tick),
    ShowMainHand(Option<ItemStack>),
    MainHandDropChance(f32),
    ThrowItem {
        item: ItemStack,
        position: Vec3,
        velocity: Vec3,
        pickup_delay: u32,
    },
    PlantGrowth(BlockPos, i32),
}

/// Objects returned by queries are snapshots. Commands take effect synchronously
/// so a subsequent query in the same tick sees the new state.
pub trait World {
    fn entity(&self, id: EntityId) -> Option<Entity>;
    fn level_random(&mut self) -> &mut dyn Random;
    fn entity_random(&mut self, _: EntityId) -> &mut dyn Random {
        self.level_random()
    }
    fn shuffle_random(&mut self) -> &mut dyn Random {
        self.level_random()
    }
    fn command(&mut self, id: EntityId, command: Command);
    fn game_time(&self) -> Tick;
    fn behavior_tick_rate(&self, _: EntityId, _: &str) -> Option<Tick> {
        None
    }
    fn brain(&self, _: EntityId) -> Option<&Memories> {
        None
    }
    fn brain_mut(&mut self, _: EntityId) -> Option<&mut Memories> {
        None
    }
    fn owns_entity(&self, _: EntityId) -> bool {
        true
    }
    fn owns_block(&self, _: BlockPos) -> bool {
        true
    }
    fn target_event(
        &mut self,
        _: EntityId,
        target: Option<EntityId>,
        _: TargetReason,
    ) -> TargetDecision {
        TargetDecision::Accept(target)
    }
    fn profession_event(&mut self, _: EntityId, profession: &'static str) -> Option<&'static str> {
        Some(profession)
    }
    fn forgive_dead_players(&self) -> bool {
        true
    }
    fn entity_by_uuid(&self, _: u128) -> Option<EntityId> {
        None
    }
    fn can_attack(&self, _: EntityId, _: EntityId) -> bool {
        false
    }
    fn melee_range(&self, _: EntityId, _: EntityId) -> bool {
        false
    }
    fn block(&self, _: BlockPos) -> Block {
        Block::default()
    }
    /// Query the shape of the state at `state_pos`, evaluated at `shape_pos`.
    fn has_block_collision(&self, _: EntityId, state_pos: BlockPos, _: BlockPos) -> bool {
        self.block(state_pos).collision
    }
    fn block_in_tag(&self, pos: BlockPos, tag: &str) -> bool {
        tag == "jumpable_bed" && self.block(pos).jumpable_bed
    }
    fn fluid_in_tag(&self, position: BlockPos, tag: &str) -> bool {
        self.block(position).fluid == Some(tag)
    }
    fn fluid_deeper_than_jump_threshold(&self, _: EntityId, _: &str) -> bool {
        false
    }
    fn can_see_sky(&self, _: BlockPos) -> bool {
        false
    }
    fn motion_blocking_height(&self, _: BlockPos) -> i32 {
        i32::MAX
    }
    fn loaded_and_can_stand(&self, _: EntityId, _: BlockPos) -> bool {
        false
    }
    fn no_body_collision(&self, _: EntityId) -> bool {
        true
    }
    fn no_collision(&self, _: EntityId, _: Vec3, _: f32, _: f32) -> bool {
        true
    }
    fn has_zero_pathfinding_malus(&self, _: EntityId, _: BlockPos) -> bool {
        false
    }
    /// Supply the AI utility's sampled position for the requested distribution.
    /// Towards and AirAndWater requests use a half-angle of π/2. LandVillage
    /// scores candidate blocks by the negated distance in sections to a village.
    fn random_position(&mut self, _: EntityId, _: RandomPosition) -> Option<Vec3> {
        None
    }
    fn outside_restriction(&self, _: EntityId, _: i32, _: BlockPos) -> bool {
        false
    }
    fn navigation_done(&self, _: EntityId) -> bool {
        true
    }
    fn navigation_stuck(&self, _: EntityId) -> bool {
        false
    }
    fn navigation_path(&self, _: EntityId) -> Option<Path> {
        None
    }
    fn create_path(&mut self, _: EntityId, _: BlockPos, _: i32, _: Option<i32>) -> Option<Path> {
        None
    }
    fn path_to_pois(&mut self, _: EntityId, _: &[(BlockPos, Poi)]) -> Option<Path> {
        None
    }
    fn is_village(&self, pos: BlockPos) -> bool {
        self.sections_to_village(pos.section()) <= 1
    }
    fn sections_to_village(&self, _: BlockPos) -> i32 {
        i32::MAX
    }
    fn poi_at(&self, _: BlockPos) -> Option<Poi> {
        None
    }
    /// Return home POIs within the radius in the host's POI scan order.
    fn home_pois(&self, _: BlockPos, _: i32) -> Vec<(BlockPos, Poi)> {
        Vec::new()
    }
    fn profession_matches_poi(&self, _: EntityId, _: Poi) -> bool {
        false
    }
    fn raid_at(&self, _: BlockPos) -> Option<RaidId> {
        None
    }
    fn raid_state(&self, _: RaidId) -> RaidState {
        RaidState::Stopped
    }
    fn is_activity_active(&self, _: EntityId, _: &str) -> bool {
        false
    }
    fn panic_damage(&self, _: EntityId, damage: &Damage, tag: &str) -> bool {
        damage.0 == tag
    }
    fn offers(&self, _: EntityId) -> Vec<Offer> {
        Vec::new()
    }
    fn inventory(&self, _: EntityId) -> Vec<ItemStack> {
        Vec::new()
    }
    fn split_inventory_stack(&mut self, _: EntityId, _: usize, _: u32) -> Option<ItemStack> {
        None
    }
    fn requested_items(&self, _: EntityId) -> Vec<&'static str> {
        Vec::new()
    }
    fn grow_crop(&mut self, _: EntityId, _: usize, _: BlockPos) -> bool {
        false
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Damage(pub &'static str);

pub struct Context<'a> {
    pub world: &'a mut dyn World,
    pub memory: &'a mut Memories,
    pub actor: EntityId,
    pub timestamp: Tick,
}
impl Context<'_> {
    pub fn entity(&self) -> Entity {
        self.world.entity(self.actor).unwrap_or_default()
    }
    pub fn position(&self) -> Vec3 {
        self.entity().position
    }
    pub fn block(&self) -> BlockPos {
        self.position().block()
    }
    pub fn distance_squared(&self, other: EntityId) -> f64 {
        self.world.entity(other).map_or(f64::INFINITY, |entity| {
            self.position().distance_squared(entity.position)
        })
    }
    pub fn closer_than(&self, other: EntityId, distance: f64) -> bool {
        self.distance_squared(other) < distance * distance
    }
    pub fn emit(&mut self, command: Command) {
        self.world.command(self.actor, command);
    }
    pub fn random(&mut self) -> &mut dyn Random {
        self.world.entity_random(self.actor)
    }
    pub fn random_position(&mut self, request: RandomPosition) -> Option<Vec3> {
        self.world.random_position(self.actor, request)
    }
    pub fn visible(&self, target: EntityId) -> bool {
        self.memory
            .get(VISIBLE)
            .is_some_and(|ids| ids.contains(&target))
    }
}

macro_rules! memories {
    ($($name:ident : $ty:ty = $key:literal),* $(,)?) => {
        $(pub const $name: MemoryKey<$ty> = MemoryKey::new($key);)*
    };
}
memories! {
    LOOK: PositionTracker = "look_target",
    WALK: WalkTarget = "walk_target",
    ATTACK: EntityId = "attack_target",
    ATTACK_COOLDOWN: bool = "attack_cooling_down",
    CANT_REACH: Tick = "cant_reach_walk_target_since",
    VISIBLE: Vec<EntityId> = "nearest_visible_living_entities",
    ADULT: EntityId = "nearest_visible_adult",
    ANGRY_AT: u128 = "angry_at",
    PACIFIED: bool = "pacified",
    PANICKING: bool = "is_panicking",
    HURT_BY: Damage = "hurt_by",
    HURT_BY_ENTITY: EntityId = "hurt_by_entity",
    HOSTILE: EntityId = "nearest_hostile",
    BREED: EntityId = "breed_target",
    RIDE: EntityId = "ride_target",
    TEMPTING: EntityId = "tempting_player",
    TEMPTATION_COOLDOWN: i32 = "temptation_cooldown_ticks",
    GAZE_COOLDOWN: i32 = "gaze_cooldown_ticks",
    CELEBRATE: BlockPos = "celebrate_location",
    DANCING: bool = "dancing",
    DISTURBANCE: BlockPos = "disturbance_location",
    ROAR_TARGET: EntityId = "roar_target",
    LONG_JUMP_MID: bool = "long_jump_mid_jump",
    LONG_JUMP_COOLDOWN: i32 = "long_jump_cooldown_ticks",
    INTERACTION: EntityId = "interaction_target",
    PATH: Path = "path",
    BED: BlockPos = "nearest_bed",
    JOB_SITE: GlobalPos = "job_site",
    POTENTIAL_JOB_SITE: GlobalPos = "potential_job_site",
    HOME: GlobalPos = "home",
    MEETING_POINT: GlobalPos = "meeting_point",
    HIDING_PLACE: GlobalPos = "hiding_place",
    HEARD_BELL_TIME: Tick = "heard_bell_time",
}

pub const NEARBY: MemoryKey<Vec<EntityId>> = MemoryKey::collection("nearest_living_entities");
pub const VISIBLE_BABIES: MemoryKey<Vec<EntityId>> =
    MemoryKey::collection("visible_villager_babies");
