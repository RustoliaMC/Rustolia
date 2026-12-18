use super::super::sensing::Targeting;
use super::super::util::GoalUtils;
use super::super::world::{
    Agent, BlockPos, Context, Effect, Entity, EntityId, Item, Path, TargetReason, Vec3, block_pos,
    distance_sq, offset,
};
use super::{Flag, Flags, Goal};

const MOVE_LOOK: Flags = Flags::of(Flag::Move).with(Flag::Look);

#[derive(Default)]
pub struct DoorInteractGoal {
    door: BlockPos,
    has_door: bool,
    passed: bool,
    direction: [f32; 2],
}

impl DoorInteractGoal {
    pub fn door_position(&self) -> Option<BlockPos> {
        self.has_door.then_some(self.door)
    }
    pub fn is_open(&mut self, cx: &Context<'_>) -> bool {
        if !self.has_door {
            return false;
        }
        if let Some(open) = cx.world.block(self.door).door_open {
            open
        } else {
            self.has_door = false;
            false
        }
    }
    pub fn set_open(&self, cx: &mut Context<'_>, open: bool) {
        if self.has_door && cx.world.block(self.door).door_open.is_some() {
            cx.effect(Effect::Door(self.door, open));
        }
    }
    fn vector(&self, cx: &Context<'_>) -> [f32; 2] {
        let [x, _, z] = cx.agent.body.pos;
        [
            (f64::from(self.door[0]) + 0.5 - x) as f32,
            (f64::from(self.door[2]) + 0.5 - z) as f32,
        ]
    }
}
impl Goal for DoorInteractGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if !GoalUtils::has_ground_path_navigation(cx.agent) || !cx.agent.horizontal_collision {
            return false;
        }
        let Some(path) = cx
            .agent
            .path
            .as_ref()
            .filter(|path| path.next_node < path.nodes.len())
        else {
            return false;
        };
        for &node in path.nodes.iter().take(path.next_node.saturating_add(2)) {
            self.door = offset(node, [0, 1, 0]);
            let [x, y, z] = cx.agent.body.pos;
            let distance = distance_sq(
                [x, y, z],
                [f64::from(self.door[0]), y, f64::from(self.door[2])],
            );
            if distance <= 2.25 {
                self.has_door = cx.world.block(self.door).wooden_door;
                if self.has_door {
                    return true;
                }
            }
        }
        self.door = offset(cx.pos(), [0, 1, 0]);
        self.has_door = cx.world.block(self.door).wooden_door;
        self.has_door
    }
    fn can_continue_to_use(&mut self, _: &mut Context<'_>) -> bool {
        !self.passed
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.passed = false;
        self.direction = self.vector(cx);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        let [x, z] = self.vector(cx);
        if self.direction[0] * x + self.direction[1] * z < 0.0 {
            self.passed = true;
        }
    }
}

pub struct OpenDoorGoal {
    door: DoorInteractGoal,
    close_door: bool,
    forget_time: i32,
}
impl OpenDoorGoal {
    pub fn new(close_after: bool) -> Self {
        Self {
            door: DoorInteractGoal::default(),
            close_door: close_after,
            forget_time: 0,
        }
    }
}
impl Goal for OpenDoorGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.door.can_use(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.close_door && self.forget_time > 0 && self.door.can_continue_to_use(cx)
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.forget_time = 20;
        self.door.set_open(cx, true);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.door.set_open(cx, false);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.forget_time = self.forget_time.saturating_sub(1);
        self.door.tick(cx);
    }
}

pub struct TradeWithPlayerGoal;
impl Goal for TradeWithPlayerGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Jump).with(Flag::Move)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.agent.body.alive
            && !cx.agent.in_water
            && cx.agent.on_ground
            && cx.agent.hurt_time <= 0
            && cx
                .entity(cx.agent.trading_player)
                .is_some_and(|player| cx.agent.body.distance_sq(&player) <= 16.0)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::StopNavigation);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        cx.agent.trading_player = None;
    }
}

struct LookAt {
    target: Option<EntityId>,
    max_distance: f32,
    ticks: i32,
}

