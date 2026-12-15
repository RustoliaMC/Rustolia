use super::boss::enderdragon::{DragonFlightHistory, Sample};
use super::monster::{
    BowEvent, BowShot, Giant, breeze::*, illager::*, piglin::*, skeleton::*, spider::CaveSpider,
};
use super::projectile::{
    Deflector, ItemSupplier, ProjectileDeflection, ProjectileMotion, throwableitemprojectile::*,
};
use super::vehicle::{
    boat::{ChestRaft, Raft},
    minecart::*,
};
use super::{BlockPos, Difficulty, Vec3};
use std::collections::HashMap;

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1.0e-8, "{actual} != {expected}");
}

#[test]
fn dragon_history_matches_the_canvas_ring_and_interpolation_trace() {
    let mut history = DragonFlightHistory::default();
    assert_eq!(history.get(i32::MIN), Sample::default());
    assert_eq!(history.interpolated(i32::MAX, 0.5), Sample::default());
    history.record(0., 179.);
    assert_eq!(history.get(63), Sample { y: 0., y_rot: 179. });
    for n in 1..=69 {
        history.record(f64::from(n * 2), if n == 69 { -179. } else { 179. });
    }
    assert_eq!(history.get(0).y, 138.);
    assert_eq!(history.get(63).y, 12.);
    assert_eq!(history.get(64), history.get(0));
    assert_eq!(history.get(-1), history.get(63));
    assert_eq!(
        history.interpolated(0, 0.25),
        Sample {
            y: 136.5,
            y_rot: 179.5
        }
    );
    let mut copied = DragonFlightHistory::default();
    copied.copy_from(&history);
    assert_eq!(copied, history);
    history.record(140., -178.);
    assert_eq!(copied.get(0).y, 138.);
}

#[test]
fn projectile_deflection_uses_anisotropic_power_and_the_right_random_draws() {
    let original = ProjectileMotion {
        velocity: Vec3::new(4., -3., 2.),
        yaw: 10.,
        previous_yaw: 9.,
        needs_sync: false,
    };
    let power = Vec3::new(2., 3., 4.);
    let entity = Deflector {
        look: Vec3::new(0., 1., 0.),
        known_speed: Vec3::new(3., 0., 4.),
    };
    let mut projectile = original;
    ProjectileDeflection::None.deflect(
        &mut projectile,
        Some(entity),
        || panic!("unexpected RNG draw"),
        power,
    );
    assert_eq!(projectile, original);
    for policy in [
        ProjectileDeflection::AimDeflect,
        ProjectileDeflection::MomentumDeflect,
    ] {
        policy.deflect(
            &mut projectile,
            None,
            || panic!("unexpected RNG draw"),
            power,
        );
        assert_eq!(projectile, original);
    }
    ProjectileDeflection::Reverse.deflect(&mut projectile, None, || 0.25, power);
    assert_eq!(projectile.velocity, Vec3::new(-4., 4.5, -4.));
    assert_eq!(
        (
            projectile.yaw,
            projectile.previous_yaw,
            projectile.needs_sync
        ),
        (185., 184., true)
    );
    ProjectileDeflection::AimDeflect.deflect(
        &mut projectile,
        Some(entity),
        || panic!("unexpected RNG draw"),
        power,
    );
    assert_eq!(projectile.velocity, Vec3::new(0., 3., 0.));
    ProjectileDeflection::MomentumDeflect.deflect(
        &mut projectile,
        Some(entity),
        || panic!("unexpected RNG draw"),
        power,
    );
    near(projectile.velocity.x, 1.2);
    near(projectile.velocity.z, 3.2);
    projectile.needs_sync = false;
    ProjectileDeflection::MomentumDeflect.deflect(
        &mut projectile,
        Some(Deflector::default()),
        || panic!("unexpected RNG draw"),
        power,
    );
    assert_eq!(projectile.velocity, Vec3::ZERO);
    assert!(projectile.needs_sync);
}

#[test]
fn skeleton_variants_choose_equipment_intervals_and_effects() {
    let mut parched = Parched::behavior();
    parched.reassess_weapon_goal(Weapon::Other, Weapon::Bow, Difficulty::Hard);
    assert_eq!(
        parched.combat_goal,
        CombatGoal::Bow {
            min_attack_interval: 50,
            hand: super::monster::Hand::Off
        }
    );
    assert_eq!(parched.kind.attack_interval(Difficulty::Normal), 70);
    assert_eq!(parched.kind.max_health(), 16.);
    assert_eq!(
        parched.kind.arrow_modifier(true),
        ArrowModifier::Effect {
            effect: Effect::Weakness,
            ticks: 600
        }
    );
    assert_eq!(parched.kind.arrow_modifier(false), ArrowModifier::None);
    assert!(
        !parched
            .kind
            .can_be_affected(Effect::Weakness, false, || panic!(
                "base check should short-circuit"
            ))
    );
    let wither = WitherSkeleton::behavior();
    assert_eq!(wither.kind.default_weapon(), Weapon::StoneSword);
    assert_eq!(wither.kind.attack_interval(Difficulty::Hard), 20);
    assert_eq!(wither.kind.attack_interval(Difficulty::Easy), 40);
    assert_eq!(
        wither.kind.arrow_modifier(false),
        ArrowModifier::Ignite { seconds: 100. }
    );
    assert!(wither.kind.can_be_affected(Effect::Wither, false, || true));
    assert!(!wither.kind.can_be_affected(Effect::Wither, true, || true));
    assert!(
        wither
            .target_goals()
            .any(|goal| goal == (3, SkeletonGoal::TargetPiglin))
    );
    assert!(WitherSkeleton::hurt_target(true, true, |ticks| assert_eq!(
        ticks,
        200
    )));
    let skeleton = AbstractSkeleton::new(SkeletonKind::Skeleton);
    assert_eq!(skeleton.kind.arrow_modifier(true), ArrowModifier::None);
    assert!(!skeleton.is_shaking(true, false));
    assert!(skeleton.is_shaking(false, true));
}

