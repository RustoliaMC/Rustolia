use std::collections::{HashMap, VecDeque};

use super::*;
use long_jump::*;
use spear::*;

const ACTOR: EntityId = EntityId(1);
const TARGET: EntityId = EntityId(2);
const MOUNT_ID: EntityId = EntityId(3);
const TEST: MemoryKey<i32> = MemoryKey::new("test");
const COPIED: MemoryKey<i32> = MemoryKey::new("copied");

#[derive(Default)]
struct ScriptedRandom {
    ints: VecDeque<u64>,
    floats: VecDeque<f32>,
    bounds: Vec<u64>,
    float_calls: usize,
}
impl Random for ScriptedRandom {
    fn next_u64(&mut self) -> u64 {
        self.ints.pop_front().unwrap_or(0)
    }
    fn below(&mut self, bound: u64) -> u64 {
        self.bounds.push(bound);
        self.next_u64() % bound.max(1)
    }
    fn float(&mut self) -> f32 {
        self.float_calls += 1;
        self.floats.pop_front().unwrap_or(0.)
    }
}
#[derive(Default)]
struct TestWorld {
    entities: HashMap<EntityId, Entity>,
    brains: HashMap<EntityId, Memories>,
    blocks: HashMap<BlockPos, Block>,
    positions: VecDeque<Vec3>,
    requests: Vec<RandomPosition>,
    actions: Vec<Command>,
    level: ScriptedRandom,
    actor_random: ScriptedRandom,
    shuffle: ScriptedRandom,
    tick_rate: Option<Tick>,
    now: Tick,
    nav_done: bool,
    path: Option<Path>,
    candidate_path: Option<Path>,
    remote: Option<EntityId>,
    target_decision: Option<TargetDecision>,
    poi: HashMap<BlockPos, Poi>,
    inventory: Vec<ItemStack>,
    offers: Vec<Offer>,
}
impl TestWorld {
    fn with_actor() -> Self {
        let mut world = Self::default();
        world.entities.insert(ACTOR, Entity::default());
        world
    }
    fn actor(&mut self) -> &mut Entity {
        self.entities.get_mut(&ACTOR).unwrap()
    }
    fn context<'a>(&'a mut self, memory: &'a mut Memories, timestamp: Tick) -> Context<'a> {
        Context {
            world: self,
            memory,
            actor: ACTOR,
            timestamp,
        }
    }
}
impl World for TestWorld {
    fn entity(&self, id: EntityId) -> Option<Entity> {
        self.entities.get(&id).cloned()
    }
    fn level_random(&mut self) -> &mut dyn Random {
        &mut self.level
    }
    fn entity_random(&mut self, _: EntityId) -> &mut dyn Random {
        &mut self.actor_random
    }
    fn shuffle_random(&mut self) -> &mut dyn Random {
        &mut self.shuffle
    }
    fn command(&mut self, id: EntityId, command: Command) {
        if let Some(e) = self.entities.get_mut(&id) {
            match &command {
                Command::StartUsingMainHand => e.using_item = true,
                Command::StopUsingItem => e.using_item = false,
                Command::UnRide | Command::Dismount => e.vehicle = None,
                Command::Pose(pose) => e.pose = *pose,
                Command::Velocity(velocity) => e.velocity = *velocity,
                Command::NavigatePath(path, _) => self.path = *path,
                Command::StopNavigation => self.path = None,
                _ => {}
            }
        }
        self.actions.push(command);
    }
    fn game_time(&self) -> Tick {
        self.now
    }
    fn behavior_tick_rate(&self, _: EntityId, _: &str) -> Option<Tick> {
        self.tick_rate
    }
    fn brain(&self, id: EntityId) -> Option<&Memories> {
        self.brains.get(&id)
    }
    fn brain_mut(&mut self, id: EntityId) -> Option<&mut Memories> {
        self.brains.get_mut(&id)
    }
    fn owns_entity(&self, id: EntityId) -> bool {
        self.remote != Some(id)
    }
    fn target_event(
        &mut self,
        _: EntityId,
        target: Option<EntityId>,
        _: TargetReason,
    ) -> TargetDecision {
        self.target_decision
            .unwrap_or(TargetDecision::Accept(target))
    }
    fn block(&self, pos: BlockPos) -> Block {
        self.blocks.get(&pos).copied().unwrap_or_default()
    }
    fn random_position(&mut self, _: EntityId, request: RandomPosition) -> Option<Vec3> {
        self.requests.push(request);
        self.positions.pop_front()
    }
    fn navigation_done(&self, _: EntityId) -> bool {
        self.nav_done
    }
    fn navigation_path(&self, _: EntityId) -> Option<Path> {
        self.path
    }
    fn create_path(&mut self, _: EntityId, _: BlockPos, _: i32, _: Option<i32>) -> Option<Path> {
        self.candidate_path
    }
    fn poi_at(&self, pos: BlockPos) -> Option<Poi> {
        self.poi.get(&pos).copied()
    }
    fn profession_matches_poi(&self, id: EntityId, _: Poi) -> bool {
        self.entities
            .get(&id)
            .is_some_and(|e| e.profession == "farmer")
    }
    fn inventory(&self, _: EntityId) -> Vec<ItemStack> {
        self.inventory.clone()
    }
    fn offers(&self, _: EntityId) -> Vec<Offer> {
        self.offers.clone()
    }
    fn grow_crop(&mut self, _: EntityId, slot: usize, pos: BlockPos) -> bool {
        if let Some(crop) = self.blocks.get_mut(&pos).filter(|crop| crop.immature_crop) {
            crop.immature_crop = false;
            self.inventory[slot].count -= 1;
            true
        } else {
            false
        }
    }
}
fn memory(requirements: impl IntoIterator<Item = Requirement>) -> Memories {
    let mut memories = Memories::default();
    assert!(memories.register_requirements(requirements));
    memories
}

