use super::*;
use crate::nbt::Tag;
use crate::play::LocalServer;
use std::time::{Duration, Instant};

fn until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "minecart tick did not publish the expected state"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn player(host: &LocalServer, pos: [f64; 3]) -> io::Result<roster::Slot> {
    let slot = host
        .roster
        .reserve(
            &host.world,
            &crate::play::Profile {
                name: "Observer".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    slot.stage(
        roster::Pose {
            pos,
            ..Default::default()
        },
        Default::default(),
        crate::properties::GameMode::Creative,
        Default::default(),
    );
    slot.set_mob_active(true);
    Ok(slot)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn command_minecart_placement_and_powered_activator_dispatch() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let host = LocalServer::start(root.path(), 0, registry)?;
    let key = ChunkPos::new(2, 2);
    let (view, _) = host.world.watch(key)?;
    let slot = player(&host, [35.5, 64., 40.5])?;

    host.world_command("setblock 40 63 40 redstone_block")?;
    host.world_command("setblock 40 64 40 activator_rail[shape=north_south,powered=true]")?;
    let rail = view.chunk(key).unwrap().block(40, 64, 40).unwrap().clone();
    let item = Item::new(Boat::COMMAND_CART, 1)?;
    assert!(
        host.world
            .place_cart(&view, &slot, [40, 64, 40], rail, &item, 0, 1)?
    );
    assert!(
        host.world
            .boat_snapshot(key)
            .iter()
            .any(|cart| cart.kind == Boat::COMMAND_CART)
    );

    host.world_command("setblock 44 63 40 redstone_block")?;
    host.world_command("setblock 44 64 40 activator_rail[shape=north_south,powered=true]")?;
    host.world_command(r#"/summon command_block_minecart 44.5 64.0625 40.5 {Command:"setblock ~1 ~ ~ gold_block",CustomName:"Runner"}"#)?;
    until(|| {
        view.chunk(key)
            .unwrap()
            .block(45, 64, 40)
            .is_some_and(|state| *state.name() == "minecraft:gold_block")
    });
    let carts = host.world.boat_snapshot(key);
    let cart = carts.iter().find(|cart| cart.pose.pos[0] == 44.5).unwrap();
    let fields = cart.saved_vehicle()?;
    assert_eq!(
        fields.get("CustomName"),
        Some(&Tag::String("Runner".into()))
    );
    assert!(matches!(fields.get("LastExecution"), Some(Tag::Long(_))));
    drop(slot);
    host.shutdown()
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn spawner_minecart_ticks_with_nearby_player_and_spawns_configured_mob() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let host = LocalServer::start(root.path(), 0, registry)?;
    let key = ChunkPos::new(2, 2);
    let (_view, _) = host.world.watch(key)?;
    let slot = player(&host, [35.5, 64., 40.5])?;
    host.world_command(r#"/summon spawner_minecart 40.5 64 40.5 {SpawnData:{entity:{id:"minecraft:pig",Pos:[42.5d,64d,40.5d],PersistenceRequired:1b}},Delay:2s,MinSpawnDelay:100s,MaxSpawnDelay:100s,SpawnCount:1s,RequiredPlayerRange:10s,SpawnRange:4s}"#)?;
    until(|| {
        host.world
            .mob_snapshot(key)
            .iter()
            .flat_map(|group| group.iter())
            .any(|mob| mob.kind == Kind::Pig && mob.from_spawner)
    });
    until(|| {
        host.world
            .boat_snapshot(key)
            .iter()
            .any(|cart| cart.kind == Boat::SPAWNER_CART && cart.spawner_resets == 1)
    });
    let snapshot = host.world.boat_snapshot(key);
    let fields = snapshot
        .iter()
        .find(|cart| cart.kind == Boat::SPAWNER_CART)
        .unwrap()
        .saved_vehicle()?;
    assert!(matches!(fields.get("Delay"), Some(Tag::Short(1..=100))));
    assert_eq!(fields.get("MinSpawnDelay"), Some(&Tag::Short(100)));
    drop(slot);
    host.shutdown()
}

#[test]
fn spawner_minecart_publishes_a_new_cart_after_rebuilding_the_vehicle_index() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let host = LocalServer::start(root.path(), 0, registry)?;
    let key = ChunkPos::new(2, 2);
    let (_view, _) = host.world.watch(key)?;
    let slot = player(&host, [35.5, 64., 40.5])?;
    host.world_command("setblock 40 63 40 stone")?;
    host.world_command("setblock 44 63 40 stone")?;
    host.world_command(r#"/summon spawner_minecart 40.5 64 40.5 {SpawnData:{entity:{id:"minecraft:minecart",Pos:[44.5d,64d,40.5d]}},Delay:2s,MinSpawnDelay:100s,MaxSpawnDelay:100s,SpawnCount:1s,RequiredPlayerRange:10s}"#)?;
    until(|| {
        let carts = host.world.boat_snapshot(key);
        carts
            .iter()
            .any(|cart| cart.kind == Boat::CART && cart.pose.pos[0] == 44.5)
            && carts
                .iter()
                .any(|cart| cart.kind == Boat::SPAWNER_CART && cart.spawner_resets == 1)
    });
    drop(slot);
    host.shutdown()
}

use crate::entity_combat_vehicles::{
    BlockPos, Vec3,
    vehicle::minecart::{Minecart, MinecartInterpolation, MinecartWorld, Rail, RailKind},
};
use crate::redstone::rail::Shape;

struct TestRails {
    rails: HashMap<BlockPos, Rail>,
    visited: Vec<BlockPos>,
    travel: cart::Travel,
}

impl TestRails {
    fn new(limit: f64) -> Self {
        Self {
            rails: HashMap::new(),
            visited: Vec::new(),
            travel: cart::Travel::new(limit),
        }
    }

    fn add(&mut self, [x, y, z]: [i32; 3], shape: Shape) {
        self.rails.insert(
            BlockPos(x, y, z),
            cart::Track::plain([x, y, z], shape).model(),
        );
    }
}

impl MinecartWorld for TestRails {
    fn rail_at(&self, pos: BlockPos) -> Option<Rail> {
        self.rails.get(&pos).copied()
    }

    fn move_cart(&mut self, cart: &mut Minecart, delta: Vec3) {
        self.visited.push(BlockPos::containing(cart.position));
        cart.position = cart.position + self.travel.take(delta);
    }

    fn apply_block_effects(&mut self, cart: &mut Minecart) {
        cart.velocity = self.travel.clamp(cart.velocity);
    }
}

fn test_cart(speed: f64) -> Boat {
    Boat::new(
        1,
        [1; 16],
        Boat::CART,
        EntityPose {
            pos: [0.25, 0.1, 0.5],
            motion: [speed, 0., 0.],
            ..Default::default()
        },
    )
}

#[test]
fn experiment_visits_every_rail_while_legacy_limits_displacement() {
    let mut legacy = test_cart(60.);
    let track = cart::Track::plain([0; 3], Shape::EastWest);
    assert_eq!(legacy.along_track(&track, false, 0.4), [0.4, 0., 0.]);
    let mut behavior = test_cart(60.).improved(false, 1000);
    let mut rails = TestRails::new(behavior.max_speed());
    for x in 0..=50 {
        rails.add([x, 0, 0], Shape::EastWest);
    }
    behavior.tick_server(&mut rails);
    assert_eq!(
        rails.visited,
        (0..=50).map(|x| BlockPos(x, 0, 0)).collect::<Vec<_>>()
    );
    assert!((behavior.cart.position.x - 50.25).abs() < 1e-6);
}

#[test]
fn curve_preserves_speed_and_interpolates_the_turn() {
    let mut behavior = test_cart(2.).improved(false, 60);
    let mut rails = TestRails::new(behavior.max_speed());
    rails.add([0; 3], Shape::EastWest);
    rails.add([1, 0, 0], Shape::SouthWest);
    rails.add([1, 0, 1], Shape::NorthSouth);
    let start = behavior.cart.step(0.);
    behavior.tick_server(&mut rails);
    assert_eq!(rails.visited.len(), 3);
    assert!((behavior.cart.velocity.horizontal().length() - 1.95).abs() < 1e-8);
    assert!(behavior.cart.velocity.z > 1.94);
    let mut lerp = MinecartInterpolation::default();
    lerp.enqueue(behavior.lerp_steps);
    let first = lerp.tick(start).unwrap();
    let turn = lerp.tick(first).unwrap();
    let end = lerp.tick(turn).unwrap();
    assert!(first.position.x < 1. && turn.position.x > 1.);
    assert!(turn.position.z > 0.5 && turn.position.z < 1.);
    assert!(turn.yaw.abs() > 1. && turn.yaw.abs() < 90.);
    assert!((end.position - behavior.cart.position).length() < 1e-5);
}

#[test]
fn boost_respects_dry_and_underwater_rule_limits() {
    for (rule, wet, limit) in [
        (0, false, 0.05),
        (8, false, 0.4),
        (8, true, 0.2),
        (1001, true, 25.),
    ] {
        let mut behavior = test_cart(60.).improved(wet, rule);
        assert_eq!(behavior.max_speed(), limit);
        let mut rails = TestRails::new(limit);
        for x in 0..=25 {
            rails.add([x, 0, 0], Shape::EastWest);
        }
        rails.rails.get_mut(&BlockPos(0, 0, 0)).unwrap().kind = RailKind::Powered { powered: true };
        behavior.tick_server(&mut rails);
        assert!((behavior.cart.velocity.x - limit).abs() < 1e-8);
        assert!((behavior.cart.position.x - 0.25 - limit).abs() < 1e-8);
    }
}

#[test]
fn slopes_change_momentum_and_interpolate_pitch() {
    for (shape, direction) in [(Shape::AscendingEast, 1.), (Shape::AscendingWest, -1.)] {
        let mut behavior = test_cart(0.4).improved(false, 20);
        behavior.cart.position.y = if direction > 0. { 0.35 } else { 0.85 };
        behavior.cart.first_tick = false;
        behavior.cart.on_rails = true;
        let start = behavior.cart.step(0.);
        let mut rails = TestRails::new(behavior.max_speed());
        rails.add([0; 3], shape);
        behavior.tick_server(&mut rails);
        assert!((behavior.cart.velocity.x - (0.4 - direction * 0.008) * 0.975).abs() < 1e-8);
        let mut lerp = MinecartInterpolation::default();
        lerp.enqueue(behavior.lerp_steps);
        let sample = lerp.tick(start).unwrap();
        assert!((sample.position.y - start.position.y) * direction > 0.);
        assert!((sample.pitch.abs() - 15.).abs() < 0.01);
    }
}

#[test]
fn fast_run_climbs_and_descends_without_missing_the_crest() {
    let mut behavior = test_cart(5.).improved(false, 120);
    let mut rails = TestRails::new(behavior.max_speed());
    for (x, y, shape) in [
        (0, 0, Shape::EastWest),
        (1, 0, Shape::AscendingEast),
        (2, 1, Shape::EastWest),
        (3, 0, Shape::AscendingWest),
        (4, 0, Shape::EastWest),
        (5, 0, Shape::EastWest),
    ] {
        rails.add([x, y, 0], shape);
    }
    behavior.tick_server(&mut rails);
    assert_eq!(
        rails.visited.iter().map(|p| p.0).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5]
    );
    assert!(behavior.cart.on_rails);
    assert!((behavior.cart.position.y - 0.1).abs() < 1e-5);
    assert!(behavior.lerp_steps.iter().any(|step| step.position.y > 1.));
}
