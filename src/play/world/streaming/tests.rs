use super::*;

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn disjoint_terrain_progresses_while_another_worker_waits_for_anvil() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(Arc::new(RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?));
    let world = Arc::new(world);
    let slow = ChunkPos::new(10, 10);
    let fast = ChunkPos::new(42, 10);
    let blocked = world.files[stripe(slow)].lock().unwrap();
    let old = world.request_terrain(slow, vec![slow], true)?.unwrap();
    let tile = world.stream_worker.lock().unwrap().as_ref().unwrap().tiles[&slow]
        .upgrade()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while tile.try_lock().is_ok() {
        assert!(
            Instant::now() < deadline,
            "first terrain worker did not start"
        );
        thread::sleep(Duration::from_millis(1));
    }

    let independent = world.request_terrain(fast, vec![fast], true)?.unwrap();
    let columns = independent
        .receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap()?;
    assert_eq!(columns.len(), 1);
    assert_eq!(columns[0].pos, fast);
    assert!(old.poll()?.is_none());

    drop(old);
    let replacement = world.request_terrain(slow, vec![slow], true)?.unwrap();
    drop(blocked);
    let first = replacement
        .receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap()?;
    let overlap = world.request_terrain(slow, vec![slow], true)?.unwrap();
    let second = overlap
        .receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap()?;
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert!(Arc::ptr_eq(
        first[0].stamp.tile.as_ref().unwrap(),
        second[0].stamp.tile.as_ref().unwrap(),
    ));
    assert_eq!(
        first[0].payload(&world, false)?,
        second[0].payload(&world, false)?
    );

    world.stop_streaming()?;
    assert!(world.stream_worker.lock().unwrap().is_none());
    executor.shutdown().unwrap();
    Ok(())
}

pub(in crate::play) fn outer_stamp(world: &World, pos: ChunkPos) -> io::Result<Stamp> {
    let tile = world.full_tile(pos, true, None, || false)?.unwrap();
    Ok(Stamp {
        revision: tile.changes().revision(pos),
        tile: Some(tile),
        ..Stamp::default()
    })
}

#[test]
fn delta_window_only_refreshes_a_reader_that_falls_behind() {
    let pos = ChunkPos::new(0, 0);
    let tile = TileChanges::new(pos);
    let old = tile.revision(pos);
    let mut change = Change {
        pos: [0, 64, 0],
        state: BlockState::new("minecraft:stone"),
        revision: 1,
        relight: true,
        fizz: false,
        sign: None,
        banner: None,
        entity_tag: None,
    };
    for _ in 0..DELTA_HISTORY {
        tile.changed(&change);
    }
    let caught_up = tile.revision(pos);
    change.revision += 1;
    tile.changed(&change);
    let chunk = tile.chunk(pos).lock().unwrap();
    assert!(chunk.needs_snapshot(old));
    assert!(!chunk.needs_snapshot(caught_up));
    assert_eq!(chunk.deltas.len(), DELTA_HISTORY);
    assert_eq!(chunk.deltas.back().unwrap().revision, 2);
    let neighbor = tile.revision(ChunkPos::new(1, 0));
    assert_eq!(neighbor.seq, 0);
    assert_eq!(neighbor.light, DELTA_HISTORY as u64 + 1);
}

#[test]
fn prepare_terrain_reuses_complete_anvil_layers_and_published_neighbors() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(Arc::new(crate::registry::terrain_registry(&[])));
    let center = ChunkPos::new(10, 10);
    let dim = world.dimension();
    let mut chunks = grid(center)
        .map(|pos| {
            ChunkData::new_flat(
                pos,
                dim.min_section(),
                dim.sections(),
                &[],
                "minecraft:plains",
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let stored = chunks
        .iter_mut()
        .find(|chunk| chunk.pos() == center)
        .unwrap();
    for y in dim.min_section() - 1..=dim.min_section() + i32::from(dim.sections()) {
        stored
            .set_section_light(y, Some(vec![0x42; 2048]), Some(vec![0xff; 2048]))
            .unwrap();
    }
    let expected = stored_light(stored, dim.sections(), true)
        .unwrap()
        .chunk(stored, world.registry.as_ref().unwrap().as_ref())?;
    world.save.write_group(&chunks.iter().collect::<Vec<_>>())?;

    let prepare = |wanted| {
        world.prepare_terrain(
            &Request {
                center,
                wanted: vec![wanted].into(),
                tile: Arc::default(),
                generate: true,
                light_only: false,
                reply: mpsc::channel().0,
                cancelled: Arc::default(),
            },
            &Arc::default(),
        )
    };
    LIGHT_COMPUTATIONS.set(0);
    let stored = prepare(center)?;
    assert_eq!(stored[0].payload(&world, false)?.as_ref(), expected);
    assert_eq!(LIGHT_COMPUTATIONS.get(), 0);

    let neighbor = ChunkPos::new(center.x + 1, center.z);
    let computed = prepare(neighbor)?;
    assert_eq!(LIGHT_COMPUTATIONS.get(), 1);
    let cached = prepare(neighbor)?;
    assert_eq!(
        cached[0].payload(&world, false)?,
        computed[0].payload(&world, false)?
    );
    assert_eq!(LIGHT_COMPUTATIONS.get(), 1);
    executor.shutdown().unwrap();
    Ok(())
}