#[derive(Default)]
struct Hooks(Vec<&'static str>);
impl BehaviorHooks for Hooks {
    fn check_start(&mut self, _: &mut Context<'_>) -> bool {
        self.0.push("check");
        true
    }
    fn start(&mut self, _: &mut Context<'_>) {
        self.0.push("start");
    }
    fn can_continue(&mut self, _: &mut Context<'_>) -> bool {
        self.0.push("continue");
        true
    }
    fn tick(&mut self, _: &mut Context<'_>) {
        self.0.push("tick");
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.0.push("stop");
    }
}
#[test]
fn behavior_checks_memory_samples_inclusive_end_and_enforces_tick_rate() {
    let mut world = TestWorld::with_actor();
    world.level.ints.push_back(2);
    let mut memory = memory([TEST.registered()]);
    let mut behavior = Behavior::new(
        "Probe",
        [TEST.present()],
        IntRange::new(2, 4).unwrap(),
        Hooks::default(),
    );
    assert!(!behavior.try_start(&mut world.context(&mut memory, 10)));
    assert!(behavior.hooks().0.is_empty());
    memory.set(TEST, 7);
    assert!(behavior.try_start(&mut world.context(&mut memory, 10)));
    assert_eq!(behavior.end_timestamp(), 14);
    memory.erase(TEST);
    behavior.tick_or_stop(&mut world.context(&mut memory, 14));
    assert_eq!(behavior.status(), Status::Running);
    behavior.tick_or_stop(&mut world.context(&mut memory, 15));
    assert_eq!(behavior.status(), Status::Stopped);
    assert_eq!(
        behavior.hooks().0,
        ["check", "start", "continue", "tick", "stop"]
    );
    memory.set(TEST, 7);
    world.tick_rate = Some(4);
    assert!(!behavior.try_start(&mut world.context(&mut memory, 17)));
    assert!(behavior.try_start(&mut world.context(&mut memory, 18)));
    behavior.do_stop(&mut world.context(&mut memory, 18));
    assert_eq!(behavior.status(), Status::Stopped);
    assert_eq!(world.level.bounds, [3, 3]);
    assert_eq!(IntRange::new(7, 6), None);
}
#[test]
fn do_nothing_uses_duration_and_ignores_behavior_tick_rate() {
    let mut world = TestWorld::with_actor();
    world.tick_rate = Some(1_000);
    let mut memory = Memories::default();
    let mut idle = do_nothing(IntRange::fixed(5));
    assert!(idle.try_start(&mut world.context(&mut memory, 0)));
    idle.tick_or_stop(&mut world.context(&mut memory, 5));
    assert_eq!(idle.status(), Status::Running);
    idle.tick_or_stop(&mut world.context(&mut memory, 6));
    assert_eq!(idle.status(), Status::Stopped);
}
fn child(label: &'static str, succeeds: bool) -> Box<dyn BehaviorControl> {
    Box::new(BehaviorBuilder::checked(
        label,
        [COPIED.registered()],
        move |c| {
            c.emit(Command::Sound(label, 1., 1.));
            succeeds
        },
    ))
}
#[test]
fn ordered_gate_try_all_and_run_one_erase_exit_memory() {
    for (policy, attempted) in [(RunningPolicy::RunOne, 2), (RunningPolicy::TryAll, 3)] {
        let mut world = TestWorld::with_actor();
        let mut memory = memory([TEST.registered()]);
        let children = ShufflingList::new([
            (child("first", false), 1),
            (child("second", true), 1),
            (child("third", true), 1),
        ])
        .unwrap();
        let mut gate = GateBehavior::new(
            vec![TEST.present()],
            vec![TEST.0],
            OrderPolicy::Ordered,
            policy,
            children,
        );
        assert_eq!(
            gate.required_memories().into_iter().collect::<Vec<_>>(),
            ["copied", "test"]
        );
        memory.register(COPIED);
        assert!(!gate.try_start(&mut world.context(&mut memory, 0)));
        memory.set(TEST, 42);
        assert!(gate.try_start(&mut world.context(&mut memory, 0)));
        assert_eq!(world.actions.len(), attempted);
        assert_eq!(world.actions[0], Command::Sound("first", 1., 1.));
        assert_eq!(world.actions[1], Command::Sound("second", 1., 1.));
        gate.tick_or_stop(&mut world.context(&mut memory, 0));
        assert_eq!(gate.status(), Status::Stopped);
        assert!(!memory.has(TEST));
    }
}
#[test]
fn run_one_shuffles_in_place_and_starts_only_the_successful_child() {
    let mut world = TestWorld::with_actor();
    world.shuffle.floats.extend([0.1, 0.9, 0.2, 0.8]);
    let mut memory = memory([COPIED.registered()]);
    let children = ShufflingList::new([(child("a", true), 1), (child("b", true), 1)]).unwrap();
    let mut run_one = RunOne::create(vec![], children);
    assert!(run_one.try_start(&mut world.context(&mut memory, 0)));
    run_one.tick_or_stop(&mut world.context(&mut memory, 0));
    assert!(run_one.try_start(&mut world.context(&mut memory, 1)));
    assert_eq!(
        world.actions,
        [Command::Sound("b", 1., 1.), Command::Sound("a", 1., 1.)]
    );
}
#[test]
fn trigger_gate_discards_sorted_copy_and_reports_success_even_if_all_fail() {
    let mut world = TestWorld::with_actor();
    world.shuffle.floats.extend([0.1, 0.9]);
    let mut memory = Memories::default();
    let first: Box<dyn Trigger> = Box::new(|c: &mut Context<'_>| {
        c.emit(Command::Sound("first", 1., 1.));
        true
    });
    let second: Box<dyn Trigger> = Box::new(|c: &mut Context<'_>| {
        c.emit(Command::Sound("second", 1., 1.));
        true
    });
    let triggers = ShufflingList::new([(first, 1), (second, 1)]).unwrap();
    let mut gate = TriggerGate::trigger_one_shuffled(triggers);
    assert!(gate.try_start(&mut world.context(&mut memory, 0)));
    assert_eq!(world.shuffle.float_calls, 2);
    assert_eq!(world.actions, [Command::Sound("first", 1., 1.)]);
    let fail: Box<dyn Trigger> = Box::new(|_: &mut Context<'_>| false);
    let mut gate = TriggerGate::create(
        ShufflingList::new([(fail, 1)]).unwrap(),
        OrderPolicy::Ordered,
        RunningPolicy::TryAll,
    );
    assert!(gate.try_start(&mut world.context(&mut memory, 0)));
}
#[test]
fn weighted_shuffle_uses_float_exponent_stable_ties_and_rejects_invalid_weights() {
    let mut list =
        ShufflingList::new([("light", 1), ("heavy", 4), ("zero1", 1), ("zero2", 2)]).unwrap();
    assert_eq!(list.add("bad", 0), Err(InvalidWeight(0)));
    assert_eq!(
        ShufflingList::<&str>::weighted_key(1., -2),
        Err(InvalidWeight(-2))
    );
    assert_eq!(ShufflingList::<&str>::weighted_key(0.0625, 4), Ok(-0.5));
    let mut random = ScriptedRandom::default();
    random.floats.extend([0.4, 0.0625, 0., 0.]);
    list.shuffle(&mut random);
    assert_eq!(
        list.iter().copied().collect::<Vec<_>>(),
        ["heavy", "light", "zero1", "zero2"]
    );
    let mut legacy = LegacyRandom::new(0);
    assert_eq!(legacy.below(100), 60);
    assert_eq!(LegacyRandom::new(0).float(), 0.73096776);
}
#[test]
fn declarative_groups_distinguish_unregistered_absent_and_present_and_expire_values() {
    let mut world = TestWorld::with_actor();
    let mut memory = Memories::default();
    let mut copy = utility::copy_memory_with_expiry(TEST, COPIED, IntRange::fixed(2), |_| true);
    assert!(!copy.try_start(&mut world.context(&mut memory, 0)));
    memory.register(TEST);
    memory.set(TEST, 7);
    assert!(!copy.try_start(&mut world.context(&mut memory, 0)));
    memory.register(COPIED);
    assert!(copy.try_start(&mut world.context(&mut memory, 0)));
    assert_eq!(copy.status(), Status::Running);
    copy.tick_or_stop(&mut world.context(&mut memory, 0));
    assert_eq!(copy.status(), Status::Stopped);
    assert_eq!(memory.get(COPIED), Some(&7));
    memory.tick_expiry();
    memory.tick_expiry();
    assert_eq!(memory.get(COPIED), Some(&7));
    memory.tick_expiry();
    assert!(!memory.has(COPIED));
    memory.register(NEARBY);
    memory.set(NEARBY, Vec::new());
    assert!(memory.check(NEARBY.absent()));
}
#[test]
fn declarative_sequence_short_circuits_and_keeps_accessor_snapshot() {
    let mut world = TestWorld::with_actor();
    let mut memory = memory([TEST.registered(), COPIED.registered()]);
    memory.set(TEST, 1);
    let builder = BehaviorBuilder::present(TEST)
        .group(BehaviorBuilder::registered(COPIED))
        .map(|(test, copied)| (test.value().copied(), copied));
    let mut probe = builder.apply("probe", |(test, copied), c| {
        assert_eq!(test, Some(2));
        assert!(copied.value().is_none());
        copied.set(c.memory, 99);
        assert!(copied.value().is_none());
        true
    });
    let mut sequence = BehaviorBuilder::sequence(
        |c: &mut Context<'_>| {
            c.memory.set(TEST, 2);
            false
        },
        BehaviorBuilder::checked("never", [], |_| {
            panic!("failed first trigger must stop evaluation")
        }),
    );
    assert!(!sequence.try_start(&mut world.context(&mut memory, 0)));
    assert!(probe.try_start(&mut world.context(&mut memory, 0)));
    assert_eq!(memory.get(COPIED), Some(&99));
}
#[test]
fn ballistic_solution_matches_canvas_equation_and_rejects_invalid_inputs() {
    let body = Entity::default();
    let target = Vec3::new(4.5, 0., 0.);
    let jump = calculate_jump_vector_for_angle(&body, target, 2., 45, None).unwrap();
    let expected = (0.32f64 / 2.).sqrt() * f64::from(0.95f32);
    assert!((jump.x - expected).abs() < 1e-7 && (jump.y - expected).abs() < 1e-7 && jump.z == 0.);
    assert!(calculate_jump_vector_for_angle(&body, target, 0.1, 45, None).is_none());
    assert!(
        calculate_jump_vector_for_angle(&body, Vec3::new(4.5, 10., 0.), 5., 45, None).is_none()
    );
    assert!(calculate_jump_vector_for_angle(&body, Vec3::new(0., 1., 0.), 5., 45, None).is_none());
    assert!(calculate_jump_vector_for_angle(&body, target, 5., 90, None).is_none());
    assert!(calculate_jump_vector_for_angle(&body, target, f32::NAN, 45, None).is_none());
    let mut samples = Vec::new();
    let mut clipped = |point, width, height| {
        samples.push((point, width, height));
        false
    };
    assert!(calculate_jump_vector_for_angle(&body, target, 2., 45, Some(&mut clipped)).is_none());
    assert_eq!(samples.len(), 1);
    assert_eq!(
        (samples[0].1, samples[0].2),
        (body.long_jump_width, body.long_jump_height)
    );
    assert!(samples[0].0.x > 0. && samples[0].0.y > 0.);
}
#[test]
fn long_jump_prepares_then_launches_and_mid_jump_handles_landing() {
    let mut world = TestWorld::with_actor();
    world.actor().jump_strength = 3.;
    let mut memory = memory([
        LOOK.registered(),
        LONG_JUMP_COOLDOWN.registered(),
        LONG_JUMP_MID.registered(),
    ]);
    let config = JumpConfig {
        cooldown: IntRange::fixed(20),
        height: 0,
        width: 1,
        velocity_multiplier: 1.,
    };
    let mut jump = long_jump_to_random_pos(config, |_| "launch", |_, _| true);
    assert!(jump.try_start(&mut world.context(&mut memory, 0)));
    jump.tick_or_stop(&mut world.context(&mut memory, 0));
    assert!(memory.has(LOOK));
    jump.tick_or_stop(&mut world.context(&mut memory, 39));
    assert!(!memory.has(LONG_JUMP_MID));
    jump.tick_or_stop(&mut world.context(&mut memory, 40));
    assert!(memory.has(LONG_JUMP_MID));
    world.actor().on_ground = false;
    let mut mid = long_jump_mid_jump(config.cooldown, "land");
    assert!(mid.try_start(&mut world.context(&mut memory, 41)));
    assert_eq!(world.actor().pose, Pose::LongJumping);
    world.actor().on_ground = true;
    let velocity = world.actor().velocity;
    mid.tick_or_stop(&mut world.context(&mut memory, 42));
    assert_eq!(world.actor().velocity.x, velocity.x * f64::from(0.1f32));
    assert_eq!(world.actor().pose, Pose::Standing);
    assert!(!memory.has(LONG_JUMP_MID));
    assert_eq!(memory.get(LONG_JUMP_COOLDOWN), Some(&20));
}
#[test]
fn spear_approach_charge_and_retreat_exchange_memories_and_navigation_commands() {
    let mut world = TestWorld::with_actor();
    world.actor().kinetic_use_duration = Some(2);
    world.actor().vehicle = Some(MOUNT_ID);
    world.actor().root_vehicle = Some(MOUNT_ID);
    world.entities.insert(
        MOUNT_ID,
        Entity {
            charge_speed: 1.5,
            ..Entity::default()
        },
    );
    world.entities.insert(
        TARGET,
        Entity {
            position: Vec3::new(10., 0., 0.),
            ..Entity::default()
        },
    );
    let mut memory = memory([
        ATTACK.registered(),
        SPEAR_STATUS.registered(),
        ENGAGE_TIME.registered(),
        CHARGE_POSITION.registered(),
        FLEEING_TIME.registered(),
        FLEEING_POSITION.registered(),
        LOOK.registered(),
    ]);
    memory.set(ATTACK, TARGET);
    let mut approach = spear_approach(1., 4.);
    assert!(approach.try_start(&mut world.context(&mut memory, 0)));
    approach.tick_or_stop(&mut world.context(&mut memory, 500));
    assert_eq!(memory.get(SPEAR_STATUS), Some(&SpearStatus::Approach));
    assert!(
        world
            .actions
            .contains(&Command::NavigateEntity(TARGET, 1.5))
    );
    world.entities.get_mut(&TARGET).unwrap().position.x = 3.;
    approach.tick_or_stop(&mut world.context(&mut memory, 501));
    assert_eq!(memory.get(SPEAR_STATUS), Some(&SpearStatus::Charging));

    let mut attack = spear_attack(2., 1., 4.);
    assert!(attack.try_start(&mut world.context(&mut memory, 501)));
    assert!(world.actor().using_item);
    let away = Vec3::new(-5., 0., 0.);
    world.positions.push_back(away);
    attack.tick_or_stop(&mut world.context(&mut memory, 502));
    assert!(world.actions.contains(&Command::NavigateEntity(TARGET, 3.)));
    assert_eq!(
        world.requests[0],
        RandomPosition::Away {
            min: 5.,
            max: 6.,
            vertical: 7,
            target: Vec3::new(3., 0., 0.)
        }
    );
    assert_eq!(memory.get(CHARGE_POSITION), Some(&away));
    attack.tick_or_stop(&mut world.context(&mut memory, 503));
    assert!(
        world
            .actions
            .contains(&Command::NavigatePosition(away, 1.5))
    );
    attack.tick_or_stop(&mut world.context(&mut memory, 504));
    assert!(!world.actor().using_item);
    assert_eq!(memory.get(SPEAR_STATUS), Some(&SpearStatus::Retreat));
    assert!(!memory.has(CHARGE_POSITION) && !memory.has(ENGAGE_TIME));

    let mut retreat = spear_retreat(0.5);
    assert!(!retreat.try_start(&mut world.context(&mut memory, 504)));
    world.positions.push_back(away);
    assert!(retreat.try_start(&mut world.context(&mut memory, 505)));
    retreat.tick_or_stop(&mut world.context(&mut memory, 505));
    assert!(
        world
            .actions
            .contains(&Command::NavigatePosition(away, 0.75))
    );
    assert_eq!(memory.get(FLEEING_TIME), Some(&1));
    world.nav_done = true;
    retreat.tick_or_stop(&mut world.context(&mut memory, 506));
    assert!(
        !memory.has(SPEAR_STATUS) && !memory.has(FLEEING_TIME) && !memory.has(FLEEING_POSITION)
    );
    assert!(world.actions.contains(&Command::Aggressive(false)));
}
#[test]
fn warden_unrides_and_prefers_roar_target_over_disturbance() {
    let mut world = TestWorld::with_actor();
    let mut memory = memory([
        LOOK.registered(),
        ROAR_TARGET.registered(),
        DISTURBANCE.registered(),
        ATTACK.registered(),
    ]);
    let mut force = warden::force_unmount();
    assert!(!force.try_start(&mut world.context(&mut memory, 0)));
    world.actor().vehicle = Some(MOUNT_ID);
    assert!(force.try_start(&mut world.context(&mut memory, 0)));
    assert_eq!(world.actions, [Command::UnRide]);
    assert!(world.actor().vehicle.is_none());
    force.tick_or_stop(&mut world.context(&mut memory, 0));
    assert_eq!(force.status(), Status::Stopped);
    let mut look = warden::set_warden_look_target();
    assert!(!look.trigger(&mut world.context(&mut memory, 0)));
    let pos = BlockPos::new(1, 2, 3);
    memory.set(DISTURBANCE, pos);
    assert!(look.trigger(&mut world.context(&mut memory, 0)));
    assert_eq!(memory.get(LOOK), Some(&pos.into()));
    memory.set(ROAR_TARGET, TARGET);
    world.entities.insert(
        TARGET,
        Entity {
            position: Vec3::new(-0.1, 2.5, 3.9),
            ..Entity::default()
        },
    );
    assert!(look.trigger(&mut world.context(&mut memory, 0)));
    assert_eq!(memory.get(LOOK), Some(&BlockPos::new(-1, 2, 3).into()));
    memory.set(ATTACK, TARGET);
    assert!(!look.trigger(&mut world.context(&mut memory, 0)));
}
#[test]
fn panic_prefers_water_and_clears_state_after_its_timeout() {
    let mut world = TestWorld::with_actor();
    world.actor().on_fire = true;
    let water = BlockPos::new(1, 0, 0);
    world.blocks.insert(
        water,
        Block {
            fluid: Some("water"),
            ..Block::default()
        },
    );
    let mut memory = memory([
        HURT_BY.registered(),
        PANICKING.registered(),
        WALK.registered(),
    ]);
    memory.set(HURT_BY, Damage("panic_causes"));
    let mut panic = animal::animal_panic(1.5);
    assert!(panic.try_start(&mut world.context(&mut memory, 0)));
    assert!(memory.has(PANICKING));
    assert_eq!(world.actions, [Command::StopNavigation]);
    world.nav_done = true;
    panic.tick_or_stop(&mut world.context(&mut memory, 100));
    assert_eq!(memory.get(WALK), Some(&WalkTarget::new(water, 1.5, 0)));
    assert!(world.requests.is_empty());
    panic.tick_or_stop(&mut world.context(&mut memory, 101));
    assert!(!memory.has(PANICKING));
}
#[test]
fn baby_follow_adult_obeys_region_guard_and_sets_eye_tracker_when_requested() {
    let mut world = TestWorld::with_actor();
    world.actor().baby = true;
    world.entities.insert(
        TARGET,
        Entity {
            position: Vec3::new(3., 0., 0.),
            ..Entity::default()
        },
    );
    let mut memory = memory([ADULT.registered(), LOOK.registered(), WALK.registered()]);
    let mut follow =
        animal::baby_follow_adult_with(IntRange::new(2, 4).unwrap(), |_| 1.2, ADULT, true);
    memory.set(ADULT, TARGET);
    world.remote = Some(TARGET);
    assert!(follow.trigger(&mut world.context(&mut memory, 0)));
    assert!(!memory.has(ADULT) && !memory.has(WALK));
    world.remote = None;
    memory.set(ADULT, TARGET);
    assert!(follow.trigger(&mut world.context(&mut memory, 0)));
    assert_eq!(
        memory.get(WALK),
        Some(&WalkTarget::new(
            EntityTracker::with_target_eye(TARGET, true, true),
            1.2,
            1
        ))
    );
}
#[test]
fn move_sink_tracks_unreachable_since_then_replaces_path_for_moving_target() {
    let mut world = TestWorld::with_actor();
    world.now = 15;
    let mut memory = memory([
        WALK.registered(),
        PATH.registered(),
        CANT_REACH.registered(),
    ]);
    world.entities.insert(
        TARGET,
        Entity {
            position: Vec3::new(5.1, 0., 0.),
            ..Entity::default()
        },
    );
    memory.set(WALK, WalkTarget::new(TARGET, 0.5, 1));
    let mut sink = movement::move_to_target_sink(IntRange::fixed(200));
    world.candidate_path = Some(Path {
        id: 1,
        target: BlockPos::new(3, 0, 0),
        can_reach: false,
    });
    assert!(sink.try_start(&mut world.context(&mut memory, 20)));
    assert_eq!(memory.get(CANT_REACH), Some(&15));
    assert_eq!(memory.get(PATH).map(|path| path.id), Some(1));
    world.entities.get_mut(&TARGET).unwrap().position.x = 8.;
    world.candidate_path = Some(Path {
        id: 2,
        target: BlockPos::new(8, 0, 0),
        can_reach: true,
    });
    sink.tick_or_stop(&mut world.context(&mut memory, 21));
    assert!(!memory.has(CANT_REACH));
    assert_eq!(memory.get(PATH).map(|path| path.id), Some(2));
    world.actor().position.x = 7.1;
    sink.tick_or_stop(&mut world.context(&mut memory, 22));
    assert!(!memory.has(PATH) && !memory.has(WALK));
    assert_eq!(world.actions.last(), Some(&Command::StopNavigation));
}
#[test]
fn nearby_liquid_search_extends_retry_time_and_targets_shore() {
    let mut world = TestWorld::with_actor();
    let shore = BlockPos::new(1, 0, 0);
    let beside = shore.offset(0, 0, -1);
    world.blocks.insert(
        shore.below(),
        Block {
            collision: true,
            ..Block::default()
        },
    );
    world.blocks.insert(
        beside,
        Block {
            air: true,
            ..Block::default()
        },
    );
    world.blocks.insert(
        beside.below(),
        Block {
            fluid: Some("water"),
            ..Block::default()
        },
    );
    let mut memory = memory([ATTACK.registered(), WALK.registered(), LOOK.registered()]);
    let mut seek = movement::try_find_land_near_liquid(2, 0.7, "water");
    assert!(seek.trigger(&mut world.context(&mut memory, 0)));
    assert_eq!(memory.get(WALK), Some(&WalkTarget::new(shore, 0.7, 0)));
    memory.erase(WALK);
    assert!(seek.trigger(&mut world.context(&mut memory, 39)));
    assert!(seek.trigger(&mut world.context(&mut memory, 40)));
    assert!(!memory.has(WALK));
    assert!(seek.trigger(&mut world.context(&mut memory, 80)));
    assert!(memory.has(WALK));
}
#[test]
fn trackers_distinguish_eye_coordinates_block_center_and_visibility() {
    let mut world = TestWorld::with_actor();
    world.entities.insert(
        TARGET,
        Entity {
            position: Vec3::new(-0.2, 2.2, 0.1),
            eye_height: 1.2,
            ..Entity::default()
        },
    );
    let mut memory = memory([VISIBLE.registered()]);
    memory.set(VISIBLE, vec![TARGET]);
    let tracked: PositionTracker = EntityTracker::new(TARGET, true).into();
    let eye_block: PositionTracker = EntityTracker::with_target_eye(TARGET, false, true).into();
    assert_eq!(
        tracked.current_block_position(&world),
        Some(BlockPos::new(-1, 2, 0))
    );
    assert_eq!(
        eye_block.current_block_position(&world),
        Some(BlockPos::new(-1, 3, 0))
    );
    assert_eq!(
        tracked.current_position(&world),
        Some(world.entities[&TARGET].eye())
    );
    assert!(tracked.is_visible_by(&world.context(&mut memory, 0)));
    world.entities.get_mut(&TARGET).unwrap().alive = false;
    assert!(!tracked.is_visible_by(&world.context(&mut memory, 0)));
    let vector = Vec3::new(1.3, 2.2, -0.01);
    assert_eq!(
        PositionTracker::from(vector).current_position(&world),
        Some(vector)
    );
    assert_eq!(
        WalkTarget::new(vector, 1., 0)
            .target
            .current_position(&world),
        Some(vector.block().center())
    );
}
#[test]
fn villager_panic_and_calm_down_use_squared_danger_distance_and_refresh_schedule() {
    let mut world = TestWorld::with_actor();
    world.entities.insert(
        TARGET,
        Entity {
            position: Vec3::new(6., 0., 0.),
            ..Entity::default()
        },
    );
    let mut memory = memory([
        HURT_BY.registered(),
        HURT_BY_ENTITY.registered(),
        HOSTILE.registered(),
        WALK.registered(),
    ]);
    memory.set(WALK, WalkTarget::new(BlockPos::new(5, 0, 0), 1., 1));
    memory.set(HOSTILE, TARGET);
    let mut panic = villager::villager_panic_trigger();
    assert!(panic.try_start(&mut world.context(&mut memory, 100)));
    assert!(!memory.has(WALK));
    panic.tick_or_stop(&mut world.context(&mut memory, 100));
    assert_eq!(
        world.actions,
        [
            Command::ActivateActivity("panic"),
            Command::SpawnGolemIfNeeded(100, 3)
        ]
    );
    memory.erase(HOSTILE);
    memory.set(HURT_BY_ENTITY, TARGET);
    let mut calm = villager::villager_calm_down();
    assert!(calm.trigger(&mut world.context(&mut memory, 101)));
    assert!(memory.has(HURT_BY_ENTITY));
    world.entities.get_mut(&TARGET).unwrap().position.x = 6.1;
    assert!(calm.trigger(&mut world.context(&mut memory, 102)));
    assert!(!memory.has(HURT_BY_ENTITY));
    assert_eq!(
        world.actions.last(),
        Some(&Command::UpdateActivityFromSchedule)
    );
}
#[test]
fn villager_yields_unclaimed_job_site_to_first_reachable_profession() {
    let mut world = TestWorld::with_actor();
    let job = GlobalPos {
        dimension: 0,
        pos: BlockPos::new(3, 0, 0),
    };
    world.poi.insert(
        job.pos,
        Poi {
            kind: "composter",
            valid_range: 1,
        },
    );
    world.entities.insert(
        TARGET,
        Entity {
            kind: "villager",
            profession: "farmer",
            ..Entity::default()
        },
    );
    world.brains.insert(
        TARGET,
        memory([
            POTENTIAL_JOB_SITE.registered(),
            JOB_SITE.registered(),
            LOOK.registered(),
            WALK.registered(),
        ]),
    );
    world.candidate_path = Some(Path {
        id: 1,
        target: job.pos,
        can_reach: true,
    });
    let mut memory = memory([
        POTENTIAL_JOB_SITE.registered(),
        JOB_SITE.registered(),
        NEARBY.registered(),
        WALK.registered(),
        LOOK.registered(),
    ]);
    memory.set(NEARBY, vec![TARGET]);
    memory.set(POTENTIAL_JOB_SITE, job);
    let mut yield_job = villager::yield_job_site(0.5);
    assert!(yield_job.trigger(&mut world.context(&mut memory, 0)));
    assert!(!memory.has(POTENTIAL_JOB_SITE));
    let recipient = &world.brains[&TARGET];
    assert_eq!(recipient.get(POTENTIAL_JOB_SITE), Some(&job));
    assert_eq!(recipient.get(WALK), Some(&WalkTarget::new(job.pos, 0.5, 1)));
    assert_eq!(world.actions, [Command::DebugPoi(job.pos)]);
}
#[test]
fn villager_bonemeal_samples_crops_and_respects_restart_delay() {
    let mut world = TestWorld::with_actor();
    world.actor().tick_count = 10;
    world.actor().position = Vec3::new(0.5, 0.5, 0.5);
    let pos = BlockPos::new(0, 0, 0);
    world.blocks.insert(
        pos,
        Block {
            immature_crop: true,
            ..Block::default()
        },
    );
    world.inventory.push(ItemStack {
        item: "bone_meal",
        count: 2,
        max_stack: 64,
        villager_food: false,
    });
    let mut memory = memory([LOOK.registered(), WALK.registered()]);
    let mut work = villager::use_bonemeal();
    assert!(work.try_start(&mut world.context(&mut memory, 0)));
    work.tick_or_stop(&mut world.context(&mut memory, 0));
    assert_eq!(world.inventory[0].count, 1);
    assert!(world.actions.contains(&Command::PlantGrowth(pos, 15)));
    work.tick_or_stop(&mut world.context(&mut memory, 1));
    assert_eq!(work.status(), Status::Stopped);
    memory.erase(LOOK);
    memory.erase(WALK);
    world.blocks.get_mut(&pos).unwrap().immature_crop = true;
    world.actor().tick_count = 169;
    assert!(!work.try_start(&mut world.context(&mut memory, 169)));
    world.actor().tick_count = 170;
    assert!(work.try_start(&mut world.context(&mut memory, 170)));
}