#[test]
fn skeleton_conversion_pauses_resets_and_retries() {
    let mut skeleton = Skeleton::default();
    for _ in 0..140 {
        assert!(!skeleton.tick(true, true, false, true, || panic!("not yet")));
    }
    assert_eq!(skeleton.save(true), (140, 300));
    let mut skeleton = Skeleton::load(Some(140), Some(300));
    assert!(!skeleton.tick(true, true, true, true, || panic!("AI disabled")));
    for _ in 0..300 {
        assert!(!skeleton.tick(true, true, false, true, || panic!("not yet")));
    }
    assert!(!skeleton.tick(true, true, false, true, || false));
    assert_eq!(skeleton.stray_conversion_time, Some(300));
    skeleton.start_freeze_conversion(0);
    assert!(skeleton.tick(true, true, false, true, || true));
    assert!(!skeleton.tick(true, true, false, false, || panic!("left snow")));
    assert_eq!(skeleton.save(false), (-1, -1));
}

#[test]
fn ranged_event_cancellation_and_spider_damage_follow_parent_results() {
    let shot = BowShot::new(Vec3::ZERO, 1., Vec3::new(3., 0., 4.), 3., 0.5, 2., true);
    near(shot.direction.y, 5. * f64::from(0.2_f32));
    shot.dispatch(
        BowEvent::Cancelled,
        |_| panic!("spawned"),
        || {},
        || panic!("used random"),
        |_| panic!("played sound"),
    );
    shot.dispatch(
        BowEvent::ReplacementProjectile,
        |_| panic!("spawned"),
        || panic!("discarded"),
        || 0.5,
        |pitch| assert_eq!(pitch, 1.),
    );
    assert!(CaveSpider::hurt_target(
        true,
        true,
        Difficulty::Hard,
        |ticks| assert_eq!(ticks, 300)
    ));
    assert!(CaveSpider::hurt_target(
        true,
        true,
        Difficulty::Normal,
        |ticks| assert_eq!(ticks, 140)
    ));
    assert!(!CaveSpider::hurt_target(
        false,
        true,
        Difficulty::Hard,
        |_| panic!("poisoned missed attack")
    ));
    assert_eq!(
        Giant::walk_target_value(BlockPos(2, 3, 4), |p| p.0 as f32),
        2.
    );
}

struct Random;
impl BreezeRandom for Random {
    fn next_float(&mut self) -> f32 {
        0.5
    }
    fn next_double(&mut self) -> f64 {
        0.25
    }
    fn next_gaussian(&mut self) -> f64 {
        0.
    }
    fn next_boolean(&mut self) -> bool {
        false
    }
    fn next_index(&mut self, upper_exclusive: usize) -> usize {
        upper_exclusive - 1
    }
}

#[derive(Default)]
struct BreezeTerrain {
    blocked: bool,
    overhead_block: bool,
    dangerous: bool,
    away: Option<Vec3>,
    tick_rate: Option<u64>,
    duration_draws: usize,
}

impl BreezeWorld for BreezeTerrain {
    fn clip_collider(&self, from: Vec3, to: Vec3) -> Option<Vec3> {
        if from.x == to.x && from.z == to.z && to.y < from.y {
            Some(Vec3::new(to.x, 0., to.z))
        } else if self.blocked {
            Some((from + to) * 0.5)
        } else {
            None
        }
    }
    fn is_honey(&self, _: BlockPos) -> bool {
        false
    }
    fn is_air_or_water(&self, _: BlockPos) -> bool {
        !self.overhead_block
    }
    fn is_dangerous_landing_surface(&self, _: BlockPos) -> bool {
        self.dangerous
    }
    fn behavior_tick_rate(&self, _: BreezeBehavior) -> Option<u64> {
        self.tick_rate
    }
    fn consume_behavior_duration_draw(&mut self) {
        self.duration_draws += 1;
    }
    fn random_position_away(
        &mut self,
        _: &BreezeBody,
        _: Vec3,
        horizontal: i32,
        vertical: i32,
    ) -> Option<Vec3> {
        assert_eq!((horizontal, vertical), (5, 5));
        self.away
    }
}

fn breeze_body() -> BreezeBody {
    BreezeBody {
        position: Vec3::new(0., 1., 0.),
        velocity: Vec3::ZERO,
        yaw: 0.,
        body_yaw: 40.,
        height: 1.77,
        gravity: 0.08,
        follow_range: 24.,
        pose: Pose::Standing,
        on_ground: true,
        in_water: false,
        in_deep_floatable_fluid: false,
        in_lava: false,
        passenger: false,
        levitating: false,
        jump_boost_power: None,
        discard_friction: false,
    }
}

fn target(x: f64) -> Target {
    Target {
        position: Vec3::new(x, 1., 0.),
        head_yaw: 0.,
        height: 2.,
        passenger: false,
    }
}

#[test]
fn breeze_line_of_sight_uses_feet_colliders_and_follow_range_floor() {
    let mut body = breeze_body();
    let world = BreezeTerrain::default();
    assert!(BreezeUtil::has_line_of_sight(
        &world,
        &body,
        target(50.).position
    ));
    assert!(!BreezeUtil::has_line_of_sight(
        &world,
        &body,
        target(50.01).position
    ));
    body.follow_range = 70.;
    assert!(BreezeUtil::has_line_of_sight(
        &world,
        &body,
        target(65.).position
    ));
    assert!(!BreezeUtil::has_line_of_sight(
        &BreezeTerrain {
            blocked: true,
            ..world
        },
        &body,
        target(5.).position
    ));
    let behind = BreezeUtil::random_point_behind_target(target(0.), &mut Random);
    near(behind.x, 0.);
    assert_eq!(behind.z, -6.);
}

