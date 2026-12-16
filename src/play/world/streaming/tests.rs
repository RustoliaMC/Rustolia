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