impl LookAt {
    fn new(max_distance: f32) -> Self {
        Self {
            target: None,
            max_distance,
            ticks: 0,
        }
    }
    fn can_continue(&self, cx: &Context<'_>) -> bool {
        cx.entity(self.target).is_some_and(|entity| {
            entity.alive
                && cx.agent.body.distance_sq(&entity)
                    <= f64::from(self.max_distance * self.max_distance)
                && self.ticks > 0
        })
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.ticks = super::reduced_tick_delay(40 + cx.random.bounded(40) as i32);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        if let Some(entity) = cx.entity(self.target).filter(|entity| entity.alive) {
            cx.effect(Effect::LookPosition(
                entity.eyes(),
                cx.agent.head_rotation_speed,
                cx.agent.max_head_pitch,
            ));
            self.ticks = self.ticks.saturating_sub(1);
        }
    }
}

pub struct InteractGoal {
    look: LookAt,
    filter: Box<dyn Fn(&Entity) -> bool>,
    players_only: bool,
    probability: f32,
}
impl InteractGoal {
    pub fn new(distance: f32, filter: impl Fn(&Entity) -> bool + 'static) -> Self {
        Self::with_probability(distance, 0.02, filter)
    }
    pub fn with_probability(
        distance: f32,
        probability: f32,
        filter: impl Fn(&Entity) -> bool + 'static,
    ) -> Self {
        Self {
            look: LookAt::new(distance),
            filter: Box::new(filter),
            players_only: false,
            probability,
        }
    }
    pub fn players(distance: f32, probability: f32) -> Self {
        Self {
            players_only: true,
            ..Self::with_probability(distance, probability, |e| e.player)
        }
    }
}
impl Goal for InteractGoal {
    fn flags(&self) -> Flags {
        MOVE_LOOK
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if cx.random.float() >= self.probability {
            return false;
        }
        let distance = f64::from(self.look.max_distance);
        let candidates = if self.players_only {
            cx.world.local_players(&cx.agent.body)
        } else {
            cx.nearby([distance, 3.0, distance])
        };
        let criteria = Targeting {
            range: distance,
            combat: false,
            line_of_sight: true,
            ignore_invisibility: false,
        };
        let eyes = cx.agent.body.eyes();
        self.look.target = candidates
            .into_iter()
            .filter(|e| {
                (self.filter)(e)
                    && (!self.players_only || !cx.world.is_riding(e, cx.agent.body.id))
                    && criteria.matches(cx, e)
            })
            .min_by(|a, b| distance_sq(eyes, a.pos).total_cmp(&distance_sq(eyes, b.pos)))
            .map(|e| e.id);
        self.look.target.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.look.can_continue(cx)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.look.start(cx);
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.look.target = None;
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.look.tick(cx);
    }
}

pub struct LookAtTradingPlayerGoal(LookAt);
impl Default for LookAtTradingPlayerGoal {
    fn default() -> Self {
        Self(LookAt::new(8.0))
    }
}
impl Goal for LookAtTradingPlayerGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Look)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.0.target = cx.agent.trading_player;
        self.0.target.is_some()
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.0.can_continue(cx)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.0.start(cx);
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.0.target = None;
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.0.tick(cx);
    }
}

#[derive(Default)]
pub struct OfferFlowerGoal {
    entity: Option<EntityId>,
    ticks: i32,
}
impl OfferFlowerGoal {
    pub const OFFER_TICKS: i32 = 400;
}
impl Goal for OfferFlowerGoal {
    fn flags(&self) -> Flags {
        MOVE_LOOK
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if !cx.world.is_bright_outside() || cx.random.bounded(8000) != 0 {
            return false;
        }
        let criteria = Targeting {
            range: 6.0,
            combat: false,
            line_of_sight: true,
            ignore_invisibility: false,
        };
        let origin = cx.agent.body.pos;
        self.entity = cx
            .nearby([6.0, 2.0, 6.0])
            .into_iter()
            .filter(|e| e.golem_gift_candidate && criteria.matches(cx, e))
            .min_by(|a, b| distance_sq(origin, a.pos).total_cmp(&distance_sq(origin, b.pos)))
            .map(|e| e.id);
        self.entity.is_some()
    }
    fn can_continue_to_use(&mut self, _: &mut Context<'_>) -> bool {
        self.ticks > 0
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.ticks = self.adjusted_tick_delay(Self::OFFER_TICKS);
        cx.effect(Effect::OfferFlower(true));
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::OfferFlower(false));
        if self.ticks == 0
            && let Some(entity) = cx.entity(self.entity)
            && entity.mob
            && entity.golem_gift_recipient
            && entity.antenna_empty
            && cx.agent.body.intersects_inflated(&entity, [6.0, 2.0, 6.0])
        {
            cx.effect(Effect::EquipGolemAntenna(
                entity.id,
                Item {
                    id: "minecraft:poppy".into(),
                    ..Item::default()
                },
            ));
        }
        self.entity = None;
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        if let Some(entity) = self.entity {
            cx.look(entity, 30.0, 30.0);
        }
        self.ticks = self.ticks.saturating_sub(1);
    }
}