#[test]
fn weighted_records_default_to_one_and_encode_current_weights() {
    let list = ShufflingList::decode([
        WeightedRecord {
            data: "default",
            weight: None,
        },
        WeightedRecord {
            data: "heavy",
            weight: Some(9),
        },
    ])
    .unwrap();
    let pairs: Vec<_> = list
        .encode()
        .map(|record| (*record.data, record.weight))
        .collect();
    assert_eq!(pairs, [("default", Some(1)), ("heavy", Some(9))]);
    assert!(matches!(
        ShufflingList::decode([WeightedRecord {
            data: (),
            weight: Some(0)
        }]),
        Err(InvalidWeight(0))
    ));
}

#[test]
fn gate_reports_start_when_no_child_starts_and_stops_on_its_next_tick() {
    let mut world = TestWorld::with_actor();
    let mut memory = memory([TEST.registered(), COPIED.registered()]);
    memory.set(TEST, 1);
    let mut gate = GateBehavior::new(
        vec![],
        vec![TEST.0],
        OrderPolicy::Ordered,
        RunningPolicy::RunOne,
        ShufflingList::new([(child("refuses", false), 1)]).unwrap(),
    );
    assert!(gate.try_start(&mut world.context(&mut memory, 0)));
    assert_eq!(gate.status(), Status::Running);
    assert!(memory.has(TEST));
    gate.tick_or_stop(&mut world.context(&mut memory, 0));
    assert_eq!(gate.status(), Status::Stopped);
    assert!(!memory.has(TEST));
}