#[test]
fn breeze_long_jump_gates_inhales_launches_and_lands_in_water() {
    let mut body = breeze_body();
    body.in_water = true;
    let mut brain = BreezeBrain {
        attack_target: Some(target(7.)),
        hurt_by: true,
        ..Default::default()
    };
    let mut jump = LongJump::default();
    let mut world = BreezeTerrain {
        dangerous: true,
        ..Default::default()
    };
    let mut actions = Vec::new();
    assert!(
        !jump.try_start(0, &mut world, &mut body, &mut brain, &mut Random, |a| {
            actions.push(a)
        })
    );
    world.dangerous = false;
    assert!(
        jump.try_start(0, &mut world, &mut body, &mut brain, &mut Random, |a| {
            actions.push(a)
        })
    );
    assert_eq!(brain.jump_target, Some(BlockPos(7, 1, -6)));
    assert_eq!(
        actions,
        [
            BreezeAction::ChargeSound,
            BreezeAction::LookAtFromEyes(Vec3::new(7.5, 1.5, -5.5))
        ]
    );
    brain.expire_memories(10);
    jump.tick(10, &mut body, &mut brain, &mut Random, |_| {
        panic!("still inhaling")
    });
    brain.expire_memories(11);
    jump.tick(11, &mut body, &mut brain, &mut Random, |action| {
        assert_eq!(action, BreezeAction::JumpSound)
    });
    assert!(brain.leaving_water && body.discard_friction);
    assert_eq!((body.pose, body.yaw), (Pose::LongJumping, 40.));
    near(body.velocity.x, 0.49619756028372675);
    near(body.velocity.y, 0.5163152822611224);
    near(body.velocity.z, -0.36387821087473304);
    body.on_ground = false;
    jump.tick(12, &mut body, &mut brain, &mut Random, |_| {
        panic!("still leaving water")
    });
    body.in_water = false;
    jump.tick(13, &mut body, &mut brain, &mut Random, |_| {
        panic!("airborne")
    });
    body.in_water = true;
    jump.tick(14, &mut body, &mut brain, &mut Random, |action| {
        assert_eq!(action, BreezeAction::LandSound)
    });
    assert_eq!((body.pose, body.discard_friction), (Pose::Standing, false));
    assert_eq!((brain.jump_cooldown, brain.shoot), (Some(16), Some(114)));
    jump.tick(15, &mut body, &mut brain, &mut Random, |_| {
        panic!("stopping")
    });
    assert!(brain.jump_target.is_none());
}

#[test]
fn breeze_shoot_charge_recovery_and_stuck_memory() {
    let mut body = breeze_body();
    let mut brain = BreezeBrain {
        attack_target: Some(target(16.)),
        shoot: Some(60),
        ..Default::default()
    };
    let mut shoot = Shoot::default();
    let mut world = BreezeTerrain::default();
    assert!(
        !shoot.try_start(0, &mut world, &mut body, &mut brain, |_| panic!(
            "target out of range"
        ))
    );
    assert!(brain.shoot.is_none());
    body.levitating = true;
    brain.attack_target = Some(Target {
        passenger: true,
        ..target(8.)
    });
    assert!(ShootWhenStuck::default().try_start(0, &mut world, &body, &mut brain));
    assert_eq!(brain.shoot, Some(60));
    assert!(
        shoot.try_start(0, &mut world, &mut body, &mut brain, |action| assert_eq!(
            action,
            BreezeAction::InhaleSound
        ))
    );
    assert_eq!(world.duration_draws, 2);
    let mut shots = Vec::new();
    for tick in 0..=21 {
        brain.expire_memories(tick);
        shoot.tick(tick, &mut body, &mut brain, Difficulty::Hard, |action| {
            if let BreezeAction::WindCharge {
                direction,
                speed,
                uncertainty,
            } = action
            {
                shots.push(tick);
                assert_eq!((direction.x, speed, uncertainty), (8., 0.7, -7));
                near(
                    direction.y,
                    1.6 - f64::from(body_height() / 2.) - f64::from(0.3_f32),
                );
            }
        });
    }
    assert_eq!(shots, [16]);
    assert_eq!(
        (body.pose, brain.shoot, brain.shoot_cooldown),
        (Pose::Standing, None, Some(31))
    );
}

fn body_height() -> f32 {
    breeze_body().height
}

#[test]
fn breeze_slide_chooses_clear_retreat_then_middle_circle() {
    let body = breeze_body();
    let mut brain = BreezeBrain {
        attack_target: Some(target(2.)),
        ..Default::default()
    };
    let mut world = BreezeTerrain {
        away: Some(Vec3::new(-2., 1., 0.)),
        ..Default::default()
    };
    let mut slide = Slide::default();
    assert!(slide.try_start(0, &mut world, &body, &mut brain, &mut Random));
    assert_eq!(
        brain.walk_target,
        Some(WalkTarget {
            position: BlockPos(-2, 1, 0),
            speed: 0.6,
            close_enough: 1
        })
    );
    brain.walk_target = None;
    world.blocked = true;
    world.tick_rate = Some(5);
    assert!(!slide.try_start(64, &mut world, &body, &mut brain, &mut Random));
    assert!(slide.try_start(65, &mut world, &body, &mut brain, &mut Random));
    assert_eq!(world.duration_draws, 2);
    assert_eq!(brain.walk_target.unwrap().position, BlockPos(-5, 1, 0));
}

