use super::*;
use std::{
    collections::HashSet,
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn pipeline_retains_intersecting_jobs_and_delivers_each_outer_column_once() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), crate::tick::TickRate::default())?;
    world.registry = Some(Arc::new(RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?));
    let world = Arc::new(world);
    let mut stream = Stream::default();
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let (old, _) = world.watch(ChunkPos::new(10, 10))?;
    let radius = 6;
    stream.relocate(&mut conn, &old, radius)?;
    assert_eq!(stream.poll(&world, 0, -1., true)?, 0);
    assert_eq!(stream.jobs.len(), MAX_IN_FLIGHT_JOBS);
    let initial: HashSet<_> = stream.jobs.iter().map(|job| job.center).collect();
    assert_eq!(initial.len(), MAX_IN_FLIGHT_JOBS);
    assert_eq!(
        stream.jobs[0].center,
        old.load_bounds(radius).tile(stream.waiting[0])
    );

    let center = ChunkPos::new(16, 10);
    let (view, _) = world.watch(center)?;
    stream.relocate(&mut conn, &view, radius)?;
    let load = view.load_bounds(radius);
    let retained: HashSet<_> = stream.jobs.iter().map(|job| job.center).collect();
    assert!(!retained.is_empty());
    assert!(retained.len() < initial.len());
    assert_eq!(
        retained,
        initial.into_iter().filter(|p| load.covers(*p)).collect()
    );

    let expected: HashSet<_> = stream.waiting.iter().copied().collect();
    let mut delivered = HashSet::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    for tick in 1.. {
        assert!(
            Instant::now() < deadline,
            "received {} of {}",
            delivered.len(),
            expected.len()
        );
        let count = stream.poll(&world, tick, -1., true)?;
        assert!(count <= 9);
        for _ in 0..count {
            let (_, column) = stream.ready.pop_front().unwrap();
            assert!(delivered.insert(column.pos), "duplicate {:?}", column.pos);
            stream.sent.insert(column.pos, column.stamp);
        }
        if delivered == expected {
            break;
        }
        if count != 0 {
            stream.quota -= count as f32;
            stream.sent_batch();
            stream.acknowledged(9.);
        }
        thread::sleep(Duration::from_millis(2));
    }
    stream.reset(&mut conn, None)?;
    assert!(stream.jobs.is_empty());
    world.stop_streaming()?;
    executor.shutdown().unwrap();
    Ok(())
}
