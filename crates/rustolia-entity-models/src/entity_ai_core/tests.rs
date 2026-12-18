use super::attributes::{AttributeInstance, AttributeSupplier, Modifier, Operation};
use super::control::{Control, Rotation, SmoothSwimmingLookControl};
use super::goal::{self, Flag, Flags, Goal, GoalId, GoalSelector};
use super::memory::{
    ExpirableValue, MemoryData, MemoryMap, MemoryModuleType, MemorySlot, MemoryStatus,
    NearestVisibleLivingEntities, PackedMemoryError, PackedMemoryMap, PositionTracker, WalkTarget,
    keys::*,
};
use super::sensing::{self, Sensing, Sensor, SensorLogic, SensorType};
use super::util::{AirAndWaterRandomPos, GoalUtils, HALF_PI, minecraft_atan2};
use super::world::{
    Agent, AiRandom, Block, BlockPos, Context, Destination, Effect, Entity, EntityId, Fluid,
    GlobalPos, Item, LegacyRandom, Path, TargetDecision, TargetReason, Vec3, World, block_pos,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::rc::Rc;

#[derive(Default)]
struct ScriptedRandom {
    ints: VecDeque<u32>,
    floats: VecDeque<f32>,
    doubles: VecDeque<f64>,
    calls: Vec<u32>,
}
impl AiRandom for ScriptedRandom {
    fn bounded(&mut self, bound: u32) -> u32 {
        self.calls.push(bound);
        self.ints.pop_front().unwrap_or(bound / 2) % bound
    }
    fn float(&mut self) -> f32 {
        self.floats.pop_front().unwrap_or(0.5)
    }
    fn double(&mut self) -> f64 {
        self.doubles.pop_front().unwrap_or(0.5)
    }
}

#[derive(Default)]
struct TestWorld {
    hard: bool,
    prevent_griefing: bool,
    walks_on_snow: bool,
    velocity: Vec3,
    rotation: [f32; 2],
    entities: BTreeMap<EntityId, Entity>,
    blocks: BTreeMap<BlockPos, Block>,
    blocked: HashSet<EntityId>,
    visibility_calls: Cell<usize>,
    effects: Vec<Effect>,
    time: i64,
    rate: Option<i64>,
    stable: bool,
    malus: HashSet<BlockPos>,
    navigate_ok: bool,
    path: Option<Path>,
    home_pois: Vec<BlockPos>,
    queries: Vec<Vec<BlockPos>>,
    target_events: Vec<(Option<EntityId>, TargetReason)>,
    target_decision: Option<TargetDecision>,
    anger: bool,
    bright: bool,
    unloaded: HashSet<BlockPos>,
}

impl World for TestWorld {
    fn hard_difficulty(&self) -> bool {
        self.hard
    }
    fn mob_griefing(&self) -> bool {
        !self.prevent_griefing
    }
    fn can_stand_on_powder_snow(&self, _: &Agent) -> bool {
        self.walks_on_snow
    }
    fn velocity(&self, _: &Entity) -> Vec3 {
        self.velocity
    }
    fn rotation(&self, _: &Entity) -> [f32; 2] {
        self.rotation
    }
    fn entity(&self, id: EntityId) -> Option<Entity> {
        self.entities.get(&id).cloned()
    }
    fn entities(&self, _: &Entity, _: Vec3) -> Vec<Entity> {
        self.entities.values().cloned().collect()
    }
    fn block(&self, pos: BlockPos) -> Block {
        self.blocks.get(&pos).cloned().unwrap_or(Block {
            land_pathfindable: true,
            empty_collision: true,
            ..Block::default()
        })
    }
    fn game_time(&self) -> i64 {
        self.time
    }
    fn sensor_rate(&self, _: &Entity, _: &str) -> Option<i64> {
        self.rate
    }
    fn line_of_sight(&self, _: &Entity, target: &Entity) -> bool {
        self.visibility_calls.set(self.visibility_calls.get() + 1);
        !self.blocked.contains(&target.id)
    }
    fn stable_destination(&self, _: &Agent, _: BlockPos) -> bool {
        self.stable
    }
    fn path_malus(&self, _: &Agent, pos: BlockPos) -> f32 {
        if self.malus.contains(&pos) { 1.0 } else { 0.0 }
    }
    fn home_pois(&self, _: BlockPos, _: i32) -> Vec<BlockPos> {
        self.home_pois.clone()
    }
    fn poi_exists(&self, pos: BlockPos) -> bool {
        self.home_pois.contains(&pos)
    }
    fn create_path(&mut self, _: &Agent, targets: &[BlockPos], _: i32) -> Option<Path> {
        self.queries.push(targets.to_vec());
        self.path.clone()
    }
    fn target_event(
        &mut self,
        _: EntityId,
        target: Option<EntityId>,
        reason: TargetReason,
    ) -> TargetDecision {
        self.target_events.push((target, reason));
        self.target_decision.unwrap_or(TargetDecision::Set(target))
    }
    fn is_food(&self, _: &Agent, item: &Item) -> bool {
        item.id == "minecraft:wheat"
    }
    fn universal_anger(&self) -> bool {
        self.anger
    }
    fn is_bright_outside(&self) -> bool {
        self.bright
    }
    fn has_chunk_at(&self, pos: BlockPos) -> bool {
        !self.unloaded.contains(&pos)
    }
    fn navigate(&mut self, agent: &mut Agent, destination: Destination, speed: f64) -> bool {
        self.effects.push(Effect::Navigate(destination, speed));
        agent.navigation_done = !self.navigate_ok;
        agent.navigation_target = match destination {
            Destination::Position(pos) => Some(block_pos(pos)),
            Destination::Entity(id) => self.entity(id).map(|entity| block_pos(entity.pos)),
        };
        self.navigate_ok
    }
    fn apply(&mut self, agent: &mut Agent, effect: Effect) {
        match effect {
            Effect::Door(pos, open) => self.blocks.get_mut(&pos).unwrap().door_open = Some(open),
            Effect::ResetAnger(id) if id == agent.body.id => agent.anger_end_time = self.time + 400,
            _ => {}
        }
        self.effects.push(effect);
    }
}

fn entity(id: EntityId, kind: &str, position: Vec3) -> Entity {
    Entity {
        id,
        uuid: std::array::from_fn(|index| (id as u8).wrapping_add(index as u8)),
        kind: format!("minecraft:{kind}"),
        pos: position,
        player: kind == "player",
        mob: kind != "player",
        ..Entity::default()
    }
}

fn context<'a>(
    agent: &'a mut Agent,
    world: &'a mut TestWorld,
    random: &'a mut dyn AiRandom,
) -> Context<'a> {
    Context {
        agent,
        world,
        random,
    }
}