#[test]
fn piglin_admiring_timeout_uses_strict_distance_and_strict_elapsed_checks() {
    let mut brain = PiglinBrain {
        nearest_visible_wanted_item: Some(WantedItem {
            loved: true,
            distance_squared: 36.,
        }),
        ..Default::default()
    };
    let start = StartAdmiringItemIfSeen {
        admire_duration: 20,
    };
    assert!(start.run(&mut brain, 0));
    let far = StopAdmiringIfItemTooFarAway { max_distance: 6. };
    assert!(!far.run(&mut brain, Offhand::Other));
    assert!(far.run(&mut brain, Offhand::Empty));
    assert!(start.run(&mut brain, 1));
    let tired = StopAdmiringIfTiredOfTryingToReachItem {
        max_time: 1,
        disable_time: 2,
    };
    for (tick, expected) in [Some(0), Some(1), Some(2), None].into_iter().enumerate() {
        assert!(tired.run(&mut brain, Offhand::Empty, tick as u64 + 2));
        assert_eq!(brain.time_trying_to_reach, expected);
    }
    brain.expire_memories(7);
    assert!(!start.run(&mut brain, 7));
    assert!(!StopHoldingItemIfNoLongerAdmiring::run(
        &brain,
        Offhand::BlocksAttacks,
        || panic!("blocks attacks")
    ));
    assert!(StopHoldingItemIfNoLongerAdmiring::run(
        &brain,
        Offhand::Other,
        || {}
    ));
    brain.expire_memories(8);
    assert!(start.run(&mut brain, 8));
}

#[derive(Default)]
struct HuntDraws(u64);
impl HuntRandom for HuntDraws {
    fn inclusive(&mut self, min: u64, max: u64) -> u64 {
        assert_eq!((min, max), (600, 2400));
        self.0 += 1;
        min + self.0
    }
}

#[test]
fn piglin_hunt_checks_visible_friends_then_broadcasts_and_resamples() {
    let target = HuntTarget {
        uuid: 42,
        hoglin: true,
        dead_or_dying: false,
        can_be_hunted: true,
    };
    let mut body = PiglinBrain {
        nearest_visible_huntable_hoglin: Some(target),
        cant_reach_walk_target_since: Some(1),
        ..Default::default()
    };
    let mut nearby = PiglinBrain {
        hunted_recently: Some(Timed::new((), 0, 2)),
        ..Default::default()
    };
    let mut random = HuntDraws::default();
    fn run(body: &mut PiglinBrain, nearby: &mut PiglinBrain, random: &mut HuntDraws) -> bool {
        StartHuntingHoglin::run(
            HuntParticipant {
                brain: body,
                can_hunt: true,
                target_attackable: true,
                prefer_new_target: true,
            },
            false,
            &mut [HuntParticipant {
                brain: nearby,
                can_hunt: true,
                target_attackable: true,
                prefer_new_target: true,
            }],
            &mut [VisibleAdult::Nearby(0)],
            3,
            random,
        )
    }
    assert!(!run(&mut body, &mut nearby, &mut random));
    assert_eq!(random.0, 0);
    nearby.expire_memories(3);
    assert!(run(&mut body, &mut nearby, &mut random));
    assert_eq!(random.0, 4);
    assert_eq!(body.angry_at, Some(Timed::new(42, 3, 600)));
    assert_eq!(nearby.angry_at, body.angry_at);
    assert_eq!(body.cant_reach_walk_target_since, None);
    assert_eq!(body.hunted_recently, Some(Timed::new((), 3, 602)));
    assert_eq!(nearby.hunted_recently, Some(Timed::new((), 3, 604)));
    body.attack_target = Some(HuntTarget {
        dead_or_dying: true,
        ..target
    });
    assert!(RememberIfHoglinWasKilled::run(&mut body, 4, &mut random));
    assert_eq!(body.hunted_recently, Some(Timed::new((), 4, 605)));
}

#[test]
fn illusioner_spells_and_client_mirrors_follow_their_own_timers() {
    let mut illusioner = Illusioner::default();
    assert_eq!(
        illusioner.try_start_spell(1, Some(10), false, 3.),
        Some(SpellAction::Prepare(Spell::Mirror))
    );
    assert_eq!(illusioner.arm_pose(), ArmPose::Spellcasting);
    for _ in 0..9 {
        illusioner.tick_spell_goal(
            Some(10),
            |_| panic!("early spell event"),
            |_| panic!("warming up"),
        );
        illusioner.tick_casting();
    }
    let mut actions = Vec::new();
    illusioner.tick_spell_goal(
        Some(10),
        |spell| spell == Spell::Mirror,
        |action| actions.push(action),
    );
    assert_eq!(
        actions,
        [
            SpellAction::Invisibility { ticks: 1200 },
            SpellAction::CastSound
        ]
    );
    for _ in 0..11 {
        illusioner.tick_casting();
    }
    assert_eq!(illusioner.try_start_spell(22, Some(10), true, 2.), None);
    assert_eq!(
        illusioner.try_start_spell(22, Some(10), true, 2.1),
        Some(SpellAction::Prepare(Spell::Blindness))
    );
    #[derive(Default)]
    struct MirrorRandom {
        int_draws: u8,
        double_draws: u8,
    }
    impl IllusionerRandom for MirrorRandom {
        fn next_int(&mut self, bound: i32) -> i32 {
            self.int_draws += 1;
            bound - 1
        }
        fn next_double(&mut self) -> f64 {
            self.double_draws += 1;
            0.75
        }
    }
    let mut random = MirrorRandom::default();
    let mut frame = MirrorFrame {
        invisible: true,
        tick_count: 1200,
        hurt_time: 0,
        hurt_duration: 10,
        position: Vec3::ZERO,
        width: 1.,
        height: 2.,
    };
    let mut effects = Vec::new();
    illusioner.client_mirror_tick(frame, &mut random, |effect| effects.push(effect));
    assert_eq!(
        effects[..16],
        [MirrorAction::CloudParticle(Vec3::new(0.25, 1.5, 0.5)); 16]
    );
    assert_eq!(effects[16], MirrorAction::MoveSound(Vec3::ZERO));
    assert_eq!(illusioner.illusion_offsets(0.), [Vec3::ZERO; 4]);
    for tick in 1201..=1203 {
        frame.tick_count = tick;
        illusioner.client_mirror_tick(frame, &mut random, |_| panic!("unexpected particles"));
    }
    assert_eq!((random.int_draws, random.double_draws), (12, 32));
    assert_eq!(illusioner.illusion_offsets(0.), [Vec3::new(3., 1., 3.); 4]);
}

