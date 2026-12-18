//! Data and world operations consumed by goals and sensors.
use super::memory::{DamageSource, MemoryMap, PositionTracker};
use super::sensing::Sensing;

pub type Vec3 = [f64; 3];
pub type BlockPos = [i32; 3];
pub type EntityId = i32;
pub type Uuid = [u8; 16];

pub fn block_pos(pos: Vec3) -> BlockPos {
    pos.map(|axis| axis.floor() as i32)
}
pub fn bottom_center(pos: BlockPos) -> Vec3 {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]),
        f64::from(pos[2]) + 0.5,
    ]
}
pub fn offset(pos: BlockPos, delta: BlockPos) -> BlockPos {
    std::array::from_fn(|axis| pos[axis].saturating_add(delta[axis]))
}
pub fn distance_sq(a: Vec3, b: Vec3) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct GlobalPos {
    pub dimension: String,
    pub pos: BlockPos,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NavigationKind {
    #[default]
    Ground,
    Amphibious,
    Flying,
    Swimming,
    Other,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Fluid {
    #[default]
    Empty,
    Water,
    Lava,
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub id: String,
    pub solid: bool,
    pub fluid: Fluid,
    pub solid_render: bool,
    pub land_pathfindable: bool,
    pub empty_collision: bool,
    pub wooden_door: bool,
    pub cat_can_lie_on: bool,
    pub cat_can_sit_on: bool,
    pub bed: bool,
    pub water_pathfindable: bool,
    pub bubble_column: bool,
    pub powder_snow: bool,
    pub door_open: Option<bool>,
    pub bed_head: bool,
    pub chest_openers: u32,
    pub lit_furnace: bool,
    pub piglin_repellent: bool,
    pub hoglin_repellent: bool,
    pub lit_campfire: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub kinetic_damage_duration: Option<i32>,
    pub effective_melee_range: Option<(f64, f64)>,
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: EntityId,
    pub uuid: Uuid,
    pub kind: String,
    pub pos: Vec3,
    pub eye_height: f64,
    pub width: f64,
    pub height: f64,
    pub dimension: String,
    pub alive: bool,
    pub living: bool,
    pub baby: bool,
    pub player: bool,
    pub mob: bool,
    pub spectating: bool,
    pub creative: bool,
    pub invisible: bool,
    pub visibility: f64,
    pub invulnerable: bool,
    pub dying: bool,
    pub in_water: bool,
    pub same_team: bool,
    pub attackable: bool,
    pub tame: bool,
    pub leashed: bool,
    pub pending_leash: bool,
    pub followable_friendly: bool,
    pub frog_food: bool,
    pub cube_size: Option<i32>,
    pub undead: bool,
    pub sprinting: bool,
    pub golem_gift_candidate: bool,
    pub golem_gift_recipient: bool,
    pub antenna_empty: bool,
    pub wants_golem: bool,
    pub huntable: bool,
    pub wearing_safe_armor: bool,
    pub holding_loved_item: bool,
    pub zombified: bool,
    pub moved_horizontally_recently: bool,
    pub vehicle: Option<EntityId>,
    pub controlling_passenger: Option<EntityId>,
    pub direction: BlockPos,
    pub motion_direction: BlockPos,
    pub charge_speed: f32,
    pub main_hand: Item,
    pub off_hand: Item,
}

impl Default for Entity {
    fn default() -> Self {
        Self {
            id: 0,
            uuid: [0; 16],
            kind: String::new(),
            pos: [0.0; 3],
            eye_height: 1.62,
            width: 0.6,
            height: 1.8,
            dimension: "minecraft:overworld".into(),
            alive: true,
            living: true,
            baby: false,
            player: false,
            mob: true,
            spectating: false,
            creative: false,
            invisible: false,
            visibility: 1.0,
            invulnerable: false,
            dying: false,
            in_water: false,
            same_team: false,
            attackable: true,
            tame: false,
            leashed: false,
            pending_leash: false,
            followable_friendly: false,
            frog_food: false,
            cube_size: None,
            huntable: false,
            undead: false,
            sprinting: false,
            golem_gift_candidate: false,
            golem_gift_recipient: false,
            antenna_empty: false,
            wants_golem: false,
            wearing_safe_armor: false,
            holding_loved_item: false,
            zombified: false,
            moved_horizontally_recently: false,
            vehicle: None,
            controlling_passenger: None,
            direction: [0, 0, 1],
            motion_direction: [0, 0, 1],
            charge_speed: 1.0,
            main_hand: Item::default(),
            off_hand: Item::default(),
        }
    }
}

impl Entity {
    pub fn is(&self, kind: &str) -> bool {
        self.kind.strip_prefix("minecraft:").unwrap_or(&self.kind) == kind
    }
    pub fn eyes(&self) -> Vec3 {
        [self.pos[0], self.pos[1] + self.eye_height, self.pos[2]]
    }
    pub fn distance_sq(&self, other: &Self) -> f64 {
        distance_sq(self.pos, other.pos)
    }
    pub fn intersects_inflated(&self, other: &Self, by: Vec3) -> bool {
        let widths = (self.width + other.width) / 2.0;
        (self.pos[0] - other.pos[0]).abs() < widths + by[0]
            && (self.pos[2] - other.pos[2]).abs() < widths + by[2]
            && self.pos[1] - by[1] < other.pos[1] + other.height
            && other.pos[1] < self.pos[1] + self.height + by[1]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub nodes: Vec<BlockPos>,
    pub next_node: usize,
    pub target: BlockPos,
    pub reachable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Destination {
    Position(Vec3),
    Entity(EntityId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetReason {
    ClosestPlayer,
    ClosestEntity,
    Tempt,
    ForgetTarget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetDecision {
    Cancel,
    Set(Option<EntityId>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Navigate(Destination, f64),
    FollowPath(Option<Path>, f64),
    StopNavigation,
    Look(PositionTracker, f32, f32),
    LookPosition(Vec3, f32, f32),
    DirectLook(EntityId, f32, f32),
    Jump,
    SetVelocity(Vec3),
    /// Start or cancel drawing the equipped crossbow.
    ChargeCrossbow {
        off_hand: bool,
        active: bool,
    },
    LoadCrossbow {
        off_hand: bool,
    },
    FireCrossbow {
        target: EntityId,
        off_hand: bool,
        speed: f32,
    },
    /// None clears the break overlay.
    DoorCracks(BlockPos, Option<u8>),
    /// Swing and play the wooden door hit sound.
    HitDoor(BlockPos),
    /// Remove the door and play the crash sound and block particles.
    BreakDoor(BlockPos),
    MoveControl(Vec3, f64),
    MoveRelative(f32),
    MoveByVelocity,
    /// Equips the antenna slot and marks the item as a guaranteed drop.
    EquipGolemAntenna(EntityId, Item),
    TeleportToOwner(EntityId),
    Door(BlockPos, bool),
    OfferFlower(bool),
    Sit(bool),
    Lie(bool),
    Aggressive(bool),
    UseMainHand(bool),
    EquipMainHand(Item),
    Sound(String, f32, f32),
    /// Resets the entity's target and starts a new species-specific anger timer.
    ResetAnger(EntityId),
    AvoidSun(bool),
    /// Swings the equipped weapon and damages the target through the world combat rules.
    MeleeAttack(EntityId),
}

pub trait AiRandom {
    fn bounded(&mut self, bound: u32) -> u32;
    fn boolean(&mut self) -> bool {
        self.bounded(2) != 0
    }
    fn float(&mut self) -> f32;
    fn double(&mut self) -> f64;
}

/// Java's legacy 48-bit random source. Callers can supply a different mob random source.
#[derive(Debug, Clone)]
pub struct LegacyRandom(u64);

impl LegacyRandom {
    const MULTIPLIER: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;
    pub fn new(seed: i64) -> Self {
        Self((seed as u64 ^ Self::MULTIPLIER) & Self::MASK)
    }
    fn bits(&mut self, count: u32) -> u32 {
        self.0 = self.0.wrapping_mul(Self::MULTIPLIER).wrapping_add(11) & Self::MASK;
        (self.0 >> (48 - count)) as u32
    }
}

impl AiRandom for LegacyRandom {
    fn bounded(&mut self, bound: u32) -> u32 {
        let bound = bound.clamp(1, i32::MAX as u32);
        if bound.is_power_of_two() {
            return ((u64::from(bound) * u64::from(self.bits(31))) >> 31) as u32;
        }
        loop {
            let bits = self.bits(31);
            let value = bits % bound;
            if bits - value <= i32::MAX as u32 - (bound - 1) {
                return value;
            }
        }
    }
    fn boolean(&mut self) -> bool {
        self.bits(1) != 0
    }
    fn float(&mut self) -> f32 {
        self.bits(24) as f32 / (1 << 24) as f32
    }
    fn double(&mut self) -> f64 {
        let bits = (u64::from(self.bits(26)) << 27) | u64::from(self.bits(27));
        bits as f64 / (1u64 << 53) as f64
    }
}

pub struct Agent {
    pub body: Entity,
    pub brain: MemoryMap,
    pub sensing: Sensing,
    pub target: Option<EntityId>,
    pub owner: Option<EntityId>,
    pub trading_player: Option<EntityId>,
    pub last_hurt_by: Option<EntityId>,
    pub last_hurt_timestamp: i32,
    pub anger_target: Option<Uuid>,
    pub anger_end_time: i64,
    pub home: Option<(BlockPos, f64)>,
    pub navigation: NavigationKind,
    pub navigation_done: bool,
    pub path: Option<Path>,
    pub horizontal_collision: bool,
    pub on_ground: bool,
    pub in_water: bool,
    pub air_supply: i32,
    pub has_helmet: bool,
    pub in_powder_snow: bool,
    pub was_in_powder_snow: bool,
    pub aggressive: bool,
    pub active_raid: bool,
    pub armadillo_can_stay_rolled: bool,
    pub moving_target: Option<BlockPos>,
    pub navigation_target: Option<BlockPos>,
    pub on_fire: bool,
    pub hurt_time: i32,
    pub last_damage_source: Option<DamageSource>,
    pub ordered_to_sit: bool,
    pub sitting: bool,
    pub lying: bool,
    pub using_item: bool,
    pub water_malus: f32,
    pub no_action_time: i32,
    pub follow_range: f64,
    pub tempt_range: f64,
    pub max_head_pitch: f32,
    pub head_rotation_speed: f32,
    pub view: Vec3,
    pub can_open_doors: bool,
    pub secondary_poi_blocks: Vec<String>,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            body: Entity::default(),
            brain: MemoryMap::default(),
            sensing: Sensing::default(),
            target: None,
            owner: None,
            trading_player: None,
            last_hurt_by: None,
            last_hurt_timestamp: 0,
            anger_target: None,
            anger_end_time: -1,
            home: None,
            navigation: NavigationKind::Ground,
            navigation_done: true,
            path: None,
            horizontal_collision: false,
            on_ground: true,
            in_water: false,
            air_supply: 300,
            has_helmet: false,
            in_powder_snow: false,
            was_in_powder_snow: false,
            aggressive: false,
            active_raid: false,
            armadillo_can_stay_rolled: false,
            moving_target: None,
            navigation_target: None,
            on_fire: false,
            hurt_time: 0,
            last_damage_source: None,
            ordered_to_sit: false,
            sitting: false,
            lying: false,
            using_item: false,
            water_malus: 8.0,
            no_action_time: 0,
            follow_range: 16.0,
            tempt_range: 10.0,
            max_head_pitch: 40.0,
            head_rotation_speed: 10.0,
            view: [0.0, 0.0, 1.0],
            can_open_doors: false,
            secondary_poi_blocks: Vec::new(),
        }
    }
}

/// Implement queries against the active world and apply effects through its controllers.
/// Entity lists retain world iteration order. POI and path searches use the world's navigation rules.
pub trait World {
    fn entity(&self, _id: EntityId) -> Option<Entity> {
        None
    }
    fn entities(&self, _body: &Entity, _inflation: Vec3) -> Vec<Entity> {
        Vec::new()
    }
    fn root_vehicle(&self, body: &Entity) -> Entity {
        let mut root = body.clone();
        let mut seen = std::collections::HashSet::from([body.id]);
        while let Some(parent) = root.vehicle.and_then(|id| self.entity(id)) {
            if !seen.insert(parent.id) {
                break;
            }
            root = parent;
        }
        root
    }
    fn anger_alert_entities(&self, body: &Entity, inflation: Vec3) -> Vec<Entity> {
        let origin = body.pos;
        self.entities(body, inflation.map(|axis| axis + 1.0))
            .into_iter()
            .filter(|entity| {
                let half_width = entity.width / 2.0;
                let extents = [half_width, entity.height, half_width];
                let lower = [half_width, 0.0, half_width];
                (0..3).all(|i| {
                    entity.pos[i] + extents[i] > origin[i] - inflation[i]
                        && entity.pos[i] - lower[i] < origin[i] + 1.0 + inflation[i]
                })
            })
            .collect()
    }
    fn local_players(&self, body: &Entity) -> Vec<Entity> {
        self.entities(body, [f64::INFINITY; 3])
            .into_iter()
            .filter(|e| e.player)
            .collect()
    }
    fn block(&self, _pos: BlockPos) -> Block {
        Block::default()
    }
    fn min_y(&self) -> i32 {
        -64
    }
    fn max_y(&self) -> i32 {
        319
    }
    fn game_time(&self) -> i64 {
        0
    }
    fn world_random_float(&mut self) -> Option<f32> {
        None
    }
    fn world_random_int(&mut self, _bound: u32) -> Option<u32> {
        None
    }
    fn is_bright_outside(&self) -> bool {
        false
    }
    fn hard_difficulty(&self) -> bool {
        false
    }
    fn mob_griefing(&self) -> bool {
        true
    }
    fn velocity(&self, _entity: &Entity) -> Vec3 {
        [0.; 3]
    }
    /// Yaw and pitch in degrees.
    fn rotation(&self, _entity: &Entity) -> [f32; 2] {
        [0.; 2]
    }
    /// Includes Quick Charge modifiers.
    fn crossbow_charge_ticks(&self, _item: &Item) -> u32 {
        25
    }
    fn peaceful(&self) -> bool {
        false
    }
    fn can_see_sky(&self, _pos: BlockPos) -> bool {
        false
    }
    fn owns_entity(&self, _entity: &Entity) -> bool {
        true
    }
    fn is_passenger_of(&self, rider: &Entity, vehicle: EntityId) -> bool {
        rider.vehicle == Some(vehicle)
    }
    fn is_riding(&self, rider: &Entity, vehicle: EntityId) -> bool {
        let mut next = rider.vehicle;
        let mut seen = std::collections::HashSet::from([rider.id]);
        while let Some(id) = next {
            if id == vehicle {
                return true;
            }
            if !seen.insert(id) {
                break;
            }
            next = self.entity(id).and_then(|entity| entity.vehicle);
        }
        false
    }
    fn unable_to_move_to_owner(&self, agent: &Agent, owner: &Entity) -> bool {
        agent.ordered_to_sit
            || agent.body.vehicle.is_some()
            || agent.body.leashed
            || agent.body.pending_leash
            || owner.spectating
    }
    fn should_try_teleport_to_owner(&self, agent: &Agent, owner: &Entity) -> bool {
        agent.body.distance_sq(owner) >= 144.0
    }
    fn has_chunk_at(&self, _pos: BlockPos) -> bool {
        true
    }
    fn motion_blocking_height(&self, pos: BlockPos) -> BlockPos {
        pos
    }
    fn is_air(&self, pos: BlockPos) -> bool {
        let block = self.block(pos);
        block.id.is_empty() || block.id == "minecraft:air"
    }
    fn same_mob_class(&self, first: &Entity, second: &Entity) -> bool {
        first.kind == second.kind
    }
    fn wanted_look(&self, _entity: EntityId) -> Option<Vec3> {
        None
    }
    fn line_of_sight(&self, _body: &Entity, _target: &Entity) -> bool {
        true
    }
    fn can_attack(&self, _body: &Entity, entity: &Entity) -> bool {
        self.owns_entity(entity)
            && entity.alive
            && entity.attackable
            && !entity.invulnerable
            && !entity.creative
            && !entity.spectating
            && (!entity.player || !self.peaceful())
    }
    fn visibility_percent(&self, _body: &Entity, target: &Entity) -> f64 {
        target.visibility
    }
    fn within_world_border(&self, _entity: &Entity) -> bool {
        true
    }
    fn warden_can_target(&self, _body: &Entity, target: &Entity) -> bool {
        target.living
            && self.owns_entity(target)
            && !target.spectating
            && !target.creative
            && !target.same_team
            && !target.is("warden")
            && !target.is("armor_stand")
            && !target.invulnerable
            && !target.dying
            && target.alive
            && self.within_world_border(target)
    }
    fn path_malus(&self, _agent: &Agent, _pos: BlockPos) -> f32 {
        0.0
    }
    fn stable_destination(&self, _agent: &Agent, pos: BlockPos) -> bool {
        self.block(offset(pos, [0, -1, 0])).solid_render
    }
    fn walk_target_value(&self, _agent: &Agent, _pos: BlockPos) -> f64 {
        0.0
    }
    fn sections_to_village(&self, _section: BlockPos) -> i32 {
        i32::MAX
    }
    fn is_village(&self, pos: BlockPos) -> bool {
        self.sections_to_village(pos.map(|i| i >> 4)) <= 1
    }
    fn is_close_to_village(&self, pos: BlockPos, distance: i32) -> bool {
        self.sections_to_village(pos.map(|i| i >> 4)) <= distance
    }
    fn occupied_village_pois(&self, pos: BlockPos, radius: i32) -> Vec<BlockPos> {
        self.occupied_pois(pos, radius)
    }
    fn occupied_pois(&self, _pos: BlockPos, _radius: i32) -> Vec<BlockPos> {
        Vec::new()
    }
    fn home_pois(&self, _pos: BlockPos, _radius: i32) -> Vec<BlockPos> {
        Vec::new()
    }
    fn poi_exists(&self, _pos: BlockPos) -> bool {
        false
    }
    fn create_path_to_entity(
        &mut self,
        agent: &Agent,
        target: &Entity,
        reach: i32,
    ) -> Option<Path> {
        self.create_path(agent, &[block_pos(target.pos)], reach)
    }
    fn create_path_to_pois(&mut self, agent: &Agent, targets: &[BlockPos]) -> Option<Path> {
        self.create_path(agent, targets, 1)
    }
    fn create_path(&mut self, _agent: &Agent, _targets: &[BlockPos], _reach: i32) -> Option<Path> {
        None
    }
    fn can_stand_on_powder_snow(&self, _agent: &Agent) -> bool {
        false
    }
    fn can_land_on(&self, _agent: &Agent, pos: BlockPos) -> bool {
        self.block(offset(pos, [0, -1, 0])).solid_render
    }
    fn is_food(&self, _agent: &Agent, _item: &Item) -> bool {
        false
    }
    fn entity_in_tag(&self, _entity: &Entity, _tag: &str) -> bool {
        false
    }
    fn wants_to_pick_up(&self, _agent: &Agent, _item_entity: &Entity) -> bool {
        false
    }
    fn item_in_tag(&self, _item: &Item, _tag: &str) -> bool {
        false
    }
    fn universal_anger(&self) -> bool {
        false
    }
    fn melee_attack_range(&self, agent: &Agent, target: &Entity) -> bool {
        let (min_range, max_range) = agent
            .body
            .main_hand
            .effective_melee_range
            .unwrap_or((0.0, f64::from(2.04_f32).sqrt() - f64::from(0.6_f32)));
        let mount = agent.body.vehicle.and_then(|id| self.entity(id));
        let intersects = |range: f64| {
            [0, 2].into_iter().all(|axis| {
                let mut min = agent.body.pos[axis] - agent.body.width / 2.0;
                let mut max = agent.body.pos[axis] + agent.body.width / 2.0;
                if let Some(mount) = &mount {
                    min = min.min(mount.pos[axis] - mount.width / 2.0);
                    max = max.max(mount.pos[axis] + mount.width / 2.0);
                }
                min - range < target.pos[axis] + target.width / 2.0
                    && target.pos[axis] - target.width / 2.0 < max + range
            }) && agent.body.pos[1] < target.pos[1] + target.height
                && target.pos[1] < agent.body.pos[1] + agent.body.height
        };
        intersects(max_range) && (min_range <= 0.0 || !intersects(min_range))
    }
    fn sensor_rate(&self, _body: &Entity, _config_key: &str) -> Option<i64> {
        None
    }
    fn target_event(
        &mut self,
        _body: EntityId,
        target: Option<EntityId>,
        _reason: TargetReason,
    ) -> TargetDecision {
        TargetDecision::Set(target)
    }
    fn apply(&mut self, _agent: &mut Agent, _effect: Effect) {}
    fn navigate(&mut self, agent: &mut Agent, destination: Destination, speed: f64) -> bool {
        self.apply(agent, Effect::Navigate(destination, speed));
        !agent.navigation_done
    }
}

pub struct Context<'a> {
    pub agent: &'a mut Agent,
    pub world: &'a mut dyn World,
    pub random: &'a mut dyn AiRandom,
}

impl Context<'_> {
    pub fn pos(&self) -> BlockPos {
        block_pos(self.agent.body.pos)
    }
    pub fn entity(&self, id: Option<EntityId>) -> Option<Entity> {
        self.world.entity(id?)
    }
    pub fn attack_target(&self) -> Option<Entity> {
        self.entity(self.agent.target).filter(|entity| {
            self.world.owns_entity(entity)
                && self.world.can_attack(&self.agent.body, entity)
                && !(entity.player && (entity.creative || entity.spectating))
        })
    }
    pub fn nearby(&self, inflation: Vec3) -> Vec<Entity> {
        self.world
            .entities(&self.agent.body, inflation)
            .into_iter()
            .filter(|entity| {
                entity.id != self.agent.body.id
                    && entity.dimension == self.agent.body.dimension
                    && self.agent.body.intersects_inflated(entity, inflation)
            })
            .collect()
    }
    pub fn reset_anger(&mut self, id: EntityId) {
        if id == self.agent.body.id {
            self.agent.last_hurt_by = None;
            self.agent.anger_target = None;
            self.set_target(None, TargetReason::ForgetTarget);
            self.agent.anger_end_time = -1;
        }
        self.effect(Effect::ResetAnger(id));
    }
    pub fn effect(&mut self, effect: Effect) {
        match &effect {
            Effect::StopNavigation => {
                self.agent.navigation_done = true;
                self.agent.path = None;
            }
            Effect::FollowPath(path, _) => {
                self.agent.navigation_done = path
                    .as_ref()
                    .is_none_or(|path| path.next_node >= path.nodes.len());
                self.agent.navigation_target = path.as_ref().map(|path| path.target);
                self.agent.path = path.clone();
            }
            Effect::Aggressive(value) => self.agent.aggressive = *value,
            Effect::Sit(value) => self.agent.sitting = *value,
            Effect::Lie(value) => self.agent.lying = *value,
            Effect::ChargeCrossbow { active, .. } => self.agent.using_item = *active,
            Effect::LoadCrossbow { .. } => self.agent.using_item = false,
            Effect::UseMainHand(value) => self.agent.using_item = *value,
            Effect::EquipMainHand(item) => self.agent.body.main_hand = item.clone(),
            _ => {}
        }
        self.world.apply(self.agent, effect);
    }
    pub fn navigate(&mut self, pos: Vec3, speed: f64) -> bool {
        self.world
            .navigate(self.agent, Destination::Position(pos), speed)
    }
    pub fn follow(&mut self, entity: EntityId, speed: f64) -> bool {
        self.world
            .navigate(self.agent, Destination::Entity(entity), speed)
    }
    pub fn look(&mut self, target: EntityId, yaw: f32, pitch: f32) {
        self.effect(Effect::Look(
            PositionTracker::Entity {
                id: target,
                track_eye: true,
            },
            yaw,
            pitch,
        ));
    }
    pub fn set_target(&mut self, target: Option<EntityId>, reason: TargetReason) {
        if self.agent.target == target {
            return;
        }
        let valid = |world: &dyn World, id| {
            world.entity(id).is_some_and(|entity| {
                world.owns_entity(&entity)
                    && world.can_attack(&self.agent.body, &entity)
                    && !(entity.player && (entity.creative || entity.spectating))
            })
        };
        if target
            .and_then(|id| self.world.entity(id))
            .is_some_and(|entity| !self.world.owns_entity(&entity))
        {
            return;
        }
        let checked = target.filter(|&id| valid(self.world, id));
        let reason = if checked != target {
            TargetReason::ForgetTarget
        } else {
            reason
        };
        if let TargetDecision::Set(target) =
            self.world.target_event(self.agent.body.id, checked, reason)
        {
            self.agent.target = target.filter(|&id| valid(self.world, id));
        }
    }
    pub fn sees(&mut self, target: &Entity) -> bool {
        self.agent.sensing.has_line_of_sight(target.id, || {
            self.world.line_of_sight(&self.agent.body, target)
        })
    }
}