pub struct UseItemGoal {
    item: Item,
    finish_sound: Option<String>,
    use_when: Box<dyn Fn(&Agent) -> bool>,
}
impl UseItemGoal {
    pub fn new(
        item: Item,
        finish_sound: Option<String>,
        use_when: impl Fn(&Agent) -> bool + 'static,
    ) -> Self {
        Self {
            item,
            finish_sound,
            use_when: Box::new(use_when),
        }
    }
}
impl Goal for UseItemGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        (self.use_when)(cx.agent)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.agent.using_item
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::EquipMainHand(self.item.clone()));
        cx.effect(Effect::UseMainHand(true));
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::EquipMainHand(Item::default()));
        if let Some(sound) = &self.finish_sound {
            let pitch = cx.random.float() * 0.2 + 0.9;
            cx.effect(Effect::Sound(sound.clone(), 1.0, pitch));
        }
    }
}

pub struct ZombieAttackGoal {
    speed: f64,
    track_target: bool,
    path: Option<Path>,
    pathed_position: Vec3,
    path_cooldown: i32,
    attack_cooldown: i32,
    last_check: i64,
    raise_arm_ticks: i32,
}
impl ZombieAttackGoal {
    pub fn new(speed: f64, track_target: bool) -> Self {
        Self {
            speed,
            track_target,
            path: None,
            pathed_position: [0.0; 3],
            path_cooldown: 0,
            attack_cooldown: 0,
            last_check: 0,
            raise_arm_ticks: 0,
        }
    }
}
impl Goal for ZombieAttackGoal {
    fn flags(&self) -> Flags {
        MOVE_LOOK
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        let time = cx.world.game_time();
        if time.saturating_sub(self.last_check) < 20 {
            return false;
        }
        self.last_check = time;
        let Some(target) = cx.attack_target().filter(|e| e.alive) else {
            return false;
        };
        self.path = cx.world.create_path_to_entity(cx.agent, &target, 0);
        self.path.is_some() || cx.world.melee_attack_range(cx.agent, &target)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        let Some(target) = cx.attack_target().filter(|e| e.alive) else {
            return false;
        };
        if self.track_target {
            GoalUtils::within_home(cx.agent, block_pos(target.pos))
                && !(target.player && (target.spectating || target.creative))
        } else {
            !cx.agent.navigation_done
        }
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::FollowPath(self.path.clone(), self.speed));
        cx.effect(Effect::Aggressive(true));
        self.path_cooldown = 0;
        self.attack_cooldown = 0;
        self.raise_arm_ticks = 0;
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        if cx
            .attack_target()
            .is_none_or(|e| e.creative || e.spectating)
        {
            cx.set_target(None, TargetReason::ForgetTarget);
        }
        cx.effect(Effect::Aggressive(false));
        cx.effect(Effect::StopNavigation);
        cx.effect(Effect::Aggressive(false));
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        if let Some(target) = cx.attack_target() {
            cx.look(target.id, 30.0, 30.0);
            self.path_cooldown = (self.path_cooldown - 1).max(0);
            if (self.track_target || cx.sees(&target))
                && self.path_cooldown == 0
                && (self.pathed_position == [0.0; 3]
                    || distance_sq(target.pos, self.pathed_position) >= 1.0
                    || cx.random.float() < 0.05)
            {
                self.pathed_position = target.pos;
                self.path_cooldown = 4 + cx.random.bounded(7) as i32;
                let distance = cx.agent.body.distance_sq(&target);
                if distance > 1024.0 {
                    self.path_cooldown += 10;
                } else if distance > 256.0 {
                    self.path_cooldown += 5;
                }
                if !cx.follow(target.id, self.speed) {
                    self.path_cooldown += 15;
                }
            }
            self.attack_cooldown = (self.attack_cooldown - 1).max(0);
            if self.attack_cooldown == 0
                && cx.world.melee_attack_range(cx.agent, &target)
                && cx.sees(&target)
            {
                self.attack_cooldown = 20;
                cx.effect(Effect::MeleeAttack(target.id));
            }
        }
        self.raise_arm_ticks = self.raise_arm_ticks.saturating_add(1);
        cx.effect(Effect::Aggressive(
            self.raise_arm_ticks >= 5 && self.attack_cooldown < 10,
        ));
    }
}