#[derive(Default)]
struct Track {
    rails: HashMap<BlockPos, Rail>,
    conductor: Option<BlockPos>,
    block_movement: bool,
    pickups: bool,
    queried_entities: Vec<CollisionEntity>,
    moves: usize,
    effects: usize,
    activated: Vec<(BlockPos, bool)>,
    collision_actions: Vec<CollisionAction>,
}
impl Track {
    fn add(&mut self, x: i32, y: i32, z: i32, shape: RailShape, kind: RailKind) {
        self.rails.insert(BlockPos(x, y, z), Rail { shape, kind });
    }
}
impl MinecartWorld for Track {
    fn rail_at(&self, pos: BlockPos) -> Option<Rail> {
        self.rails.get(&pos).copied()
    }
    fn move_cart(&mut self, cart: &mut Minecart, delta: Vec3) {
        self.moves += 1;
        cart.horizontal_collision = self.block_movement;
        if !self.block_movement {
            cart.position = cart.position + delta;
        }
    }
    fn is_redstone_conductor(&self, pos: BlockPos) -> bool {
        self.conductor == Some(pos)
    }
    fn apply_block_effects(&mut self, _: &mut Minecart) {
        self.effects += 1;
    }
    fn activate(&mut self, _: &mut Minecart, pos: BlockPos, powered: bool) {
        self.activated.push((pos, powered));
    }
    fn collision_entities(&mut self, _: &Minecart, _: Vec3, _: bool) -> Vec<CollisionEntity> {
        self.queried_entities.clone()
    }
    fn allow_collision(
        &mut self,
        _: &Minecart,
        _: CollisionEntity,
        action: CollisionAction,
    ) -> bool {
        self.collision_actions.push(action);
        true
    }
    fn pickup(&mut self, cart: &mut Minecart, _: CollisionEntity) -> bool {
        cart.occupied = true;
        self.queried_entities.clear();
        self.block_movement = false;
        self.pickups = true;
        true
    }
}

fn cart_at(x: f64, z: f64, velocity: Vec3) -> NewMinecartBehavior {
    NewMinecartBehavior::new(Minecart {
        position: Vec3::new(x, 0.1, z),
        velocity,
        settings: MinecartSettings {
            friction_disabled: true,
            ..Default::default()
        },
        ..Default::default()
    })
}

#[test]
fn minecart_applies_cap_then_powered_boost_and_water_drag() {
    let mut track = Track::default();
    track.add(
        0,
        0,
        0,
        RailShape::EastWest,
        RailKind::Powered { powered: true },
    );
    let mut cart = cart_at(0.1, 0.5, Vec3::new(0.8, 0., 0.));
    cart.tick_server(&mut track);
    near(cart.cart.position.x, 0.56);
    near(cart.cart.velocity.x, 0.46);
    assert_eq!((track.moves, track.effects), (1, 2));
    cart.cart.in_water = true;
    assert_eq!(cart.max_speed(), 0.2);
    near(
        cart.calculate_slope_speed(Vec3::ZERO, RailShape::AscendingEast)
            .x,
        -0.0015625,
    );
    near(
        cart.calculate_slope_speed(Vec3::new(1., 0., 0.), RailShape::AscendingWest)
            .x,
        1.004,
    );
}

#[test]
fn minecart_brakes_and_can_start_from_a_powered_conductor() {
    let mut track = Track::default();
    track.add(
        0,
        0,
        0,
        RailShape::EastWest,
        RailKind::Powered { powered: false },
    );
    for (speed, expected) in [(0.02, 0.), (0.4, 0.2)] {
        let mut cart = cart_at(0.25, 0.5, Vec3::new(speed, 0., 0.));
        cart.tick_server(&mut track);
        near(cart.cart.velocity.x, expected);
        near(cart.cart.position.x, 0.25 + expected);
    }
    track.add(
        0,
        0,
        0,
        RailShape::EastWest,
        RailKind::Powered { powered: true },
    );
    track.conductor = Some(BlockPos(-1, 0, 0));
    let mut cart = cart_at(0.25, 0.5, Vec3::ZERO);
    cart.tick_server(&mut track);
    near(cart.cart.velocity.x, 0.2);
}