struct Probe {
    name: &'static str,
    flags: Flags,
    ready: Rc<Cell<bool>>,
    interruptible: bool,
    every_tick: bool,
    trace: Rc<RefCell<Vec<(&'static str, &'static str)>>>,
}
impl Goal for Probe {
    fn flags(&self) -> Flags {
        self.flags
    }
    fn can_use(&mut self, _: &mut Context<'_>) -> bool {
        self.ready.get()
    }
    fn is_interruptible(&self) -> bool {
        self.interruptible
    }
    fn requires_update_every_tick(&self) -> bool {
        self.every_tick
    }
    fn start(&mut self, _: &mut Context<'_>) {
        self.trace.borrow_mut().push(("start", self.name));
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.trace.borrow_mut().push(("stop", self.name));
    }
    fn tick(&mut self, _: &mut Context<'_>) {
        self.trace.borrow_mut().push(("tick", self.name));
    }
}

fn running(selector: &GoalSelector) -> Vec<GoalId> {
    selector
        .available_goals()
        .filter(|(_, goal)| goal.is_running())
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn selector_matches_canvas_preemption_and_inactive_cadence() {
    let mut selector = GoalSelector::default();
    let trace = Rc::new(RefCell::new(Vec::new()));
    let low = selector.add_goal(
        5,
        Probe {
            name: "low",
            flags: Flags::of(Flag::Move),
            ready: Rc::new(Cell::new(true)),
            interruptible: true,
            every_tick: false,
            trace: trace.clone(),
        },
    );
    let ready = Rc::new(Cell::new(false));
    let high = selector.add_goal(
        1,
        Probe {
            name: "high",
            flags: Flags::of(Flag::Move),
            ready: ready.clone(),
            interruptible: true,
            every_tick: true,
            trace: trace.clone(),
        },
    );
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    let mut rng = LegacyRandom::new(0);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    selector.tick(&mut cx);
    selector.tick_running_goals(&mut cx, false);
    assert_eq!(running(&selector), [low]);
    ready.set(true);
    selector.tick(&mut cx);
    assert_eq!(running(&selector), [high]);
    selector.tick_running_goals(&mut cx, false);
    selector.disable_control_flag(Flag::Move);
    selector.tick(&mut cx);
    assert!(!selector.has_tasks());
    assert_eq!(
        *trace.borrow(),
        [
            ("start", "low"),
            ("tick", "low"),
            ("stop", "low"),
            ("start", "high"),
            ("tick", "high"),
            ("tick", "high"),
            ("stop", "high"),
        ]
    );
    assert_eq!(
        (0..6).map(|_| selector.inactive_tick()).collect::<Vec<_>>(),
        [false, false, true, false, false, true]
    );
    selector.enable_control_flag(Flag::Move);
    selector.tick(&mut cx);
    assert!(selector.remove_goal(high, &mut cx));
    assert!(!selector.remove_goal(high, &mut cx));
    selector.tick(&mut cx);
    assert_eq!(running(&selector), [low]);
}

#[test]
fn selector_respects_equal_priority_and_checks_all_control_locks_before_stopping() {
    let trace = Rc::new(RefCell::new(Vec::new()));
    let mut selector = GoalSelector::default();
    let mut add = |priority, name, flags, interruptible, ready| {
        selector.add_goal(
            priority,
            Probe {
                name,
                flags,
                interruptible,
                ready,
                every_tick: false,
                trace: trace.clone(),
            },
        )
    };
    let walk = add(
        4,
        "walk",
        Flags::of(Flag::Move),
        true,
        Rc::new(Cell::new(true)),
    );
    let watch = add(
        5,
        "watch",
        Flags::of(Flag::Look),
        false,
        Rc::new(Cell::new(true)),
    );
    add(
        4,
        "equal",
        Flags::of(Flag::Move),
        true,
        Rc::new(Cell::new(true)),
    );
    let ready = Rc::new(Cell::new(false));
    let both = add(
        1,
        "both",
        Flags::of(Flag::Look).with(Flag::Move),
        true,
        ready.clone(),
    );
    add(
        i32::MAX,
        "max",
        Flags::of(Flag::Target),
        true,
        Rc::new(Cell::new(true)),
    );
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    let mut rng = LegacyRandom::new(0);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    selector.tick(&mut cx);
    ready.set(true);
    selector.tick(&mut cx);
    assert_eq!(running(&selector), [walk, watch]);
    assert!(selector.remove_goal(watch, &mut cx));
    selector.tick(&mut cx);
    assert_eq!(running(&selector), [both]);
    assert_eq!(
        trace
            .borrow()
            .iter()
            .filter(|item| **item == ("stop", "walk"))
            .count(),
        1
    );
}

#[test]
fn attributes_keep_last_and_create_independent_instances() {
    let mut instance = AttributeInstance::new(10.0);
    instance.bounds = Some((1.0, 19.0));
    for (name, amount, operation) in [
        ("add", 2.0, Operation::AddValue),
        ("base", 0.5, Operation::AddMultipliedBase),
        ("total", 1.0, Operation::AddMultipliedTotal),
    ] {
        instance
            .modifiers
            .insert(name.into(), Modifier { amount, operation });
    }
    let supplier = AttributeSupplier::builder()
        .add("follow_range", 16.0)
        .add("follow_range", 18.0)
        .add_instance("speed", instance)
        .build();
    assert_eq!(supplier.base_value("follow_range"), Some(18.0));
    assert_eq!(supplier.value("follow_range"), Some(18.0));
    assert_eq!(supplier.value("speed"), Some(19.0));
    assert_eq!(supplier.modifier_value("speed", "base"), Some(0.5));
    assert!(!supplier.has_modifier("absent", "base"));
    assert!(!supplier.has_attribute("absent"));
    let mut clone = supplier.create_instance("speed").unwrap();
    clone.base_value = -100.0;
    assert_eq!(clone.value(), 1.0);
    assert_eq!(supplier.base_value("speed"), Some(10.0));
}

#[test]
fn memory_expiry_registration_and_empty_collection_semantics() {
    let mut brain = MemoryMap::new([IS_IN_WATER.module(), NEAREST_LIVING_ENTITIES.module()]);
    assert!(!brain.check(ATTACK_TARGET.module(), MemoryStatus::ValueAbsent));
    brain.set(ATTACK_TARGET, 19);
    assert_eq!(brain.get(ATTACK_TARGET), None);
    assert!(brain.check(IS_IN_WATER.module(), MemoryStatus::Registered));
    brain.set_with_expiry(IS_IN_WATER, (), 2);
    for ttl in [2, 1, 0] {
        assert_eq!(brain.time_to_live(IS_IN_WATER.module()), Some(ttl));
        assert!(brain.check(IS_IN_WATER.module(), MemoryStatus::ValuePresent));
        brain.tick();
    }
    assert!(brain.check(IS_IN_WATER.module(), MemoryStatus::ValueAbsent));
    assert_eq!(brain.time_to_live(IS_IN_WATER.module()), Some(i64::MAX));
    brain.set(NEAREST_LIVING_ENTITIES, vec![10]);
    brain.set(NEAREST_LIVING_ENTITIES, vec![]);
    assert!(brain.get(NEAREST_LIVING_ENTITIES).is_none());
    let mut extreme = ExpirableValue::expiring(1, i64::MIN);
    extreme.tick();
    assert!(extreme.has_expired());
    assert_eq!(extreme.time_to_live, Some(i64::MIN));
    let mut slot = MemorySlot::default();
    slot.set_with_expiry(3, i64::MAX);
    slot.tick();
    assert!(!slot.can_expire());
    assert_eq!(slot.value(), Some(&3));
}

#[test]
fn packed_memories_round_trip_registry_key_and_optional_ttl() {
    let mut source = MemoryMap::new([HOME.module(), IS_IN_WATER.module(), ATTACK_TARGET.module()]);
    let home = GlobalPos {
        dimension: "minecraft:overworld".into(),
        pos: [4, 18, -12],
    };
    source.set(HOME, home.clone());
    source.set_with_expiry(IS_IN_WATER, (), 9);
    source.set(ATTACK_TARGET, 12);
    let encoded = source.pack().encode().unwrap();
    assert_eq!(encoded.len(), 2);
    assert_eq!(
        encoded["minecraft:home"],
        ExpirableValue::permanent(MemoryData::GlobalPosition(home.clone()))
    );
    assert_eq!(
        encoded["minecraft:is_in_water"],
        ExpirableValue::expiring(MemoryData::Unit, 9)
    );
    let packed = PackedMemoryMap::decode(encoded).unwrap();
    let mut restored =
        MemoryMap::new([HOME.module(), IS_IN_WATER.module(), ATTACK_TARGET.module()]);
    restored.restore(&packed);
    assert_eq!(restored.get(HOME), Some(&home));
    assert_eq!(restored.time_to_live(IS_IN_WATER.module()), Some(9));
    assert_eq!(restored.get(ATTACK_TARGET), None);
    let invalid = PackedMemoryMap::decode([(
        "minecraft:is_in_water",
        ExpirableValue::permanent(MemoryData::Int(9)),
    )]);
    assert!(matches!(
        invalid,
        Err(PackedMemoryError::InvalidValue(MemoryModuleType::IsInWater))
    ));
}

#[test]
fn vanilla_registry_ids_and_factories() {
    assert_eq!(MemoryModuleType::ALL.len(), 115);
    assert_eq!(SensorType::ALL.len(), 24);
    for (index, &module) in MemoryModuleType::ALL.iter().enumerate() {
        assert_eq!(MemoryModuleType::from_numeric_id(index), Some(module));
        assert_eq!(MemoryModuleType::by_id(module.id()), Some(module));
    }
    for (index, &sensor) in SensorType::ALL.iter().enumerate() {
        assert_eq!(SensorType::from_numeric_id(index), Some(sensor));
        assert_eq!(SensorType::by_id(sensor.id()), Some(sensor));
        assert!(sensor.create().scan_rate() > 0);
    }
    assert_eq!(
        MemoryModuleType::NearestLivingEntities.id(),
        "minecraft:mobs"
    );
    assert_eq!(
        MemoryModuleType::NearestVisibleAttackablePlayer.id(),
        "minecraft:nearest_visible_targetable_player"
    );
    assert_eq!(
        MemoryModuleType::BreezeShootRecovering.id(),
        "minecraft:breeze_shoot_recover"
    );
    assert_eq!(SensorType::WardenEntitySensor.numeric_id(), 22);
}

#[test]
fn nearest_visible_entities_filter_before_lazy_visibility_and_cache_both_results() {
    let visible = NearestVisibleLivingEntities::new(vec![1, 2, 3, 4]);
    let mut checked = Vec::new();
    assert_eq!(
        visible.find_closest(
            |id| id >= 2,
            |id| {
                checked.push(id);
                id >= 3
            }
        ),
        Some(3)
    );
    assert_eq!(checked, [2, 3]);
    assert!(!visible.contains(2, |_| panic!("visibility should be cached")));
    assert!(visible.contains(3, |_| panic!("visibility should be cached")));
    assert!(!visible.contains(5, |_| panic!("entity was outside the list")));
    assert_eq!(
        visible.find(|id| id >= 2, |_| true).collect::<Vec<_>>(),
        [3, 4]
    );
}

#[test]
fn walk_target_tracks_current_entity_position_and_floors_vectors() {
    let world = TestWorld {
        entities: BTreeMap::from([(4, entity(4, "cow", [-0.01, 1.9, 3.0]))]),
        ..TestWorld::default()
    };
    let target = WalkTarget::position([-0.01, 1.9, 3.0], 0.4, 2);
    assert_eq!(target.target, PositionTracker::Block([-1, 1, 3]));
    assert_eq!(target.target.position(&world), Some([-0.5, 1.5, 3.5]));
    assert_eq!(
        WalkTarget::entity(4, 1.0, 0).target.position(&world),
        Some([-0.01, 1.9, 3.0])
    );
}

#[test]
fn sensing_invalidates_seen_and_unseen_on_every_tick() {
    let mut sensing = Sensing::default();
    let calls = Cell::new(0);
    let check = |result| {
        calls.set(calls.get() + 1);
        result
    };
    for _ in 0..2 {
        assert!(sensing.has_line_of_sight(1, || check(true)));
        assert!(!sensing.has_line_of_sight(2, || check(false)));
    }
    assert_eq!(calls.get(), 2);
    sensing.tick();
    assert!(!sensing.has_line_of_sight(1, || check(false)));
    assert!(sensing.has_line_of_sight(2, || check(true)));
    assert_eq!(calls.get(), 4);
    let mut remember = sensing::remember_positives(2, |positive, ()| positive);
    assert!(!remember(false, ()));
    assert!(remember(true, ()));
    assert!(remember(false, ()));
    assert!(remember(false, ()));
    assert!(!remember(false, ()));
}

#[test]
fn sensor_cadence_honors_start_jitter_and_world_override() {
    let mut agent = Agent::default();
    let mut world = TestWorld {
        rate: Some(3),
        ..TestWorld::default()
    };
    let mut rng = ScriptedRandom {
        ints: VecDeque::from([2]),
        ..ScriptedRandom::default()
    };
    let mut sensor = SensorType::IsInWater.create();
    sensor.register_memories(&mut agent);
    sensor.randomly_delay_start(&mut rng);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    cx.agent.in_water = true;
    assert!(!sensor.tick(&mut cx));
    assert!(sensor.tick(&mut cx));
    assert_eq!(cx.agent.brain.get(IS_IN_WATER), Some(&()));
    cx.agent.in_water = false;
    assert!(!sensor.tick(&mut cx));
    assert!(!sensor.tick(&mut cx));
    assert!(sensor.tick(&mut cx));
    assert_eq!(cx.agent.brain.get(IS_IN_WATER), None);
    world.rate = Some(i64::MIN);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(!sensor.tick(&mut cx));
    assert!(!sensor.tick(&mut cx));
    assert!(sensor.tick(&mut cx));
    assert!(sensor.tick(&mut cx));
}

#[test]
fn adult_sensors_and_frog_respect_visibility_and_unreachable_targets() {
    let mut agent = Agent {
        body: entity(0, "frog", [0.0; 3]),
        ..Agent::default()
    };
    let mut world = TestWorld::default();
    for (id, name, distance) in [
        (1, "frog", 2.0),
        (2, "cow", 3.0),
        (3, "slime", 4.0),
        (4, "magma_cube", 5.0),
    ] {
        let mut mob = entity(id, name, [distance, 0.0, 0.0]);
        mob.followable_friendly = id == 2;
        mob.frog_food = id >= 3;
        world.entities.insert(id, mob);
    }
    let mut nearest = SensorType::NearestLivingEntities.create();
    let mut adult = SensorType::NearestAdult.create();
    let mut any = SensorType::NearestAdultAnyType.create();
    let mut frog = SensorType::FrogAttackables.create();
    for sensor in [&nearest, &adult, &any, &frog] {
        sensor.register_memories(&mut agent);
    }
    agent
        .brain
        .set(UNREACHABLE_TONGUE_TARGETS, vec![world.entities[&3].uuid]);
    let mut rng = LegacyRandom::new(0);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    nearest.tick(&mut cx);
    adult.tick(&mut cx);
    assert_eq!(cx.agent.brain.get(NEAREST_VISIBLE_ADULT), Some(&1));
    any.tick(&mut cx);
    assert_eq!(cx.agent.brain.get(NEAREST_VISIBLE_ADULT), Some(&2));
    frog.tick(&mut cx);
    assert_eq!(cx.agent.brain.get(NEAREST_ATTACKABLE), Some(&4));
}

#[test]
fn warden_prioritizes_targetable_players_without_line_of_sight() {
    let mut agent = Agent::default();
    let mut world = TestWorld {
        rate: Some(1),
        ..TestWorld::default()
    };
    world.entities.insert(1, entity(1, "cow", [2.0, 0.0, 0.0]));
    world.entities.insert(
        2,
        Entity {
            creative: true,
            ..entity(2, "player", [3.0, 0.0, 0.0])
        },
    );
    world
        .entities
        .insert(3, entity(3, "player", [12.0, 0.0, 0.0]));
    world
        .entities
        .insert(4, entity(4, "armor_stand", [1.0, 0.0, 0.0]));
    world.blocked.insert(3);
    let mut sensor = SensorType::WardenEntitySensor.create();
    sensor.register_memories(&mut agent);
    let mut rng = LegacyRandom::new(0);
    sensor.tick(&mut context(&mut agent, &mut world, &mut rng));
    assert_eq!(
        agent.brain.get(NEAREST_LIVING_ENTITIES).unwrap(),
        &[4, 1, 2, 3]
    );
    assert_eq!(agent.brain.get(NEAREST_ATTACKABLE), Some(&3));
    assert_eq!(world.visibility_calls.get(), 0);
    world.entities.get_mut(&3).unwrap().invulnerable = true;
    sensor.tick(&mut context(&mut agent, &mut world, &mut rng));
    assert_eq!(agent.brain.get(NEAREST_ATTACKABLE), Some(&1));
    world.entities.remove(&1);
    sensor.tick(&mut context(&mut agent, &mut world, &mut rng));
    assert_eq!(agent.brain.get(NEAREST_ATTACKABLE), None);
}

#[test]
fn nearest_bed_limits_candidate_batch_and_retains_success_on_failed_scan() {
    let mut agent = Agent {
        body: Entity {
            baby: true,
            ..Entity::default()
        },
        ..Agent::default()
    };
    let mut world = TestWorld {
        rate: Some(1),
        home_pois: (1..=6).map(|x| [x, 1, 1]).collect(),
        path: Some(Path {
            target: [1, 1, 1],
            reachable: true,
            ..Path::default()
        }),
        ..TestWorld::default()
    };
    let mut sensor = SensorType::NearestBed.create();
    sensor.register_memories(&mut agent);
    let mut random = ScriptedRandom::default();
    sensor.tick(&mut context(&mut agent, &mut world, &mut random));
    assert_eq!(
        world.queries[0],
        [[1, 1, 1], [2, 1, 1], [3, 1, 1], [4, 1, 1]]
    );
    assert_eq!(agent.brain.get(NEAREST_BED), Some(&[1, 1, 1]));
    world.path = None;
    sensor.tick(&mut context(&mut agent, &mut world, &mut random));
    assert_eq!(world.queries[1], [[5, 1, 1], [6, 1, 1]]);
    assert_eq!(agent.brain.get(NEAREST_BED), Some(&[1, 1, 1]));
}

#[test]
fn tempting_sensor_ignores_sight_and_honors_target_event() {
    let mut world = TestWorld {
        rate: Some(1),
        ..TestWorld::default()
    };
    for (id, distance) in [(1, 2.0), (2, 3.0), (3, 4.0)] {
        let mut player = entity(id, "player", [distance, 0.0, 0.0]);
        player.off_hand.id = "minecraft:wheat".into();
        player.vehicle = (id == 1).then_some(0);
        world.entities.insert(id, player);
        world.blocked.insert(id);
    }
    let mut agent = Agent::default();
    let mut random = LegacyRandom::new(0);
    let mut sensor = Sensor::new(sensing::TemptingSensor::for_animal());
    sensor.register_memories(&mut agent);
    world.target_decision = Some(TargetDecision::Set(Some(3)));
    sensor.tick(&mut context(&mut agent, &mut world, &mut random));
    assert_eq!(world.target_events, [(Some(2), TargetReason::Tempt)]);
    assert_eq!(agent.brain.get(TEMPTING_PLAYER), Some(&3));
    world.target_decision = Some(TargetDecision::Cancel);
    sensor.tick(&mut context(&mut agent, &mut world, &mut random));
    assert_eq!(agent.brain.get(TEMPTING_PLAYER), Some(&3));
    assert_eq!(world.visibility_calls.get(), 0);
}

#[test]
fn species_sensors_use_visible_lists_and_filter_unlit_soul_campfire() {
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    for (id, kind) in [
        (1, "piglin"),
        (2, "piglin_brute"),
        (3, "hoglin"),
        (4, "hoglin"),
        (5, "zombified_piglin"),
    ] {
        let mut entity = entity(id, kind, [f64::from(id), 0.0, 0.0]);
        entity.baby = id == 4;
        entity.zombified = id == 5;
        entity.huntable = id == 3;
        world.entities.insert(id, entity);
    }
    world.blocked.insert(2);
    world.blocks.insert(
        [1, 0, 0],
        Block {
            id: "minecraft:soul_campfire".into(),
            piglin_repellent: true,
            ..Block::default()
        },
    );
    world.blocks.insert(
        [2, 0, 0],
        Block {
            id: "minecraft:soul_torch".into(),
            piglin_repellent: true,
            hoglin_repellent: true,
            ..Block::default()
        },
    );
    for ty in [
        SensorType::NearestLivingEntities,
        SensorType::PiglinSpecificSensor,
        SensorType::HoglinSpecificSensor,
    ] {
        ty.create().register_memories(&mut agent);
    }
    agent.brain.register(NEAREST_VISIBLE_ZOMBIFIED.module());
    let mut random = LegacyRandom::new(0);
    let mut cx = context(&mut agent, &mut world, &mut random);
    sensing::NearestLivingEntitySensor.scan(&mut cx);
    sensing::PiglinSpecificSensor.scan(&mut cx);
    assert_eq!(cx.agent.brain.get(NEAREST_REPELLENT), Some(&[2, 0, 0]));
    assert_eq!(cx.agent.brain.get(NEARBY_ADULT_PIGLINS).unwrap(), &[1, 2]);
    assert_eq!(
        cx.agent.brain.get(NEAREST_VISIBLE_ADULT_PIGLINS).unwrap(),
        &[1]
    );
    assert_eq!(
        cx.agent.brain.get(NEAREST_VISIBLE_HUNTABLE_HOGLIN),
        Some(&3)
    );
    assert_eq!(cx.agent.brain.get(NEAREST_VISIBLE_BABY_HOGLIN), Some(&4));
    assert_eq!(cx.agent.brain.get(NEAREST_VISIBLE_ZOMBIFIED), Some(&5));
    sensing::HoglinSpecificSensor.scan(&mut cx);
    assert_eq!(cx.agent.brain.get(NEAREST_VISIBLE_ADULT_PIGLIN), Some(&1));
    assert_eq!(
        cx.agent.brain.get(NEAREST_VISIBLE_ADULT_HOGLINS).unwrap(),
        &[3]
    );
}

#[test]
fn smooth_look_applies_offsets_then_recenters() {
    let mut control = SmoothSwimmingLookControl::new(10);
    let mut rotation = Rotation::default();
    control.set_look_at([0.0, 0.0, 8.0], 30.0, 30.0);
    control.tick([0.0; 3], false, &mut rotation);
    assert_eq!(
        rotation,
        Rotation {
            pitch: 10.0,
            head_yaw: 20.0,
            body_yaw: 4.0
        }
    );
    control.tick([0.0; 3], false, &mut rotation);
    assert_eq!(rotation.body_yaw, 8.0);
    control.tick([0.0; 3], true, &mut rotation);
    assert_eq!(
        rotation,
        Rotation {
            pitch: 5.0,
            head_yaw: 8.0,
            body_yaw: 8.0
        }
    );
    assert_eq!(control.rotate_towards(179.0, -179.0, 1.0), 180.0);
    assert_eq!(control.rotate_towards(15.0, -20.0, -10.0), 15.0);
    assert_eq!(control.rotate_towards(15.0, -20.0, f32::NAN), 15.0);
}

#[test]
fn minecraft_atan2_matches_canvas_trace() {
    for (y, x, bits) in [
        (0.0, 0.0, 0),
        (1.0, 2.0, 0x3fdd_ac65_925c_792d),
        (-0.33, 0.77, 0xbfd9_e9c3_4ba3_2fa3),
        (1.0, 1.0, 0x3fe9_21fb_45e6_d12e),
    ] {
        assert_eq!(minecraft_atan2(y, x).to_bits(), bits);
    }
}

#[test]
fn air_and_water_sampling_resolves_solids_allows_water_and_checks_malus() {
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    world.blocks.insert(
        [0, 0, 0],
        Block {
            solid: true,
            ..Block::default()
        },
    );
    world.blocks.insert(
        [0, 1, 0],
        Block {
            fluid: Fluid::Water,
            ..Block::default()
        },
    );
    let mut rng = ScriptedRandom {
        doubles: VecDeque::from(vec![0.0; 30]),
        ..ScriptedRandom::default()
    };
    assert_eq!(
        AirAndWaterRandomPos::get_pos(
            &mut context(&mut agent, &mut world, &mut rng),
            8,
            0,
            0,
            [1.0, 0.0],
            HALF_PI
        ),
        Some([0.5, 1.0, 0.5])
    );
    world.malus.insert([0, 1, 0]);
    assert_eq!(
        AirAndWaterRandomPos::get_pos(
            &mut context(&mut agent, &mut world, &mut rng),
            8,
            0,
            0,
            [1.0, 0.0],
            HALF_PI
        ),
        None
    );
    agent.home = Some(([0, 0, 0], 2.0));
    assert!(GoalUtils::mob_restricted(&agent, 8.0));
    assert!(!GoalUtils::within_home(&agent, [2, 0, 0]));
}

#[test]
fn spear_approaches_engages_repositions_and_times_out() {
    let mut agent = Agent {
        target: Some(1),
        ..Agent::default()
    };
    agent.body.main_hand.kinetic_damage_duration = Some(4);
    agent.body.vehicle = Some(2);
    let mut world = TestWorld {
        entities: BTreeMap::from([
            (1, entity(1, "cow", [10.0, 0.0, 0.0])),
            (
                2,
                Entity {
                    charge_speed: 2.0,
                    ..entity(2, "horse", [0.0; 3])
                },
            ),
        ]),
        stable: true,
        navigate_ok: true,
        ..TestWorld::default()
    };
    let mut rng = ScriptedRandom {
        floats: VecDeque::from(vec![0.25; 10]),
        doubles: VecDeque::from(vec![0.0; 20]),
        ..ScriptedRandom::default()
    };
    let mut spear = goal::SpearUseGoal::new(1.5, 0.5, 6.0, 2.0);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(spear.can_use(&mut cx));
    spear.start(&mut cx);
    spear.tick(&mut cx);
    assert!(spear.state().unwrap().not_engaged_yet());
    assert!(cx.agent.aggressive);
    assert_eq!(
        world.effects.last(),
        Some(&Effect::Navigate(Destination::Entity(1), 1.0))
    );
    world.entities.get_mut(&1).unwrap().pos[0] = 4.0;
    let mut cx = context(&mut agent, &mut world, &mut rng);
    spear.tick(&mut cx);
    assert!(cx.agent.using_item);
    assert_eq!(spear.state().unwrap().engagement_ticks(), 1);
    assert_eq!(
        world.effects.last(),
        Some(&Effect::Navigate(Destination::Entity(1), 3.0))
    );
    let mut cx = context(&mut agent, &mut world, &mut rng);
    spear.tick(&mut cx);
    assert!(!cx.agent.using_item);
    assert_eq!(spear.state().unwrap().fleeing_ticks(), 2);
    assert!(spear.state().unwrap().away_position().is_some());
    for _ in 0..48 {
        spear.tick(&mut cx);
    }
    assert!(spear.can_continue_to_use(&mut cx));
    spear.tick(&mut cx);
    assert!(!spear.can_continue_to_use(&mut cx));
    spear.stop(&mut cx);
    assert!(cx.agent.navigation_done);
    assert!(!cx.agent.aggressive);
    assert!(spear.state().is_none());
}

#[test]
fn breathing_goal_uses_neighbor_columns_and_is_noninterruptible() {
    let mut agent = Agent {
        air_supply: 139,
        ..Agent::default()
    };
    let mut world = TestWorld::default();
    for y in 0..=8 {
        world.blocks.insert(
            [0, y, 0],
            Block {
                fluid: Fluid::Water,
                ..Block::default()
            },
        );
    }
    world.blocks.insert(
        [0, 0, -1],
        Block {
            land_pathfindable: true,
            bubble_column: true,
            fluid: Fluid::Water,
            ..Block::default()
        },
    );
    let mut rng = LegacyRandom::new(0);
    let mut goal = goal::BreathAirGoal;
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    assert!(!goal.is_interruptible());
    goal.start(&mut cx);
    goal.tick(&mut cx);
    assert_eq!(
        world.effects,
        [
            Effect::StopNavigation,
            Effect::Navigate(Destination::Position([0.0, 1.0, -1.0]), 1.0),
            Effect::Navigate(Destination::Position([0.0, 1.0, -1.0]), 1.0),
            Effect::MoveRelative(0.02),
            Effect::MoveByVelocity,
        ]
    );
}

#[test]
fn block_goal_skips_unloaded_candidates_and_repaths_after_forty_ticks() {
    let mut agent = Agent::default();
    let mut world = TestWorld {
        unloaded: HashSet::from([[0, -1, 0]]),
        ..TestWorld::default()
    };
    let mut rng = ScriptedRandom::default();
    let mut goal = goal::MoveToBlockGoal::new(1.0, 2, 0, |_, _| true);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    assert_eq!(cx.agent.moving_target, Some([0, -1, 1]));
    goal.start(&mut cx);
    for _ in 0..40 {
        goal.tick(&mut cx);
    }
    goal.stop(&mut cx);
    assert_eq!(cx.agent.moving_target, None);
    assert_eq!(goal.try_ticks, 40);
    assert_eq!(
        world.effects,
        vec![Effect::Navigate(Destination::Position([0.5, 0.0, 1.5]), 1.0); 2]
    );
}

#[test]
fn open_door_uses_current_path_and_closes_when_stopped() {
    let door = [1, 1, 0];
    let mut agent = Agent {
        horizontal_collision: true,
        path: Some(Path {
            nodes: vec![[1, 0, 0]],
            ..Path::default()
        }),
        ..Agent::default()
    };
    let mut world = TestWorld::default();
    world.blocks.insert(
        door,
        Block {
            door_open: Some(false),
            wooden_door: true,
            ..Block::default()
        },
    );
    let mut rng = LegacyRandom::new(0);
    let mut goal = goal::OpenDoorGoal::new(true);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    for _ in 0..20 {
        goal.tick(&mut cx);
    }
    assert!(!goal.can_continue_to_use(&mut cx));
    goal.stop(&mut cx);
    assert_eq!(
        world.effects,
        [Effect::Door(door, true), Effect::Door(door, false)]
    );
}

#[test]
fn ridden_follow_switches_between_behind_and_ahead_positions() {
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    world.entities.insert(
        1,
        Entity {
            controlling_passenger: Some(2),
            ..entity(1, "boat", [2.0, 0.0, 0.0])
        },
    );
    world.entities.insert(
        2,
        Entity {
            vehicle: Some(1),
            moved_horizontally_recently: true,
            direction: [1, 0, 0],
            motion_direction: [1, 0, 0],
            ..entity(2, "player", [2.0, 1.0, 0.0])
        },
    );
    let mut rng = LegacyRandom::new(0);
    let mut goal = goal::FollowPlayerRiddenEntityGoal::new(|entity| entity.is("boat"));
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert_eq!(goal.flags(), Flags::NONE);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    assert!(goal.can_continue_to_use(&mut cx));
    goal.tick(&mut cx);
    goal.tick(&mut cx);
    assert_eq!(
        world.effects,
        [
            Effect::MoveRelative(0.015),
            Effect::MoveByVelocity,
            Effect::Navigate(Destination::Position([1.0, 0.0, 0.0]), 1.0),
            Effect::MoveRelative(0.01),
            Effect::MoveByVelocity,
            Effect::Navigate(Destination::Position([12.0, 0.0, 0.0]), 1.0),
        ]
    );
}

#[test]
fn universal_anger_resets_once_per_player_hit_and_alerts_same_class() {
    let mut agent = Agent {
        body: entity(0, "wolf", [0.0; 3]),
        last_hurt_by: Some(1),
        last_hurt_timestamp: 10,
        target: Some(1),
        ..Agent::default()
    };
    let mut world = TestWorld {
        anger: true,
        ..TestWorld::default()
    };
    world
        .entities
        .insert(1, entity(1, "player", [2.0, 0.0, 0.0]));
    world.entities.insert(2, entity(2, "wolf", [2.0, 0.0, 0.0]));
    world.entities.insert(3, entity(3, "cow", [2.0, 0.0, 0.0]));
    let mut rng = LegacyRandom::new(0);
    let mut goal = goal::target::ResetUniversalAngerTargetGoal::new(true);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    assert!(!goal.can_use(&mut cx));
    assert_eq!(cx.agent.target, None);
    assert_eq!(cx.agent.anger_end_time, 400);
    cx.agent.last_hurt_by = Some(1);
    assert!(!goal.can_use(&mut cx));
    assert_eq!(
        world.effects,
        [Effect::ResetAnger(0), Effect::ResetAnger(2)]
    );
}

#[test]
fn follow_owner_uses_teleport_threshold_and_restores_water_malus() {
    let mut agent = Agent {
        owner: Some(1),
        water_malus: 7.0,
        ..Agent::default()
    };
    let mut world = TestWorld {
        entities: BTreeMap::from([(1, entity(1, "player", [11.0, 0.0, 0.0]))]),
        navigate_ok: true,
        ..TestWorld::default()
    };
    let mut rng = LegacyRandom::new(0);
    let mut goal = goal::FollowOwnerGoal::new(1.25, 5.0, 2.0);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    assert_eq!(cx.agent.water_malus, 0.0);
    goal.tick(&mut cx);
    assert!(goal.can_continue_to_use(&mut cx));
    assert_eq!(
        world.effects.last(),
        Some(&Effect::Navigate(Destination::Entity(1), 1.25))
    );
    world.entities.get_mut(&1).unwrap().pos[0] = 12.0;
    let mut cx = context(&mut agent, &mut world, &mut rng);
    for _ in 0..5 {
        goal.tick(&mut cx);
    }
    assert_eq!(world.effects.last(), Some(&Effect::TeleportToOwner(1)));
    let mut cx = context(&mut agent, &mut world, &mut rng);
    goal.stop(&mut cx);
    assert_eq!(cx.agent.water_malus, 7.0);
    assert!(cx.agent.navigation_done);
}

#[test]
fn raider_healing_goal_requires_active_raid_and_uses_reduced_cooldown() {
    let mut agent = Agent::default();
    let mut world = TestWorld {
        entities: BTreeMap::from([(1, entity(1, "pillager", [3.0, 0.0, 0.0]))]),
        ..TestWorld::default()
    };
    let mut rng = ScriptedRandom::default();
    let mut goal =
        goal::target::NearestHealableRaiderTargetGoal::new(true, |entity, _| entity.is("pillager"));
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(!goal.can_use(&mut cx));
    cx.agent.active_raid = true;
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    assert_eq!(cx.agent.target, Some(1));
    assert_eq!(goal.cooldown(), 100);
    assert!(!goal.can_use(&mut cx));
    for _ in 0..100 {
        goal.decrement_cooldown();
    }
    assert!(goal.can_use(&mut cx));
    goal.stop(&mut cx);
    assert_eq!(cx.agent.target, None);
}

#[test]
fn item_use_equips_and_cleans_up_with_finish_sound() {
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    let mut rng = ScriptedRandom::default();
    let item = Item {
        id: "minecraft:potion".into(),
        ..Item::default()
    };
    let mut goal = goal::UseItemGoal::new(
        item.clone(),
        Some("minecraft:entity.witch.drink".into()),
        |agent| agent.air_supply > 0,
    );
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    assert_eq!(cx.agent.body.main_hand, item);
    assert!(goal.can_continue_to_use(&mut cx));
    cx.agent.using_item = false;
    assert!(!goal.can_continue_to_use(&mut cx));
    goal.stop(&mut cx);
    assert_eq!(cx.agent.body.main_hand, Item::default());
    assert_eq!(
        world.effects.last(),
        Some(&Effect::Sound(
            "minecraft:entity.witch.drink".into(),
            1.0,
            1.0
        ))
    );
}

#[test]
fn zombie_melee_respects_check_and_attack_cooldowns() {
    let mut agent = Agent {
        target: Some(1),
        ..Agent::default()
    };
    let mut world = TestWorld {
        entities: BTreeMap::from([(1, entity(1, "player", [0.8, 0.0, 0.0]))]),
        time: 19,
        ..TestWorld::default()
    };
    let mut rng = ScriptedRandom::default();
    let mut goal = goal::ZombieAttackGoal::new(1.0, true);
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.time = 20;
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    for _ in 0..20 {
        goal.tick(&mut cx);
    }
    assert!(cx.agent.aggressive);
    assert_eq!(
        world
            .effects
            .iter()
            .filter(|event| **event == Effect::MeleeAttack(1))
            .count(),
        1
    );
    let mut cx = context(&mut agent, &mut world, &mut rng);
    goal.tick(&mut cx);
    assert!(!cx.agent.aggressive);
    goal.stop(&mut cx);
    assert_eq!(
        world
            .effects
            .iter()
            .filter(|event| **event == Effect::MeleeAttack(1))
            .count(),
        2
    );
}

#[test]
fn secondary_poi_sensor_uses_profession_blocks_and_erases_stale_sites() {
    let mut agent = Agent::default();
    agent
        .secondary_poi_blocks
        .push("minecraft:crafting_table".into());
    let block = Block {
        id: "minecraft:crafting_table".into(),
        ..Block::default()
    };
    let mut world = TestWorld {
        blocks: BTreeMap::from([([4, 2, 4], block.clone()), ([4, 3, 4], block)]),
        ..TestWorld::default()
    };
    let mut rng = ScriptedRandom::default();
    let mut sensor = sensing::SecondaryPoiSensor;
    SensorType::SecondaryPois
        .create()
        .register_memories(&mut agent);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    sensor.scan(&mut cx);
    assert_eq!(
        cx.agent.brain.get(SECONDARY_JOB_SITE).unwrap(),
        &[GlobalPos {
            dimension: "minecraft:overworld".into(),
            pos: [4, 2, 4]
        }]
    );
    cx.agent.secondary_poi_blocks.clear();
    sensor.scan(&mut cx);
    assert_eq!(cx.agent.brain.get(SECONDARY_JOB_SITE), None);
}

#[test]
fn powder_snow_jump_checks_walkability_and_headroom() {
    let mut agent = Agent {
        in_powder_snow: true,
        ..Default::default()
    };
    let mut world = TestWorld::default();
    let mut rng = ScriptedRandom::default();
    let mut goal = goal::ClimbOnTopOfPowderSnowGoal;
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.walks_on_snow = true;
    world.blocks.insert(
        [0, 1, 0],
        Block {
            id: "minecraft:stone".into(),
            solid: true,
            ..Default::default()
        },
    );
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.blocks.insert(
        [0, 1, 0],
        Block {
            id: "minecraft:powder_snow".into(),
            powder_snow: true,
            ..Default::default()
        },
    );
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.tick(&mut cx);
    cx.agent.in_powder_snow = false;
    assert!(!goal.can_continue_to_use(&mut cx));
    cx.agent.was_in_powder_snow = true;
    assert!(goal.can_use(&mut cx));
    assert_eq!(world.effects, [Effect::Jump]);
}

#[test]
fn leap_gates_distance_and_preserves_horizontal_momentum() {
    let mut agent = Agent {
        target: Some(1),
        ..Default::default()
    };
    let mut world = TestWorld {
        velocity: [0.5, 2., -0.5],
        ..Default::default()
    };
    let mut rng = ScriptedRandom {
        ints: [1, 0, 0].into(),
        ..Default::default()
    };
    let mut goal = goal::LeapAtTargetGoal::new(0.5);
    for (x, allowed) in [
        (1.99, false),
        (4.01, false),
        (2., false),
        (2., true),
        (4., true),
    ] {
        world.entities.insert(1, entity(1, "player", [x, 0., 0.]));
        assert_eq!(
            goal.can_use(&mut context(&mut agent, &mut world, &mut rng)),
            allowed
        );
    }
    let mut cx = context(&mut agent, &mut world, &mut rng);
    goal.start(&mut cx);
    cx.agent.on_ground = false;
    assert!(goal.can_continue_to_use(&mut cx));
    assert!(!goal.can_use(&mut cx));
    cx.agent.on_ground = true;
    assert!(!goal.can_continue_to_use(&mut cx));
    cx.agent.body.controlling_passenger = Some(2);
    assert!(!goal.can_use(&mut cx));
    assert_eq!(world.effects, [Effect::SetVelocity([0.5, 0.5, -0.1])]);
    assert_eq!(rng.calls, [3, 3, 3]);
}

#[test]
fn crossbow_waits_for_sight_draws_aims_and_fires_once() {
    let mut agent = Agent {
        target: Some(1),
        ..Default::default()
    };
    agent.body.off_hand.id = "minecraft:crossbow".into();
    let mut world = TestWorld::default();
    world.entities.insert(1, entity(1, "player", [5., 0., 0.]));
    let mut rng = ScriptedRandom {
        ints: [0, 0].into(),
        ..Default::default()
    };
    let mut goal = goal::RangedCrossbowAttackGoal::new(1., 8.);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    for _ in 0..4 {
        goal.tick(&mut cx);
    }
    assert!(!cx.agent.using_item);
    goal.tick(&mut cx);
    assert!(cx.agent.using_item);
    for _ in 0..24 {
        goal.tick(&mut cx);
    }
    assert!(cx.agent.using_item);
    goal.tick(&mut cx);
    assert!(!cx.agent.using_item);
    assert!(
        world
            .effects
            .contains(&Effect::LoadCrossbow { off_hand: true })
    );
    for _ in 0..20 {
        goal.tick(&mut context(&mut agent, &mut world, &mut rng));
    }
    world.blocked.insert(1);
    goal.tick(&mut context(&mut agent, &mut world, &mut rng));
    let shot = Effect::FireCrossbow {
        target: 1,
        off_hand: true,
        speed: 1.6,
    };
    assert!(!world.effects.contains(&shot));
    assert!(
        world
            .effects
            .contains(&Effect::Navigate(Destination::Entity(1), 0.5))
    );
    world.blocked.clear();
    let mut cx = context(&mut agent, &mut world, &mut rng);
    goal.tick(&mut cx);
    goal.tick(&mut cx);
    goal.stop(&mut cx);
    assert_eq!(world.effects.iter().filter(|e| **e == shot).count(), 1);
    assert_eq!(agent.target, None);
    assert_eq!(rng.calls, [21, 20, 21]);
}

#[test]
fn crossbow_interrupted_draw_cancels_and_requires_weapon() {
    let mut agent = Agent {
        target: Some(1),
        ..Default::default()
    };
    let mut world = TestWorld::default();
    world.entities.insert(1, entity(1, "player", [3., 0., 0.]));
    let mut rng = ScriptedRandom::default();
    let mut goal = goal::RangedCrossbowAttackGoal::new(1., 8.);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(!goal.can_use(&mut cx));
    cx.agent.body.main_hand.id = "minecraft:crossbow".into();
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    for _ in 0..5 {
        goal.tick(&mut cx);
    }
    cx.agent.using_item = false;
    goal.tick(&mut cx);
    cx.agent.body.main_hand = Item::default();
    assert!(!goal.can_continue_to_use(&mut cx));
    assert!(world.effects.contains(&Effect::ChargeCrossbow {
        off_hand: false,
        active: false
    }));
}

#[test]
fn door_breaking_obeys_rules_and_emits_each_crack_once() {
    let pos = [0, 1, 0];
    let mut agent = Agent {
        horizontal_collision: true,
        path: Some(Path {
            nodes: vec![[0; 3]],
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut world = TestWorld::default();
    world.blocks.insert(
        pos,
        Block {
            wooden_door: true,
            door_open: Some(false),
            ..Default::default()
        },
    );
    let mut rng = ScriptedRandom {
        ints: [0].into(),
        ..Default::default()
    };
    let mut goal = goal::BreakDoorGoal::default();
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.hard = true;
    world.prevent_griefing = true;
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.prevent_griefing = false;
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    for _ in 0..239 {
        goal.tick(&mut cx);
    }
    assert!(!world.effects.contains(&Effect::BreakDoor(pos)));
    let mut cx = context(&mut agent, &mut world, &mut rng);
    goal.tick(&mut cx);
    assert!(!goal.can_continue_to_use(&mut cx));
    goal.stop(&mut cx);
    let mut expected = vec![Effect::HitDoor(pos)];
    expected.extend((0..10).map(|stage| Effect::DoorCracks(pos, Some(stage))));
    expected.extend([Effect::BreakDoor(pos), Effect::DoorCracks(pos, None)]);
    assert_eq!(world.effects, expected);
    world.blocks.get_mut(&pos).unwrap().door_open = Some(true);
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
}

#[test]
fn temptation_uses_either_hand_range_and_elapsed_cooldown() {
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    let mut rng = ScriptedRandom::default();
    let mut player = entity(1, "player", [10.01, 0., 0.]);
    player.off_hand.id = "minecraft:cod".into();
    world.entities.insert(1, player);
    world.blocked.insert(1);
    let mut goal = goal::TemptGoal::new(1.2, |i| i.id == "minecraft:cod", true);
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.entities.get_mut(&1).unwrap().pos[0] = 10.;
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.start(&mut cx);
    goal.tick(&mut cx);
    assert!(
        world
            .effects
            .contains(&Effect::Navigate(Destination::Position([10., 0., 0.]), 1.2))
    );
    world.entities.get_mut(&1).unwrap().pos[0] = 6.;
    assert!(goal.can_continue_to_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.entities.get_mut(&1).unwrap().pos[0] = 5.8;
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(!goal.can_continue_to_use(&mut cx));
    goal.stop(&mut cx);
    world.time = 99;
    assert!(!goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.time = 100;
    assert!(goal.can_use(&mut context(&mut agent, &mut world, &mut rng)));
}

#[test]
fn temptation_scare_checks_rotation_only_for_skittish_mobs() {
    let mut agent = Agent::default();
    let mut world = TestWorld::default();
    let mut rng = ScriptedRandom::default();
    let mut player = entity(1, "player", [2., 0., 0.]);
    player.main_hand.id = "minecraft:salmon".into();
    world.entities.insert(1, player);
    let mut goal = goal::TemptGoal::new(1., |i| i.id == "minecraft:salmon", true);
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(goal.can_use(&mut cx));
    goal.tick(&mut cx);
    assert_eq!(world.effects.last(), Some(&Effect::StopNavigation));
    world.rotation = [5., 5.];
    assert!(goal.can_continue_to_use(&mut context(&mut agent, &mut world, &mut rng)));
    world.rotation = [5., 10.1];
    let mut cx = context(&mut agent, &mut world, &mut rng);
    assert!(!goal.can_continue_to_use(&mut cx));
    goal.can_scare = false;
    assert!(goal.can_continue_to_use(&mut cx));
    world.entities.get_mut(&1).unwrap().main_hand = Item::default();
    assert!(!goal.can_continue_to_use(&mut context(&mut agent, &mut world, &mut rng)));
}