#[test]
fn preferred_long_jump_selects_preferred_block_even_when_drawn_second() {
    let mut world = TestWorld::with_actor();
    world.actor().jump_strength = 4.;
    let preferred = BlockPos::new(1, 0, 0);
    world.blocks.insert(
        preferred.below(),
        Block {
            jumpable_bed: true,
            ..Block::default()
        },
    );
    let mut memory = memory([
        LOOK.registered(),
        LONG_JUMP_COOLDOWN.registered(),
        LONG_JUMP_MID.registered(),
    ]);
    let config = JumpConfig {
        cooldown: IntRange::fixed(20),
        height: 0,
        width: 1,
        velocity_multiplier: 1.,
    };
    let mut jump = long_jump_to_preferred_block(
        config,
        |_| "jump",
        |_, _| true,
        PreferredBlock {
            tag: "jumpable_bed",
            chance: 1.,
        },
    );
    assert!(jump.try_start(&mut world.context(&mut memory, 0)));
    jump.tick_or_stop(&mut world.context(&mut memory, 0));
    assert_eq!(memory.get(LOOK), Some(&preferred.into()));
}

#[test]
fn show_trades_excludes_sold_out_offers_and_cycles_every_forty_ticks() {
    let mut world = TestWorld::with_actor();
    let stack = |item| ItemStack {
        item,
        count: 1,
        max_stack: 64,
        villager_food: false,
    };
    world.entities.insert(
        TARGET,
        Entity {
            kind: "player",
            main_hand: Some(stack("emerald")),
            ..Entity::default()
        },
    );
    world.offers = vec![
        Offer {
            cost_a: "emerald",
            cost_b: None,
            result: stack("book"),
            out_of_stock: true,
        },
        Offer {
            cost_a: "emerald",
            cost_b: None,
            result: stack("apple"),
            out_of_stock: false,
        },
        Offer {
            cost_a: "wheat",
            cost_b: Some("emerald"),
            result: stack("bread"),
            out_of_stock: false,
        },
    ];
    let mut memory = memory([INTERACTION.registered(), LOOK.registered()]);
    memory.set(INTERACTION, TARGET);
    let mut show = villager::show_trades_to_player(IntRange::fixed(60));
    assert!(show.try_start(&mut world.context(&mut memory, 0)));
    for tick in 0..40 {
        show.tick_or_stop(&mut world.context(&mut memory, tick));
    }
    assert_eq!(
        world.actions,
        [
            Command::ShowMainHand(Some(stack("apple"))),
            Command::MainHandDropChance(0.),
            Command::ShowMainHand(Some(stack("bread"))),
            Command::MainHandDropChance(0.),
        ]
    );
    show.tick_or_stop(&mut world.context(&mut memory, 61));
    assert!(!memory.has(INTERACTION));
    assert_eq!(
        world.actions.last(),
        Some(&Command::MainHandDropChance(0.085))
    );
}