#[test]
fn minecart_consumes_movement_across_a_curve_and_activates_each_rail() {
    let mut track = Track::default();
    track.add(0, 0, 0, RailShape::EastWest, RailKind::Normal);
    track.add(1, 0, 0, RailShape::SouthWest, RailKind::Normal);
    track.add(
        1,
        0,
        1,
        RailShape::NorthSouth,
        RailKind::Activator { powered: true },
    );
    let mut cart = cart_at(0.75, 0.5, Vec3::new(1.2, 0., 0.));
    cart.cart.settings.max_speed_override = Some(1.2);
    cart.tick_server(&mut track);
    assert_eq!(track.moves, 3);
    assert_eq!(track.effects, 6);
    assert_eq!(track.activated, [(BlockPos(1, 0, 1), true)]);
    assert!(cart.cart.position.z > 1.2);
    assert!(cart.cart.position.z < 1.3);
    assert!(cart.cart.position.x > 1.49 && cart.cart.position.x < 1.51);
    assert_eq!(cart.lerp_steps.len(), 3);
    assert!(cart.lerp_steps[1].yaw.is_finite());
}

#[test]
fn minecart_resting_between_opposing_slopes_and_blocked_motion() {
    let mut track = Track::default();
    track.add(0, 0, 0, RailShape::AscendingWest, RailKind::Normal);
    track.add(1, 0, 0, RailShape::AscendingEast, RailKind::Normal);
    let mut cart = cart_at(0.99, 0.5, Vec3::new(0.04, 0., 0.));
    cart.cart.position.y = 0.11;
    cart.cart.first_tick = false;
    cart.cart.on_rails = true;
    cart.tick_server(&mut track);
    assert_eq!(cart.cart.velocity, Vec3::ZERO);
    assert!(cart.cart.position.x > 1.);
    near(cart.cart.position.y, 0.1);
    assert_eq!(track.moves, 1);

    track.block_movement = true;
    track.add(0, 0, 0, RailShape::EastWest, RailKind::Normal);
    let mut cart = cart_at(0.25, 0.5, Vec3::new(0.2, 0., 0.));
    cart.tick_server(&mut track);
    near(cart.cart.position.x, 0.25);
    assert_eq!(cart.cart.velocity, Vec3::ZERO);
    assert_eq!(cart.lerp_steps.last().unwrap().weight, 1.);
}

#[test]
fn minecart_retries_displacement_after_pickup_resolves_collision() {
    let entity = CollisionEntity {
        id: 1,
        kind: CollisionKind::Other,
        passenger: false,
        passenger_of_cart: false,
        same_vehicle: false,
        pushable: true,
    };
    let mut track = Track {
        block_movement: true,
        queried_entities: vec![entity],
        ..Default::default()
    };
    track.add(0, 0, 0, RailShape::EastWest, RailKind::Normal);
    let mut cart = cart_at(0.25, 0.5, Vec3::new(0.2, 0., 0.));
    cart.tick_server(&mut track);
    assert!(track.pickups);
    assert_eq!(track.moves, 2);
    assert_eq!(track.collision_actions, [CollisionAction::Pickup]);
    near(cart.cart.position.x, 0.45);
}

#[test]
fn minecart_invalid_velocity_and_iteration_limits_are_bounded() {
    let mut track = Track::default();
    for x in 0..=300 {
        track.add(x, 0, 0, RailShape::EastWest, RailKind::Normal);
    }
    for invalid in [f64::NAN, f64::INFINITY, f64::MAX] {
        let mut cart = cart_at(0.25, 0.5, Vec3::new(invalid, 0., 0.));
        cart.tick_server(&mut track);
        assert_eq!(cart.cart.velocity, Vec3::ZERO);
        assert!(cart.cart.position.is_finite());
    }
    let mut cart = cart_at(0.25, 0.5, Vec3::new(1_000., 0., 0.));
    cart.cart.settings.max_speed_override = Some(1_000.);
    cart.tick_server(&mut track);
    assert_eq!(track.moves, NewMinecartBehavior::MAX_TRACK_ITERATIONS);
    assert_eq!(cart.cart.velocity, Vec3::ZERO);
}

#[test]
fn minecart_step_codec_and_weighted_lerp_match_canvas_trace() {
    let step = MinecartStep {
        position: Vec3::new(1., 0., 0.),
        movement: Vec3::new(0.5, 0., 0.),
        yaw: -179.,
        pitch: 45.,
        weight: 1.,
    };
    let wire = step.encode().map(|byte| format!("{byte:02x}")).concat();
    assert_eq!(
        wire,
        "3ff0000000000000000000000000000000000000000000003fe00000000000000000000000000000000000000000000080203f800000"
    );
    assert_eq!(
        MinecartStep::decode(&step.encode()).unwrap(),
        MinecartStep { yaw: -180., ..step }
    );
    assert!(MinecartStep::decode(&step.encode()[..53]).is_none());

    let mut interpolation = MinecartInterpolation::default();
    assert!(interpolation.step_at(0.).is_none());
    interpolation.enqueue([
        step,
        MinecartStep {
            position: Vec3::new(1., 0., 2.),
            movement: Vec3::new(0., 0., 0.5),
            yaw: -90.,
            pitch: 0.,
            weight: 2.,
        },
    ]);
    interpolation
        .tick(MinecartStep {
            yaw: 179.,
            ..MinecartStep::ZERO
        })
        .unwrap();
    let sample = interpolation.step_at(0.5).unwrap().sample();
    assert_eq!(sample.position, Vec3::new(0.5, 0., 0.));
    assert_eq!(sample.movement, Vec3::new(0.25, 0., 0.));
    assert_eq!((sample.yaw, sample.pitch), (180., 22.5));
    interpolation.tick(sample).unwrap();
    assert_eq!(
        interpolation.step_at(1.).unwrap().sample().position,
        Vec3::new(1., 0., 1.)
    );
}

#[derive(Clone, Debug, PartialEq)]
struct Item(u8);
impl ProjectileItem for Item {
    fn copy_one(&self) -> Self {
        Self(self.0.min(1))
    }
    fn is_empty(&self) -> bool {
        self.0 == 0
    }
}

