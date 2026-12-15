use super::*;
use crate::fluids::{Fluids, VANILLA_FLUIDS};
use crate::gamerules::{Rule, SavedRules, Value};
use crate::random::RandomSource;
use crate::registry::VANILLA_SNAPSHOT;
use crate::tick::Action;

#[test]
#[ignore = "requires the Canvas registry and fluids snapshots"]
fn lava_random_tick_obeys_speed_radius_and_owner_veto_across_chunks() -> io::Result<()> {
    const EAST: ChunkPos = ChunkPos::new(3, 2);
    const SOURCE: [i32; 3] = [47, 64, 40];
    const TARGET: [i32; 3] = [48, 65, 40];
    const SEED: i64 = 53_433;
    let lava = BlockState::new("minecraft:lava").with_property("level", "0");
    let stone = BlockState::new("minecraft:stone");
    let planks = BlockState::new("minecraft:oak_planks");
    let dir = TestDir::new();
    {
        let save = Save::open(&dir.0)?;
        let mut rules = SavedRules::open_disposable(&dir.0)?;
        rules.values.random_tick_speed = 0;
        rules.values.fire_spread_radius_around_player = -1;
        rules.save()?;

        // Confine the source and keep it the only randomly ticking block
        // in the entity-ticking chunk. Its sole fuel is across the seam.
        let mut center =
            ChunkData::new_flat(CENTER, -4, 24, &[(128, stone.clone())], "minecraft:plains")
                .unwrap();
        let [x, y, z] = SOURCE;
        center.set_block(x, y, z, lava.clone()).unwrap();
        for (dx, dz) in [(-1, 0), (0, -1), (0, 1)] {
            center.set_block(x + dx, y, z + dz, stone.clone()).unwrap();
        }
        let mut east = crate::storage::flat_chunk(EAST);
        east.set_block(x + 1, y, z, planks.clone()).unwrap();
        save.write(&center)?;
        save.write(&east)?;
    }

    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let flows = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    let (send, events) = mpsc::channel();
    let veto = AtomicBool::new(true);
    let settings = PlaySettings {
        fluids: Some(flows.clone()),
        fire_events: Some(Arc::new(move |event| {
            let owned = event.owner.owns(CENTER) && event.owner.owns(EAST);
            send.send((owned, event)).unwrap();
            if veto.swap(false, Ordering::Relaxed) {
                FireReply::Cancel
            } else {
                FireReply::Allow
            }
        })),
        ..Default::default()
    };
    let (mut world, executor) = World::open(&dir.0, TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        &dir.0,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let clock = time::Time::start(&dir.0, &registry, &world, None)?;
    world.time = Some(clock.clone());
    world.install_circuit(false, 1_000_000, None);
    world.install_fluids(flows);
    let roster = Roster::default();
    world.install_mobs(&dir.0, registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    let control = world.live.control(CENTER).unwrap();
    control.post(Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());

    // Replay one owner pass from the same Canvas random stream for each
    // rule combination. The live scheduler stays paused between passes.
    let tick = || -> io::Result<_> {
        let sim = world.mobs.clone();
        let live = world.live.clone();
        let ground = world.ground.clone();
        let liquid = world.liquid.clone();
        world.call(CENTER, move |chunks| {
            let mut random = Some(farming::FastRandom::new(SEED));
            farming::tick(
                sim.get().unwrap(),
                chunks,
                &live,
                ground.get().unwrap(),
                liquid.get(),
                &mut random,
            )?;
            Ok::<_, io::Error>(random.unwrap().state())
        })?
    };
    let mut stream = farming::FastRandom::new(SEED);
    assert_eq!(tick()?, stream.state());
    assert!(events.try_recv().is_err());

    // One precipitation roll, then the high twelve bits select slot zero.
    // With no players in range, the selected lava must consume no draws.
    clock.edit_rules(
        &world,
        0,
        vec![
            (Rule::RandomTickSpeed, Value::Int(1)),
            (Rule::FireSpreadRadiusAroundPlayer, Value::Int(128)),
        ],
        false,
    )?;
    assert_eq!(stream.next_bounded(48), 13);
    assert_eq!(stream.next_long() as u64 >> 52, 0);
    assert_eq!(tick()?, stream.state());
    assert!(events.try_recv().is_err());
    assert_eq!(view.changes()?.count(), 0);

    clock.edit_rules(
        &world,
        0,
        vec![(Rule::FireSpreadRadiusAroundPlayer, Value::Int(-1))],
        false,
    )?;
    // One upward pass with offsets (+1, +1, 0). The first attempt is
    // vetoed, the second is approved with the same pre-event snapshots.
    assert_eq!([(); 3].map(|_| stream.next_bounded(3)), [1, 2, 1]);
    let source = view.chunk(CENTER).unwrap();
    let target = view.chunk(EAST).unwrap();
    for cancelled in [true, false] {
        assert_eq!(tick()?, stream.state());
        let (owned, event) = events.try_recv().unwrap();
        assert!(events.try_recv().is_err());
        assert!(owned && Arc::ptr_eq(&event.owner, &world.live));
        assert!(matches!(event.action, FireAction::Lava));
        assert_eq!(event.source, SOURCE);
        assert_eq!(event.pos, TARGET);
        assert!(Arc::ptr_eq(&event.chunks[&CENTER], &source));
        assert!(Arc::ptr_eq(&event.chunks[&EAST], &target));
        // The regular owner queue flush follows the detached callback.
        world.call(CENTER, |_| ())?;
        if cancelled {
            assert!(Arc::ptr_eq(&view.chunk(EAST).unwrap(), &target));
            assert!(target.block_ticks().unwrap().is_empty());
            assert_eq!(view.changes()?.count(), 0);
        }
    }
    assert_eq!(view.block(SOURCE), Some(lava));
    assert_eq!(view.block([48, 64, 40]), Some(planks));
    let fire = view.block(TARGET).unwrap();
    assert_eq!(*fire.name(), "minecraft:fire");
    assert_eq!(*fire.property("age").unwrap(), "0");
    let changes: Vec<_> = view.changes()?.map(|c| (c.pos, c.state)).collect();
    assert_eq!(changes, [(TARGET, fire)]);
    assert_eq!(view.chunk(EAST).unwrap().block_ticks().unwrap().len(), 1);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
