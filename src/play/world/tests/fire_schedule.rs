use super::*;
use crate::gamerules::SavedRules;
use crate::nbt::Tag;
use crate::player_data::Item;
use crate::registry::VANILLA_SNAPSHOT;
use crate::tick::Action;

fn open(
    dir: &TestDir,
    registry: Arc<RegistrySnapshot>,
    roster: &Roster,
    settings: &PlaySettings,
) -> io::Result<(World, Executor, View)> {
    let (mut world, executor) = World::open(&dir.0, TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.events = settings.block_events.clone();
    world.install_ground(
        &dir.0,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(&dir.0, &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    world.install_mobs(&dir.0, registry, roster.entities(), settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    Ok((world, executor, view))
}

fn pause(world: &World) -> io::Result<()> {
    let control = world.live.control(CENTER).unwrap();
    control.post(Action::Pause).unwrap();
    // Let any in-progress pass finish and the next apply the pause.
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_tick_survives_restart_and_stale_successor_drains() -> io::Result<()> {
    const POS: [i32; 3] = [40, 64, 40];
    const BELOW: [i32; 3] = [40, 63, 40];
    let fire = BlockState::new("minecraft:fire")
        .with_property("age", "15")
        .with_property("east", "false")
        .with_property("north", "false")
        .with_property("south", "false")
        .with_property("up", "false")
        .with_property("west", "false");
    let stone = BlockState::new("minecraft:stone");
    let air = BlockState::new("minecraft:air");
    let dir = TestDir::new();
    {
        let _save = Save::open(&dir.0)?;
        let mut rules = SavedRules::open_disposable(&dir.0)?;
        rules.values.random_tick_speed = 0;
        // The view keeps the chunks active without a player in the roster.
        rules.values.fire_spread_radius_around_player = -1;
        rules.save()?;
    }

    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let roster = Roster::default();
    let open_world = || -> io::Result<_> {
        let (world, executor, view) =
            open(&dir, registry.clone(), &roster, &PlaySettings::default())?;
        let rules = world.time.as_ref().unwrap().rules();
        assert_eq!(rules.random_tick_speed, 0);
        assert_eq!(rules.fire_spread_radius_around_player, -1);
        Ok((world, executor, view))
    };
    let queued = |chunk: &ChunkData| {
        let [Tag::Compound(tick)] = chunk.block_ticks().unwrap() else {
            panic!("expected a single fire tick");
        };
        assert_eq!(tick.get("i"), Some(&Tag::String("minecraft:fire".into())));
        let [x, y, z] = POS;
        for (key, value) in [("x", x), ("y", y), ("z", z), ("p", 0)] {
            assert_eq!(tick.get(key), Some(&Tag::Int(value)));
        }
        let Some(&Tag::Int(delay)) = tick.get("t") else {
            panic!("missing fire tick delay");
        };
        assert!((30..=39).contains(&delay));
        delay
    };
    let disk = || RegionFile::open(&dir.0, REGION)?.read_chunk(CENTER);
    let delay = {
        let (world, executor, view) = open_world()?;
        pause(&world)?;
        assert!(world.set_block(&view, BELOW, stone.clone())?);
        assert!(world.set_block(&view, POS, fire.clone().with_property("age", "14"))?);
        let delay = queued(&view.chunk(CENTER).unwrap());
        // Updating the age of the same fire must retain its placement tick.
        assert!(world.set_block(&view, POS, fire.clone())?);
        assert_eq!(queued(&view.chunk(CENTER).unwrap()), delay);
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks()?;
        delay
    };
    let [x, y, z] = POS;
    let saved = disk()?.unwrap();
    assert_eq!(saved.block(x, y, z), Some(&fire));
    assert_eq!(queued(&saved), delay);

    {
        let (world, executor, view) = open_world()?;
        // Age 15 on stone with no fuel must fade on the stored tick.
        // Each blocking callback crosses at least one active owner pass.
        for _ in 0..delay {
            world.call(CENTER, |_| ())?;
        }
        assert_eq!(view.block(POS), Some(air.clone()));
        // Fire requests its next tick before checking survival. That stale
        // successor must drain silently without scheduling another tick.
        for _ in 0..39 {
            world.call(CENTER, |_| ())?;
        }
        assert!(
            view.chunk(CENTER)
                .unwrap()
                .block_ticks()
                .unwrap()
                .is_empty()
        );
        assert_eq!(view.block(BELOW), Some(stone));
        let changes: Vec<_> = view
            .changes()?
            .map(|change| (change.pos, change.state))
            .collect();
        assert_eq!(changes, [(POS, air.clone())]);
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks()?;
    }
    let saved = disk()?.unwrap();
    assert_eq!(saved.block(x, y, z), Some(&air));
    assert!(saved.block_ticks().unwrap().is_empty());
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn player_ignition_precedes_placement_and_both_can_veto_across_chunks() -> io::Result<()> {
    const CLICKED: [i32; 3] = [47, 64, 40];
    const TARGET: [i32; 3] = [48, 64, 40];
    const EAST: ChunkPos = ChunkPos::new(3, 2);
    const UUID: [u8; 16] = [17; 16];
    #[expect(
        clippy::large_enum_variant,
        reason = "Keep the test event in its original shape for trace assertions"
    )]
    enum Hook {
        Ignite(FireEvent),
        Place(Box<BlockEvent>),
    }

    let (ignite, hooks) = mpsc::channel();
    let place = ignite.clone();
    let veto_ignite = AtomicBool::new(true);
    let veto_place = AtomicBool::new(true);
    let settings = PlaySettings {
        fire_events: Some(Arc::new(move |event| {
            let owned = event.owner.owns(CENTER) && event.owner.owns(EAST);
            ignite.send((owned, Hook::Ignite(event))).unwrap();
            if veto_ignite.swap(false, Ordering::Relaxed) {
                FireReply::Cancel
            } else {
                FireReply::Allow
            }
        })),
        block_events: Some(Arc::new(move |event| {
            let owned = event.owner.owns(EAST);
            place.send((owned, Hook::Place(Box::new(event)))).unwrap();
            !veto_place.swap(false, Ordering::Relaxed)
        })),
        ..Default::default()
    };
    let dir = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let roster = Roster::default();
    let (world, executor, view) = open(&dir, registry, &roster, &settings)?;
    let actor = roster
        .reserve(
            &world,
            &Profile {
                name: "Ember".into(),
                id: UUID,
                properties: Vec::new(),
            },
        )?
        .unwrap();
    actor.move_to(CENTER)?;
    pause(&world)?;
    let stone = BlockState::new("minecraft:stone");
    assert!(world.set_block(&view, CLICKED, stone.clone())?);
    assert_eq!(view.changes()?.count(), 1);
    let source = view.chunk(CENTER).unwrap();
    let target = view.chunk(EAST).unwrap();
    let path = dir.0.join(REGION.name());
    let original = fs::read(&path)?;
    let flint = BlockPlacement {
        door: None,
        against: CLICKED,
        hand: 0,
        item: Item::new("flint_and_steel", 1)?,
    };
    let charge = BlockPlacement {
        door: None,
        against: CLICKED,
        hand: 1,
        item: Item::new("fire_charge", 1)?,
    };
    let air = BlockState::new("minecraft:air");
    // A stale click must not even reach the ignition hook.
    assert!(matches!(
        world.ignite(&view, air.clone(), &actor, 5, flint.clone())?,
        Ignition::Denied
    ));
    assert!(hooks.try_recv().is_err());

    // Veto the first ignition, then the first placement that reaches its
    // hook. Only the third use may publish and schedule the fire.
    for (attempt, placement) in [&flint, &charge, &flint].into_iter().enumerate() {
        let result = world.ignite(&view, stone.clone(), &actor, 5, placement.clone())?;
        let (true, Hook::Ignite(event)) = hooks.try_recv().unwrap() else {
            panic!("expected ignition first on the owner of both chunks");
        };
        assert!(Arc::ptr_eq(&event.owner, &world.live));
        assert_eq!(event.source, CLICKED);
        assert_eq!(event.pos, TARGET);
        assert!(Arc::ptr_eq(&event.chunks[&CENTER], &source));
        assert!(Arc::ptr_eq(&event.chunks[&EAST], &target));
        let FireAction::Player { uuid, charge } = event.action else {
            panic!("expected player ignition");
        };
        assert_eq!(uuid, UUID);
        assert_eq!(charge, placement.item.id == "minecraft:fire_charge");
        if attempt > 0 {
            let (true, Hook::Place(event)) = hooks.try_recv().unwrap() else {
                panic!("expected placement second on the target owner");
            };
            assert!(Arc::ptr_eq(&event.owner, &world.live));
            assert!(Arc::ptr_eq(&event.chunk, &target));
            assert_eq!(event.player, "Ember");
            assert_eq!(event.uuid, UUID);
            assert_eq!(event.pos, TARGET);
            assert_eq!(event.old, air);
            assert_eq!(*event.new.name(), "minecraft:fire");
            let place = event.place.unwrap();
            assert_eq!(place.against, CLICKED);
            assert_eq!(place.hand, placement.hand);
            assert_eq!(place.item, placement.item);
        }
        assert!(hooks.try_recv().is_err());
        if attempt == 2 {
            let Ignition::Lit { pos, pitch } = result else {
                panic!("approved ignition did not light the target");
            };
            assert_eq!(pos, TARGET);
            assert!((0.8..=1.2).contains(&pitch));
            break;
        }
        assert!(matches!(
            (attempt, result),
            (0, Ignition::Cancelled) | (1, Ignition::Reverted)
        ));
        assert!(Arc::ptr_eq(&view.chunk(EAST).unwrap(), &target));
        assert_eq!(view.changes()?.count(), 0);
        assert_eq!(fs::read(&path)?, original);
    }
    let fire = view.block(TARGET).unwrap();
    assert_eq!(*fire.name(), "minecraft:fire");
    assert_eq!(*fire.property("age").unwrap(), "0");
    assert_eq!(view.block(CLICKED), Some(stone));
    let changes: Vec<_> = view.changes()?.map(|c| (c.pos, c.state)).collect();
    assert_eq!(changes, [(TARGET, fire.clone())]);
    assert_eq!(view.chunk(EAST).unwrap().block_ticks().unwrap().len(), 1);
    let saved = RegionFile::open(&dir.0, REGION)?.read_chunk(EAST)?.unwrap();
    let [x, y, z] = TARGET;
    assert_eq!(saved.block(x, y, z), Some(&fire));
    drop(actor);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn portal_ignition_veto_preserves_fire_then_side_click_commits_both_chunks_in_order()
-> io::Result<()> {
    use crate::play::PortalCreateReason;
    const EAST: ChunkPos = ChunkPos::new(3, 2);
    const UUID: [u8; 16] = [29; 16];
    let dir = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let roster = Roster::default();
    let (mut world, executor, view) = open(&dir, registry, &roster, &PlaySettings::default())?;
    let actor = roster
        .reserve(
            &world,
            &Profile {
                name: "Igniter".into(),
                id: UUID,
                properties: Vec::new(),
            },
        )?
        .unwrap();
    actor.move_to(CENTER)?;
    pause(&world)?;
    let obsidian = BlockState::new("minecraft:obsidian");
    let ring = [
        [48, 63, 40],
        [47, 63, 40],
        [49, 64, 40],
        [46, 64, 40],
        [49, 65, 40],
        [46, 65, 40],
        [49, 66, 40],
        [46, 66, 40],
        [48, 67, 40],
        [47, 67, 40],
    ];
    for p in ring {
        assert!(world.set_block(&view, p, obsidian.clone())?);
    }
    // The observer faces the second ignition cell. Neither the temporary
    // fire nor the known-shape portal writes should pulse it.
    let observer = BlockState::new("minecraft:observer")
        .with_property("facing", "north")
        .with_property("powered", "false");
    assert!(world.set_block(&view, [48, 65, 41], observer)?);
    view.changes()?.for_each(drop);
    let (send, recv) = mpsc::channel();
    let veto = AtomicBool::new(true);
    world.portal_create_events = Some(Arc::new(move |event| {
        let approved = (!veto.swap(false, Ordering::Relaxed)).then(|| event.blocks.clone());
        send.send((event.owner.owns(CENTER) && event.owner.owns(EAST), event))
            .unwrap();
        approved
    }));
    let interior = [
        [47, 64, 40],
        [48, 64, 40],
        [47, 65, 40],
        [48, 65, 40],
        [47, 66, 40],
        [48, 66, 40],
    ];
    let portal = BlockState::new("minecraft:nether_portal").with_property("axis", "x");
    for (against, face, tool, pos) in [
        ([47, 63, 40], 1, "flint_and_steel", [47, 64, 40]),
        ([49, 65, 40], 4, "fire_charge", [48, 65, 40]),
    ] {
        let place = BlockPlacement {
            against,
            hand: 0,
            door: None,
            item: Item::new(tool, 1)?,
        };
        if face == 4 {
            // A busy column on the far side of the seam defers the whole use.
            let lease = world.call(CENTER, |chunks| {
                chunks.get_mut(&CENTER).unwrap().begin_write()
            })?;
            assert_eq!(
                world.ignite(&view, obsidian.clone(), &actor, face, place.clone())?,
                Ignition::Denied
            );
            assert!(recv.try_recv().is_err());
            drop(lease);
        }
        assert!(
            matches!(world.ignite(&view,obsidian.clone(),&actor,face,place)?,Ignition::Lit{pos:at,..} if at==pos)
        );
        let (owned, event) = recv.try_recv().unwrap();
        assert!(owned);
        assert_eq!(event.reason, PortalCreateReason::Fire);
        assert_eq!(event.player, Some(UUID));
        assert_eq!(event.dimension, crate::level::BuiltinDimension::Overworld);
        let [x, y, z] = pos;
        assert!(
            *event.chunks[&ChunkPos::new(x >> 4, z >> 4)]
                .block(x, y, z)
                .unwrap()
                .name()
                == "minecraft:fire"
        );
        assert_eq!(
            event.blocks,
            ring.into_iter()
                .map(|p| (p, obsidian.clone()))
                .chain(interior.into_iter().map(|p| (p, portal.clone())))
                .collect::<Vec<_>>()
        );
        let changes: Vec<_> = view.changes()?.map(|c| (c.pos, c.state)).collect();
        if face == 1 {
            let fire = view.block(pos).unwrap();
            assert_eq!(*fire.name(), "minecraft:fire");
            assert_eq!(changes, [(pos, fire)]);
        } else {
            assert_eq!(changes, interior.map(|p| (p, portal.clone())));
        }
    }
    let mut disk = RegionFile::open(&dir.0, REGION)?;
    for key in [CENTER, EAST] {
        let snapshot = view.chunk(key).unwrap();
        let [Tag::Compound(tick)] = snapshot.block_ticks().unwrap() else {
            panic!("expected only the deferred fire tick");
        };
        assert_eq!(tick.get("i"), Some(&Tag::String("minecraft:fire".into())));
        let saved = disk.read_chunk(key)?.unwrap();
        for [x, y, z] in interior.into_iter().filter(|p| p[0] >> 4 == key.x) {
            assert_eq!(snapshot.block(x, y, z), Some(&portal));
            assert_eq!(saved.block(x, y, z), Some(&portal));
        }
    }
    drop(actor);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