#[test]
fn snowball_retains_a_single_item_and_dispatches_canvas_player_knockback() {
    let mut ball = Snowball(ThrowableItemProjectile::from_owner(
        1,
        0.,
        2.,
        1.,
        &Item(16),
    ));
    assert_eq!(*ball.item(), Item(1));
    near(ball.0.position.y, 2. - f64::from(0.1_f32));
    let mut particles = 0;
    ball.death_particles(|particle, position| {
        assert_eq!(particle, SnowballParticle::Item(&Item(1)));
        assert_eq!(position, ball.0.position);
        particles += 1;
    });
    assert_eq!(particles, 8);
    let mut actions = Vec::new();
    ball.hit(
        true,
        Some((SnowballTarget::ServerPlayer, Vec3::ZERO)),
        true,
        |action| actions.push(action),
    );
    assert_eq!(
        actions,
        [
            SnowballAction::ThrownDamage {
                amount: 0,
                owner: Some(1)
            },
            SnowballAction::Knockback {
                strength: 0.4,
                x: 0.,
                z: 1.
            },
            SnowballAction::SyncVelocity,
            SnowballAction::BroadcastDeath,
            SnowballAction::DiscardHit,
        ]
    );
    ball.0.load_item(None, || Item(0));
    ball.death_particles(|particle, _| assert_eq!(particle, SnowballParticle::Snowball));
}

#[derive(Default)]
struct SplashWorld {
    cancel_water: bool,
    cancel_lingering: bool,
    actions: Vec<PotionAction>,
    clouds: Vec<LingeringCloud<Item>>,
    discarded: usize,
    water_events: usize,
    lingering_events: usize,
}
impl PotionWorld for SplashWorld {
    fn living_splash_targets(&mut self, _: Vec3) -> Vec<LivingSplashTarget> {
        vec![LivingSplashTarget {
            id: 2,
            position: Vec3::new(4., 0., 0.),
            alive: true,
            water_sensitive: true,
            on_fire: true,
            axolotl: true,
        }]
    }
    fn water_splash_event(&mut self, _: Option<PotionHit>, splash: &mut WaterSplash) -> bool {
        self.water_events += 1;
        assert!(splash.damage.is_empty() && splash.extinguish.is_empty());
        !self.cancel_water
    }
    fn douse_block(&self, _: BlockPos) -> Option<DouseBlock> {
        Some(DouseBlock::Fire)
    }
    fn allow_douse(&mut self, pos: BlockPos, _: DouseBlock) -> bool {
        pos.0 >= 0
    }
    fn apply(&mut self, action: PotionAction) {
        self.actions.push(action);
    }
}
impl LingeringPotionWorld<Item> for SplashWorld {
    fn lingering_splash_event(
        &mut self,
        _: Option<PotionHit>,
        _: &mut LingeringCloud<Item>,
    ) -> LingeringSplashDecision {
        self.lingering_events += 1;
        LingeringSplashDecision {
            cancelled: self.cancel_lingering,
            allows_empty_creation: false,
        }
    }
    fn add_cloud(&mut self, cloud: LingeringCloud<Item>) {
        self.clouds.push(cloud);
    }
    fn discard_cloud(&mut self, _: LingeringCloud<Item>) {
        self.discarded += 1;
    }
}

#[test]
fn lingering_events_remain_independent_and_cloud_uses_entity_position() {
    let potion = ThrownLingeringPotion(AbstractThrownPotion(ThrowableItemProjectile::thrown(
        Vec3::ZERO,
        &Item(1),
    )));
    let contents = PotionContents {
        has_effects: true,
        rehydrates_axolotls: true,
        hurts_water_sensitive: true,
        extinguishes_entities: true,
        ..Default::default()
    };
    let mut world = SplashWorld {
        cancel_water: true,
        ..Default::default()
    };
    let hit = PotionHit::Entity {
        position: Vec3::new(2., 3., 4.),
        id: 3,
    };
    potion.splash(&mut world, Some(hit), contents, true, Some(1));
    assert_eq!((world.water_events, world.lingering_events), (1, 1));
    let cloud = &world.clouds[0];
    assert_eq!(
        (cloud.position, cloud.owner, cloud.duration, cloud.wait_time),
        (Vec3::new(2., 3., 4.), Some(1), 600, 10)
    );
    assert_eq!(
        (cloud.radius, cloud.radius_on_use, cloud.radius_per_tick),
        (3., -0.5, -0.005)
    );
    assert!(matches!(
        world.actions.as_slice(),
        [PotionAction::Particles { .. }, PotionAction::DiscardHit]
    ));
    world.cancel_lingering = true;
    world.actions.clear();
    potion.splash(&mut world, None, contents, false, None);
    assert_eq!(world.discarded, 1);
    assert_eq!(world.actions, [PotionAction::DiscardHit]);
}

#[test]
fn water_splash_douses_only_accepted_blocks_and_rehydrates_outside_radius() {
    let potion = ThrownLingeringPotion(AbstractThrownPotion(ThrowableItemProjectile::thrown(
        Vec3::ZERO,
        &Item(1),
    )));
    let mut world = SplashWorld::default();
    potion.splash(
        &mut world,
        Some(PotionHit::Block {
            position: BlockPos(0, 0, 0),
            face: Face::Up,
        }),
        PotionContents {
            douses_fire: true,
            rehydrates_axolotls: true,
            hurts_water_sensitive: true,
            extinguishes_entities: true,
            ..Default::default()
        },
        false,
        None,
    );
    let doused: Vec<_> = world
        .actions
        .iter()
        .filter_map(|action| match action {
            PotionAction::Douse { position, .. } => Some(*position),
            _ => None,
        })
        .collect();
    assert_eq!(
        doused,
        [
            BlockPos(0, 1, 0),
            BlockPos(0, 0, 0),
            BlockPos(0, 1, -1),
            BlockPos(1, 1, 0),
            BlockPos(0, 1, 1)
        ]
    );
    assert!(world.actions.contains(&PotionAction::Rehydrate(2)));
    assert_eq!(world.discarded, 1);
}

