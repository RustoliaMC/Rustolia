use super::*;
use crate::level::BuiltinDimension::{Nether, Overworld};
use crate::portal::Search;
use crate::ticket::{FULL_CHUNK_LEVEL, MAX_TICKET_LEVEL};

#[test]
fn portal_search_pins_empty_columns_and_captures_stable_owner_blocks() -> io::Result<()> {
    let directory = TestDir::new();
    let (world, executor) = World::open(&directory.0, TickRate::default())?;
    let search = Search::new(
        Nether,
        Overworld,
        [5., 64., 5.],
        world.border_at(0),
        29_999_984,
    );
    let mut first = world.portal_snapshot(&search)?;
    assert_eq!(world.live.ticket_level(CENTER), MAX_TICKET_LEVEL);
    assert_eq!(first.find(&search), Ok(None));
    assert!(first.chunk(ChunkPos::new(-1, -1)).is_none());
    assert!(first.chunk(CENTER).is_some());
    first.release_data();
    assert!(first.chunk(CENTER).is_none());
    assert_eq!(world.live.ticket_level(CENTER), MAX_TICKET_LEVEL);
    let ready = world.portal_creation_snapshot(&search)?;
    drop(first);
    assert_eq!(world.live.ticket_level(CENTER), FULL_CHUNK_LEVEL);
    assert!(ready.chunk(ChunkPos::new(-1, -1)).is_some());
    assert!(ready.chunk(ChunkPos::new(-2, -2)).is_none());
    let fresh = ChunkPos::new(-1, -1);
    let reload = || -> io::Result<_> {
        let batch = world
            .save
            .load_window(ChunkPos::new(1, 1), None, Some(&ready))?;
        Ok(batch
            .into_iter()
            .find(|entry| entry.data.pos() == fresh)
            .unwrap()
            .data)
    };
    let cached = reload()?;
    assert!(Arc::ptr_eq(&cached, &ready.data[&fresh]));
    let mut newer = (*cached).clone();
    let stone = BlockState::new("minecraft:stone");
    newer.set_block(-1, 64, -1, stone.clone()).unwrap();
    world.save.write(&newer)?;
    assert_eq!(reload()?.block(-1, 64, -1), Some(&stone));
    let (view, _) = world.watch(CENTER)?;
    let portal = BlockState::new("minecraft:nether_portal").with_property("axis", "x");
    assert!(world.set_block(&view, search.target, portal.clone())?);
    let found = world.portal_snapshot(&search)?;
    assert!(matches!(found.find(&search), Ok(Some(_))));
    assert_eq!(ready.find(&search), Ok(None));
    assert!(world.set_block(&view, search.target, BlockState::new("minecraft:air"))?);
    assert_eq!(found.block(search.target), Some(portal));
    assert_eq!(world.portal_snapshot(&search)?.find(&search), Ok(None));
    drop((found, ready, view));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry and fluids snapshots"]
fn portal_destination_checks_stale_blocks_and_veto_before_grouped_save() -> io::Result<()> {
    use crate::fluids::{Fluids, VANILLA_FLUIDS};
    use crate::portal::Axis;
    use crate::registry::VANILLA_SNAPSHOT;
    let directory = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let flows = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    let (mut world, executor) = World::open(&directory.0, TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        &directory.0,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(&directory.0, &registry, &world, None)?);
    world.install_fluids(flows.clone());
    let roster = Roster::default();
    world.install_mobs(
        &directory.0,
        registry.clone(),
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let calls = Arc::new(AtomicUsize::new(0));
    let invoke = calls.clone();
    world.portal_create_events =
        Some(Arc::new(move |event| {
            assert_eq!(event.reason, PortalCreateReason::NetherPair);
            assert_eq!(event.dimension, Overworld);
            assert_eq!(event.player, None);
            assert_eq!(event.blocks.len(), 20);
            assert!(event.blocks.iter().all(|([x, _, z], _)| {
                event.chunks.contains_key(&ChunkPos::new(x >> 4, z >> 4))
            }));
            assert!(event.chunks.keys().all(|&key| event.owner.owns(key)));
            assert!(
                event.blocks[14..]
                    .iter()
                    .all(|(_, state)| *state.name() == "minecraft:nether_portal")
            );
            (invoke.fetch_add(1, Ordering::Relaxed) > 0).then_some(event.blocks)
        }));
    let (view, _) = world.watch(CENTER)?;
    let search = Search::new(
        Nether,
        Overworld,
        [47. / 8., 64., 5.],
        world.border_at(0),
        29_999_984,
    );
    let ready = world.portal_creation_snapshot(&search)?;
    let plan = search
        .create(Axis::X, 16, &registry, &flows, |key| ready.chunk(key))
        .unwrap()
        .unwrap();
    let pos = plan.frame.min;
    assert_eq!(pos, [47, 64, 40]);
    let before = ready.block(pos).unwrap();
    assert!(world.set_block(&view, pos, BlockState::new("minecraft:stone"))?);
    assert!(!world.publish_portal(&ready, &plan)?);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(world.set_block(&view, pos, before)?);
    assert!(!world.publish_portal(&ready, &plan)?);
    assert_eq!(world.portal_snapshot(&search)?.find(&search), Ok(None));
    assert!(world.publish_portal(&ready, &plan)?);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        world.portal_snapshot(&search)?.find(&search),
        Ok(Some(plan.frame))
    );
    drop((ready, view));
    executor.shutdown().unwrap();
    drop(world);
    let (world, executor) = World::open(&directory.0, TickRate::default())?;
    assert_eq!(
        world.portal_snapshot(&search)?.find(&search),
        Ok(Some(plan.frame))
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn destination_portal_publishes_listener_additions_removals_and_state_edits() -> io::Result<()> {
    use crate::play::world::farming::dispense::tests::world;

    let dir = tempfile::tempdir()?;
    let (mut world, executor, _, _) = world(dir.path(), PlaySettings::default())?;
    let anchor = [40, 69, 40];
    let removed = [41, 69, 40];
    let added = [42, 69, 40];
    let search = Search::new(
        Nether,
        Overworld,
        [5., 69., 5.],
        world.border_at(0),
        29_999_984,
    );
    world.portal_create_events = Some(Arc::new(move |mut event| {
        assert_eq!(event.reason, PortalCreateReason::NetherPair);
        assert_eq!(event.blocks[1].0, removed);
        event.blocks.remove(1);
        event.blocks[0].1 = BlockState::new("minecraft:dirt");
        event
            .blocks
            .insert(0, (added, BlockState::new("minecraft:stone")));
        event
            .blocks
            .push((added, BlockState::new("minecraft:obsidian")));
        Some(event.blocks)
    }));
    let (view, _) = world.watch(CENTER)?;
    let ready = world.portal_creation_snapshot(&search)?;
    let before = ready.block(removed);
    let edits = [anchor, removed].map(|pos| crate::portal::Edit {
        pos,
        state: BlockState::new("minecraft:obsidian"),
        flags: 3,
    });
    assert!(world.publish_destination(&ready, anchor, &edits)?);
    assert_eq!(view.block(anchor), Some(BlockState::new("minecraft:dirt")));
    assert_eq!(view.block(removed), before);
    assert_eq!(
        view.block(added),
        Some(BlockState::new("minecraft:obsidian"))
    );
    drop((ready, view));
    executor.shutdown().unwrap();
    Ok(())
}
