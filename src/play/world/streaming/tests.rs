use super::*;

#[cfg(target_os = "linux")]
#[test]
fn streaming_relights_existing_java_chunks_without_dirtying_terrain() -> io::Result<()> {
    use crate::level::MountedJava;
    use crate::storage::{Compression, write_new_chunks};

    let dir = tempfile::tempdir()?;
    let region = dir.path().join("region");
    std::fs::rename(crate::play::world::tests::java_world(dir.path()), &region)?;
    let center = ChunkPos::new(10, 10);
    let chunks = grid(center)
        .map(|pos| {
            ChunkData::new_flat(
                pos,
                -4,
                24,
                &[(31, BlockState::new("minecraft:stone"))],
                "minecraft:plains",
            )
            .map_err(io::Error::other)
        })
        .collect::<io::Result<Vec<_>>>()?;
    write_new_chunks(&region, center.into(), &chunks, Compression::Gzip, 124)?;
    let region_path = region.join("r.0.0.mca");
    let original = std::fs::read(&region_path)?;
    let (mut world, executor) =
        World::open_java(MountedJava::primary(dir.path())?, &Default::default())?;
    world.registry = Some(Arc::new(crate::registry::terrain_registry(&[
        "minecraft:stone",
    ])));
    let tile = world.full_tile(center, true, None, || false)?.unwrap();
    let (job, reply) = Job::test_channel(center, vec![center]);
    let request = Request {
        center,
        wanted: job.wanted.clone(),
        tile: Arc::default(),
        generate: true,
        light_only: false,
        compression: None,
        reply,
        cancelled: job.cancelled.clone(),
    };
    let cache = Mutex::default();
    let stopped = Arc::default();
    LIGHT_COMPUTATIONS.set(0);
    let first = world.prepare_terrain(&request, &stopped, &cache)?;
    let cached = world.prepare_terrain(&request, &stopped, &cache)?;
    assert_eq!(LIGHT_COMPUTATIONS.get(), 1);
    assert_eq!(
        first[0].payload(&world, false)?,
        cached[0].payload(&world, false)?
    );
    assert!(!tile.visible[&center].read().unwrap().is_lit());
    drop(tile);
    assert!(!world.dirty.has_pending());
    world.save_chunks_incremental()?;
    assert_eq!(std::fs::read(region_path)?, original);
    executor.shutdown().unwrap();
    Ok(())
}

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

pub(in crate::play) fn test_column(world: &World, pos: ChunkPos) -> io::Result<Column> {
    Ok(Column {
        pos,
        payload: ColumnPayload::Encoded(Arc::default()),
        stamp: outer_stamp(world, pos)?,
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

    let cache = Mutex::default();
    let prepare = |wanted| {
        world.prepare_terrain(
            &Request {
                center,
                wanted: vec![wanted].into(),
                tile: Arc::default(),
                generate: true,
                light_only: false,
                compression: Some(256),
                reply: mpsc::channel().0,
                cancelled: Arc::default(),
            },
            &Arc::default(),
            &cache,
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

#[test]
fn fresh_tile_saves_complete_light_and_reloads_without_recomputing() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(crate::registry::terrain_registry(&["minecraft:stone"]));
    let center = ChunkPos::new(10, 10);
    let wanted: Arc<[_]> = grid(center)
        .filter(|p| p.x.abs_diff(center.x) <= 1 && p.z.abs_diff(center.z) <= 1)
        .collect();
    let request = Request {
        center,
        wanted,
        tile: Arc::default(),
        generate: true,
        light_only: false,
        compression: Some(256),
        reply: mpsc::channel().0,
        cancelled: Arc::default(),
    };
    let stopped = Arc::default();
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    let dim = world.dimension();
    let originals = grid(center)
        .map(|pos| {
            ChunkData::new_flat(
                pos,
                dim.min_section(),
                dim.sections(),
                &[(31, BlockState::new("minecraft:stone"))],
                "minecraft:plains",
            )
            .map_err(io::Error::other)
        })
        .collect::<io::Result<Vec<_>>>()?;
    // Save the unlit tile first. The interior's light must reach disk
    // through the ordinary dirty-chunk checkpoint.
    world
        .save
        .write_group(&originals.iter().collect::<Vec<_>>())?;
    let tile = world.full_tile(center, true, None, || false)?.unwrap();
    let cache = Mutex::default();
    LIGHT_COMPUTATIONS.set(0);
    let first = world.prepare_terrain(&request, &stopped, &cache)?;
    assert_eq!(LIGHT_COMPUTATIONS.get(), 1);
    let cached = world.prepare_terrain(&request, &stopped, &cache)?;
    assert_eq!(LIGHT_COMPUTATIONS.get(), 1);
    assert_eq!(first.len(), request.wanted.len());
    let mut expected = Vec::new();
    for (first, cached) in first.iter().zip(&cached) {
        let chunk = tile.visible[&first.pos].read().unwrap();
        assert!(chunk.is_lit());
        assert_eq!(chunk.block_revision(), 0);
        let golden = stored_light(&chunk, dim.sections(), dim.skylight())
            .unwrap()
            .chunk(&chunk, registry.as_ref())?;
        let (ColumnPayload::Encoded(first), ColumnPayload::Encoded(cached)) =
            (&first.payload, &cached.payload)
        else {
            panic!("expected encoded chunk packets");
        };
        assert!(Arc::ptr_eq(first, cached));
        assert_eq!(first.payload, golden);
        let mut outgoing = Connection::new(io::Cursor::new(Vec::new()));
        outgoing.set_compression(256);
        outgoing.send_prepared(first.frame.as_ref().unwrap())?;
        let mut incoming = Connection::new(io::Cursor::new(outgoing.into_inner().into_inner()));
        incoming.set_compression(256);
        let frame = incoming.receive()?;
        assert_eq!(frame.id, 46);
        assert_eq!(frame.payload, golden);
        expected.push(golden);
    }
    world.save_chunks()?;
    drop(cached);
    drop(first);
    drop(tile);
    executor.shutdown().unwrap();
    drop(world);

    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry);
    LIGHT_COMPUTATIONS.set(0);
    let warm = world.prepare_terrain(&request, &stopped, &Mutex::default())?;
    assert_eq!(LIGHT_COMPUTATIONS.get(), 0);
    assert_eq!(warm.len(), expected.len());
    for (column, expected) in warm.iter().zip(expected) {
        assert!(world.resident_column(column.pos).unwrap().is_lit());
        assert_eq!(column.payload(&world, false)?.as_ref(), expected);
    }
    executor.shutdown().unwrap();
    Ok(())
}