#[test]
fn raft_and_chest_raft_use_float_ride_height() {
    let height = 0.5625_f32;
    let expected = f64::from(height * 0.8888889_f32);
    assert_eq!(Raft::<Item>::ride_height(height), expected);
    assert_eq!(ChestRaft::<Item, ()>::ride_height(height), expected);
}

#[test]
fn command_minecart_only_runs_on_powered_activation_with_four_tick_spacing() {
    #[derive(Default)]
    struct Command {
        saved: (String, String),
        executions: usize,
    }

    impl MinecartCommand for Command {
        type Output = String;
        type Saved = (String, String);

        fn load(&mut self, saved: &Self::Saved) {
            self.saved = saved.clone();
        }
        fn save(&self) -> Self::Saved {
            self.saved.clone()
        }
        fn command(&self) -> &str {
            &self.saved.0
        }
        fn set_command(&mut self, command: String) {
            self.saved.0 = command;
        }
        fn last_output(&self) -> &String {
            &self.saved.1
        }
        fn set_last_output(&mut self, output: String) {
            self.saved.1 = output;
        }
        fn perform_command(&mut self, source: CommandSource) {
            assert_eq!(source.permission_level, 2);
            self.executions += 1;
            self.set_last_output(format!("run {}", self.executions));
        }
    }

    let mut cart = MinecartCommandBlock::new(Command::default());
    cart.load(&("say loaded".into(), "old".into()));
    assert_eq!(cart.synced_command, "say loaded");
    assert_eq!(cart.synced_last_output, "old");
    let source = CommandSource {
        position: Vec3::ZERO,
        yaw: 0.,
        pitch: 0.,
        permission_level: 2,
        valid: true,
    };
    for (tick, powered, ran) in [
        (3, true, false),
        (4, false, false),
        (4, true, true),
        (7, true, false),
        (8, true, true),
    ] {
        assert_eq!(cart.activate(tick, powered, source), ran);
    }
    assert_eq!(cart.synced_last_output, "run 2");
    assert_eq!(cart.interact(), InteractionResult::Fail);
    cart.receive_command("say synced".into());
    cart.receive_last_output("synced".into());
    assert_eq!(cart.save(), ("say synced".into(), "synced".into()));
}

#[test]
fn spawner_minecart_ticks_at_the_moved_position_and_relays_entity_events() {
    #[derive(Default)]
    struct Spawner {
        ticks: Vec<(bool, BlockPos)>,
        last_event: Option<(bool, u8)>,
        state: u16,
    }

    impl SpawnerLogic for Spawner {
        type Saved = u16;
        fn server_tick(&mut self, pos: BlockPos, mut broadcast_entity_event: impl FnMut(u8)) {
            self.ticks.push((true, pos));
            broadcast_entity_event(1);
        }
        fn client_tick(&mut self, pos: BlockPos) {
            self.ticks.push((false, pos));
        }
        fn on_event(&mut self, server: bool, id: u8) {
            self.last_event = Some((server, id));
        }
        fn load(&mut self, _: BlockPos, saved: &u16) {
            self.state = *saved;
        }
        fn save(&self) -> u16 {
            self.state
        }
    }

    let position = Vec3::new(-0.1, 1.2, 2.3);
    let block_position = BlockPos(-1, 1, 2);
    let mut server = MinecartSpawner::new(Spawner::default(), true);
    let mut events = Vec::new();
    server.tick(|| position, |id| events.push(id));
    assert_eq!(events, [1]);
    assert_eq!(server.spawner.ticks, [(true, block_position)]);
    server.load(position, &42);
    assert_eq!(server.save(), 42);

    let mut client = MinecartSpawner::new(Spawner::default(), false);
    client.tick(|| position, |_| panic!("client broadcast"));
    client.handle_entity_event(1);
    assert_eq!(client.spawner.ticks, [(false, block_position)]);
    assert_eq!(client.spawner.last_event, Some((false, 1)));
}

#[test]
fn crossbow_always_runs_the_attack_callback_and_uses_canvas_uncertainty() {
    use super::monster::{CrossbowAttackMob, Hand, RangedAttackMob};

    #[derive(Default)]
    struct CrossbowMob(u8);

    impl RangedAttackMob for CrossbowMob {
        type Target = u128;
        fn perform_ranged_attack(&mut self, _target: Self::Target, _power: f32) {}
    }

    impl CrossbowAttackMob for CrossbowMob {
        fn set_charging_crossbow(&mut self, _: bool) {}
        fn target(&self) -> Option<u128> {
            Some(123)
        }
        fn on_crossbow_attack_performed(&mut self) {
            self.0 += 1;
        }
    }

    let mut mob = CrossbowMob::default();
    mob.perform_crossbow_attack(
        false,
        true,
        1.6,
        14,
        Difficulty::Normal,
        |hand, power, spread, target| {
            assert_eq!(
                (hand, power, spread, target),
                (Hand::Off, 1.6, 6., Some(123))
            );
        },
    );
    mob.perform_crossbow_attack(
        true,
        true,
        1.6,
        2,
        Difficulty::Easy,
        |hand, _, spread, _| {
            assert_eq!((hand, spread), (Hand::Main, 0.));
        },
    );
    mob.perform_crossbow_attack(false, false, 1., 14, Difficulty::Normal, |_, _, _, _| {
        panic!("no crossbow")
    });
    assert_eq!(mob.0, 3);
}
