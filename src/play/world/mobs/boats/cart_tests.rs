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