#[derive(Default)]
pub struct BreakDoorGoal {
    door: DoorInteractGoal,
    ticks: u32,
    stage: Option<u8>,
}

impl BreakDoorGoal {
    const DURATION: u32 = 240;

    fn valid(&self, cx: &Context<'_>) -> bool {
        let Some(pos) = self.door.door_position() else {
            return false;
        };
        let block = cx.world.block(pos);
        block.wooden_door
            && block.door_open == Some(false)
            && cx.world.hard_difficulty()
            && cx.world.mob_griefing()
            && distance_sq(cx.agent.body.pos, super::super::util::center(pos)) < 4.
    }
}

impl Goal for BreakDoorGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.door.can_use(cx) && self.valid(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.ticks < Self::DURATION && self.valid(cx)
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.door.start(cx);
        self.ticks = 0;
        self.stage = None;
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        if !self.can_continue_to_use(cx) {
            return;
        }
        self.door.tick(cx);
        let pos = self.door.door;
        if cx.random.bounded(20) == 0 {
            cx.effect(Effect::HitDoor(pos));
        }
        self.ticks += 1;
        let stage = ((self.ticks * 10 / Self::DURATION).min(9)) as u8;
        if self.stage != Some(stage) {
            self.stage = Some(stage);
            cx.effect(Effect::DoorCracks(pos, self.stage));
        }
        if self.ticks == Self::DURATION {
            cx.effect(Effect::BreakDoor(pos));
        }
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::DoorCracks(self.door.door, None));
    }
}

pub struct TemptGoal {
    speed: f64,
    sensor: super::super::sensing::TemptingSensor,
    pub can_scare: bool,
    target: Option<EntityId>,
    watched_pos: Vec3,
    rotation: [f32; 2],
    calm_until: i64,
}

impl TemptGoal {
    pub fn new(speed: f64, item: impl Fn(&Item) -> bool + 'static, can_scare: bool) -> Self {
        Self {
            speed,
            sensor: super::super::sensing::TemptingSensor::new(item),
            can_scare,
            target: None,
            watched_pos: [0.; 3],
            rotation: [0.; 2],
            calm_until: i64::MIN,
        }
    }
    fn watch(&mut self, cx: &Context<'_>, player: &Entity) {
        self.target = Some(player.id);
        self.watched_pos = player.pos;
        self.rotation = cx.world.rotation(player);
    }
}

impl Goal for TemptGoal {
    fn flags(&self) -> Flags {
        MOVE_LOOK
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if cx.world.game_time() < self.calm_until {
            return false;
        }
        let Some(player) = self.sensor.nearest(cx) else {
            return false;
        };
        self.watch(cx, &player);
        true
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        if self.can_scare {
            let Some(player) = cx.entity(self.target) else {
                return false;
            };
            let rotation = cx.world.rotation(&player);
            if cx.agent.body.distance_sq(&player) < 36. {
                if distance_sq(player.pos, self.watched_pos) > 0.1_f64.powi(2)
                    || (rotation[0] - self.rotation[0]).abs() > 5.
                    || (rotation[1] - self.rotation[1]).abs() > 5.
                {
                    return false;
                }
            } else {
                self.watched_pos = player.pos;
            }
            self.rotation = rotation;
        }
        let Some(player) = self.sensor.nearest(cx) else {
            return false;
        };
        if Some(player.id) != self.target {
            self.watch(cx, &player);
        }
        true
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        let Some(player) = cx.entity(self.target) else {
            return;
        };
        cx.look(
            player.id,
            cx.agent.head_rotation_speed + 20.,
            cx.agent.max_head_pitch,
        );
        if cx.agent.body.distance_sq(&player) < 2.5 * 2.5 {
            cx.effect(Effect::StopNavigation);
        } else {
            cx.navigate(player.pos, self.speed);
        }
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.target = None;
        self.calm_until = cx.world.game_time().saturating_add(100);
        cx.effect(Effect::StopNavigation);
    }
}
