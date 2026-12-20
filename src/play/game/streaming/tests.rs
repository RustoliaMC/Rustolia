use super::*;

#[test]
fn join_batches_start_at_center_and_cover_the_core_once() {
    let center = ChunkPos::new(-12, 8);
    let chunks = world::grid(center)
        .map(|pos| Arc::new(crate::storage::flat_chunk(pos)))
        .collect::<Vec<_>>();
    let (inner, outer) = join_batches(center, &chunks);
    assert_eq!((inner.len(), outer.len()), (9, 16));
    assert_eq!(inner[0].pos(), center);
    assert!(inner.iter().all(|c| distance(center, c.pos()).0 <= 1));
    assert!(outer.iter().all(|c| distance(center, c.pos()).0 == 2));
    let keys = inner
        .iter()
        .chain(&outer)
        .map(|c| distance(center, c.pos()))
        .collect::<Vec<_>>();
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(join_batches(center, &inner[..1]).1.is_empty());
}

#[test]
fn configuration_prewarm_skips_spectators_and_releases_unclaimed_views() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    let properties = crate::properties::ServerProperties::from_bytes(
        b"online-mode=false\nview-distance=3\nsimulation-distance=2",
    )?;
    world.configure_distances(Some(&properties))?;
    let world = Arc::new(world);
    world.bind_simulation();
    let settings = PlaySettings::default();
    let roster = Roster::default();
    let profile = Profile {
        name: "Prewarm".into(),
        id: [1; 16],
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let mut pose = world.spawn();
    pose.pos = [-16.5, 70., 32.];
    let mut data =
        crate::player_data::PlayerData::new_creative(&profile.name, profile.id, pose.into())?;
    data.set_abilities(PlayerAbilities::new(GameMode::Spectator))?;
    assert!(Prewarm::start(&world, &settings, &slot, Some(&data)).is_none());
    data.set_abilities(PlayerAbilities::new(GameMode::Survival))?;
    let warm = Prewarm::start(&world, &settings, &slot, Some(&data)).unwrap();
    assert_eq!(warm.center, ChunkPos::new(-2, 2));
    let budget = Arc::downgrade(&warm.budget);
    let deadline = Instant::now() + Duration::from_secs(10);
    while world.loaded_tiles_epoch() == 0 {
        assert!(
            Instant::now() < deadline,
            "prewarm did not start staged loading"
        );
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(world.diagnostics().active_windows, 1);
    drop(warm);
    while budget.strong_count() != 0 {
        assert!(
            Instant::now() < deadline,
            "cancelled prewarm retained its budget"
        );
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(world.diagnostics().active_windows, 0);
    drop(slot);
    world.stop_simulation()?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn prewarming_collects_ready_columns_without_spending_join_credit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let world = Arc::new(world);
    let center = ChunkPos::new(0, 0);
    let (view, _) = world.watch(center)?;
    let mut stream = Stream::joining(256);
    stream.location = Some((center, 8, view.load_bounds(8)));
    stream.sent_batch();
    stream.sent_batch();
    let tile = ChunkPos::new(4, 4);
    let wanted = (3..=5).map(|x| ChunkPos::new(x, 4)).collect::<Vec<_>>();
    let (job, reply) = Job::test_channel(tile, wanted.clone());
    stream.waiting.extend(&wanted);
    stream.jobs.push(job);
    reply
        .send(Ok(wanted
            .iter()
            .map(|&p| world::streaming::test_column(&world, p))
            .collect::<io::Result<_>>()?))
        .unwrap();
    stream.prewarm_pipeline(&world, false)?;
    assert!(stream.waiting.is_empty() && stream.jobs.is_empty() && stream.sent.is_empty());
    assert_eq!(stream.ready.len(), 3);
    assert_eq!((stream.pending, stream.limit, stream.quota), (2, 2, 24.));
    assert_eq!(stream.next_batch_count(75.), 0);
    stream.acknowledged(24.);
    assert_eq!(stream.next_batch_count(0.), 0);
    assert_eq!(stream.next_batch_count(75.), 3);
    drop((stream, view));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn mounted_pipeline_finds_ready_tiles_beyond_first_96_columns() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let world = Arc::new(world);
    let center = ChunkPos::new(0, 0);
    let (view, _) = world.watch(center)?;
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut stream = Stream::default();
    let radius = 16;
    let load = view.load_bounds(radius);
    stream.relocate(&mut conn, &view, radius)?;
    let original = stream.waiting.clone();
    assert_eq!(stream.poll(&world, 0, -1., false)?, 0);
    assert!(stream.jobs.is_empty());
    assert_eq!(stream.waiting, original);

    let mut visited: HashSet<_> = original.iter().take(96).map(|&p| load.tile(p)).collect();
    let tiles: Vec<_> = original
        .iter()
        .skip(96)
        .map(|&p| load.tile(p))
        .filter(|&tile| visited.insert(tile))
        .take(2)
        .collect();
    let _far = world::streaming::outer_stamp(&world, tiles[1])?;
    let _near = world::streaming::outer_stamp(&world, tiles[0])?;
    stream.last_tile_probe = Instant::now().checked_sub(TILE_PROBE_INTERVAL);
    assert_eq!(stream.poll(&world, 0, -1., false)?, 0);
    assert_eq!(
        stream.jobs.iter().map(|job| job.center).collect::<Vec<_>>(),
        tiles
    );
    assert_eq!(stream.waiting, original);
    drop(stream);
    world.stop_streaming()?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn stepping_keeps_unchanged_trailing_core_columns_out_of_queue() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let center = ChunkPos::new(0, 0);
    let (old, _) = world.watch(center)?;
    let next = ChunkPos::new(1, 0);
    let (view, _) = world.watch_from(next, Some(&old))?;
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut stream = Stream::default();
    let radius = 16;
    stream.relocate(&mut conn, &old, radius)?;
    let trailing: Vec<_> = world::grid(center)
        .filter(|&p| !world::visible(next, p))
        .collect();
    for &pos in &trailing {
        let revision = old.chunk(pos).unwrap().block_revision();
        assert!(stream.retain_core_column(
            next,
            pos,
            radius,
            Stamp::retained_core(&old, pos, revision)
        ));
    }
    stream.relocate(&mut conn, &view, radius)?;
    stream.collect_changes(&world, 1);
    for &pos in &trailing {
        assert!(stream.contains(pos));
        assert!(!stream.waiting.contains(&pos));
    }
    let pos = trailing[0];
    world.edit(
        &old,
        [pos.x * 16, 65, pos.z * 16],
        Some(BlockState::new("minecraft:stone")),
    )?;
    stream.collect_changes(&world, 2);
    assert!(stream.waiting.contains(&pos));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn relocation_cancels_far_jobs_when_near_tiles_are_waiting() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (view, _) = world.watch(ChunkPos::new(1, 0))?;
    let radius = 24;
    let load = view.load_bounds(radius);
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut stream = Stream::default();
    let (jobs, replies): (Vec<_>, Vec<_>) = (-25..=-5)
        .flat_map(|x| (-20..=20).map(move |z| ChunkPos::new(x, z)))
        .filter(|&pos| load.tile(pos) == pos && visible(view.anchor(), pos, radius))
        .take(MAX_IN_FLIGHT_JOBS)
        .map(|pos| Job::test_channel(pos, vec![pos]))
        .unzip();
    assert_eq!(jobs.len(), MAX_IN_FLIGHT_JOBS);
    stream.jobs = jobs;
    stream.relocate(&mut conn, &view, radius)?;
    assert_eq!(stream.jobs.len(), MAX_IN_FLIGHT_JOBS / 2);
    assert!(stream.jobs.is_sorted_by_key(|job| {
        let (ring, squared, _) = distance(view.anchor(), job.wanted[0]);
        (ring, squared)
    }));
    assert_eq!(
        replies
            .into_iter()
            .filter(|reply| reply.send(Ok(Vec::new())).is_err())
            .count(),
        MAX_IN_FLIGHT_JOBS / 2
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn relocation_keeps_ready_columns_out_of_the_priority_queue() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (old, _) = world.watch(ChunkPos::new(0, 0))?;
    let center = ChunkPos::new(1, 0);
    let (view, _) = world.watch_from(center, Some(&old))?;
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut stream = Stream::default();
    let radius = 16;
    stream.relocate(&mut conn, &old, radius)?;

    let retained: HashSet<_> = stream
        .waiting
        .iter()
        .copied()
        .filter(|&pos| !world::visible(center, pos) && visible(center, pos, radius))
        .take(48)
        .collect();
    assert_eq!(retained.len(), 48);
    let mut expected_ready: Vec<_> = retained.iter().copied().collect();
    expected_ready.sort_unstable_by_key(|&pos| distance(center, pos));
    let promoted = ChunkPos::new(3, 0);
    assert!(stream.waiting.contains(&promoted));
    let load = old.load_bounds(radius);
    for pos in expected_ready.iter().rev().copied().chain([promoted]) {
        stream
            .ready
            .push_back((load.tile(pos), world::streaming::test_column(&world, pos)?));
    }

    stream.relocate(&mut conn, &view, radius)?;
    assert_eq!(
        stream
            .ready
            .iter()
            .map(|(_, column)| column.pos)
            .collect::<Vec<_>>(),
        expected_ready
    );
    let mut fresh = Stream::default();
    fresh.relocate(&mut conn, &view, radius)?;
    fresh.waiting.retain(|pos| !retained.contains(pos));
    assert_eq!(stream.waiting, fresh.waiting);
    assert!(
        stream
            .waiting
            .iter()
            .is_sorted_by_key(|&pos| distance(center, pos))
    );
    drop((stream, old, view));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn unlimited_batches_consume_credit_until_the_ack_window_is_full() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let mut stream = Stream {
        rate: 2.,
        limit: 3,
        ..Stream::default()
    };
    let center = ChunkPos::new(4, 4);
    for pos in (3..=5)
        .flat_map(|x| (3..=5).map(move |z| ChunkPos::new(x, z)))
        .take(8)
    {
        stream
            .ready
            .push_back((center, world::streaming::test_column(&world, pos)?));
    }

    let mut counts = Vec::new();
    for _ in 0..MAX_BATCHES_PER_POLL {
        let count = stream.next_batch_count(-1.);
        if count == 0 {
            break;
        }
        drop(stream.ready.drain(..count));
        stream.sent_batch();
        counts.push(count);
    }
    assert_eq!(counts, [2, 2, 2]);
    assert_eq!(stream.pending, stream.limit);
    assert_eq!(stream.ready.len(), 2);
    assert_eq!(stream.next_batch_count(-1.), 0);

    stream.acknowledged(2.);
    assert!(stream.refill);
    let count = stream.next_batch_count(-1.);
    assert_eq!(count, 2);
    drop(stream.ready.drain(..count));
    stream.sent_batch();
    assert_eq!(stream.next_batch_count(-1.), 0);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn ready_tiles_overtake_slow_jobs_and_use_same_tick_ack_credit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let world = Arc::new(world);
    let center = ChunkPos::new(0, 0);
    let slow = ChunkPos::new(3, 0);
    let near = ChunkPos::new(4, 0);
    let far = ChunkPos::new(5, 0);
    let (slow_job, _slow_reply) = Job::test_channel(slow, vec![slow]);
    let (done_job, done_reply) = Job::test_channel(near, vec![far, near]);
    let columns = [far, near]
        .into_iter()
        .map(|pos| world::streaming::test_column(&world, pos))
        .collect::<io::Result<_>>()?;
    done_reply.send(Ok(columns)).unwrap();
    let (view, _) = world.watch(center)?;
    let mut stream = Stream {
        jobs: vec![slow_job, done_job],
        location: Some((center, 6, view.load_bounds(6))),
        pending: 1,
        ..Stream::default()
    };
    assert!(stream.active());
    assert_eq!(stream.poll(&world, 1, -1., false)?, 0);
    assert_eq!(stream.jobs.len(), 1);
    assert_eq!(stream.ready.len(), 2);
    stream.acknowledged(1.);
    assert_eq!(stream.poll(&world, 1, 0., false)?, 0);
    assert_eq!(stream.poll(&world, 1, -1., false)?, 1);
    assert_eq!(stream.ready.pop_front().unwrap().1.pos, near);
    stream.sent_batch();
    stream.quota = 0.;
    stream.pending = stream.limit;
    assert_eq!(stream.poll(&world, 1, -1., false)?, 0);
    stream.pending -= 1;
    assert_eq!(stream.poll(&world, 1, -1., false)?, 1);
    assert_eq!(stream.ready.pop_front().unwrap().1.pos, far);
    drop(stream);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn paper_send_setting_distinguishes_uncapped_zero_and_positive_rates() -> io::Result<()> {
    let mut settings = PlaySettings::default();
    for rate in [-1., 0., 0.25, 10_000.] {
        settings.chunk_delivery.send_rate = if rate == 0.25 { 1. } else { 10_000. };
        settings.paper = Some(Arc::new(crate::config::PaperConfig::from_yaml(
            &format!("chunk-loading-basic:\n  player-max-chunk-send-rate: {rate}\n"),
            "",
            Default::default(),
            &mut crate::paper_config_runtime::migrations::ServerProperties::new(),
            None,
        )?));
        assert_eq!(delivery(&settings).send_rate, rate);
    }
    settings.paper = Some(Arc::default());
    settings.chunk_delivery.send_rate = 120.;
    assert_eq!(delivery(&settings).send_rate, 120.);
    Ok(())
}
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
    let radius = 10;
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
    assert_eq!(retained.len(), MAX_IN_FLIGHT_JOBS / 2);
    assert!(retained.is_subset(&initial));
    assert!(retained.iter().all(|&pos| load.covers(pos)));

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

#[test]
fn sent_outer_block_edits_emit_updates_without_queuing_a_chunk() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), crate::tick::TickRate::default())?;
    let pos = ChunkPos::new(10, 10);
    let stamp = world::streaming::outer_stamp(&world, pos)?;
    let (actor, _) = world.watch(pos)?;
    let block = [pos.x * 16, 65, pos.z * 16];
    let state = BlockState::new("minecraft:stone");
    world.edit(&actor, block, Some(state.clone()))?;

    let mut stream = Stream::joining(-1);
    stream.sent.insert(pos, stamp);
    // Updates are available even while initial columns are still pending.
    let waiting = ChunkPos::new(pos.x + 5, pos.z);
    stream.waiting.push_back(waiting);
    let changes = stream.collect_changes(&world, 1);
    assert_eq!(changes.len(), 1);
    assert_eq!(stream.waiting, [waiting]);
    assert!(stream.collect_changes(&world, 2).is_empty());
    assert!(stream.jobs.is_empty());

    let registry = crate::registry::terrain_registry(&["minecraft:stone"]);
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    for change in changes {
        for frame in prepare_block_change(&conn, &registry, change)? {
            conn.send_prepared(&frame)?;
        }
    }
    let transport::Transport::Memory(bytes) = conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
    let mut payload = crate::protocol::pack_position(block).to_be_bytes().to_vec();
    put_varint(&mut payload, registry.block_id(&state).unwrap() as usize);
    assert_eq!(client.receive()?, Packet { id: 8, payload });
    assert_eq!(
        client.receive().unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn unsolicited_batch_ack_does_not_grant_credit() {
    let mut stream = Stream::joining(-1);
    stream.acknowledged(64.);
    assert_eq!(
        (stream.pending, stream.rate, stream.quota, stream.limit),
        (0, 24., 24., 2)
    );

    stream.sent_batch();
    stream.acknowledged(2.);
    assert_eq!(
        (stream.pending, stream.rate, stream.quota, stream.limit),
        (0, 2., 24., 10)
    );
    stream.acknowledged(f32::NAN);
    assert_eq!(
        (stream.pending, stream.rate, stream.quota, stream.limit),
        (0, 2., 24., 10)
    );
}

#[test]
fn chunk_batch_emits_only_prepared_columns() -> io::Result<()> {
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    // The uncompressed frame exceeds the protocol's VarInt21 limit.
    let oversized = vec![0; 1 << 21];
    let prepare = |conn: &Socket, payloads: &[&[u8]]| {
        payloads
            .iter()
            .filter_map(|payload| conn.prepare(46, payload).ok())
            .collect::<Vec<_>>()
    };
    let prepared = prepare(&conn, &[&oversized]);
    assert!(!send_chunk_batch(&mut conn, prepared.iter())?);
    let transport::Transport::Memory(bytes) = conn.stream() else {
        unreachable!()
    };
    assert!(bytes.get_ref().is_empty());

    let prepared = prepare(&conn, &[&[1], &oversized, &[2]]);
    assert!(send_chunk_batch(&mut conn, prepared.iter())?);
    let transport::Transport::Memory(bytes) = conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
    assert_eq!(
        client.receive()?,
        Packet {
            id: 12,
            payload: vec![]
        }
    );
    assert_eq!(
        client.receive()?,
        Packet {
            id: 46,
            payload: vec![1]
        }
    );
    assert_eq!(
        client.receive()?,
        Packet {
            id: 46,
            payload: vec![2]
        }
    );
    assert_eq!(
        client.receive()?,
        Packet {
            id: 11,
            payload: vec![2]
        }
    );
    assert_eq!(
        client.receive().unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    Ok(())
}

#[test]
fn failed_terrain_worker_job_backs_off_instead_of_blacklisting() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let world = Arc::new(world);
    let center = ChunkPos::new(0, 0);
    let pos = ChunkPos::new(4, 4);
    let mut stream = Stream::default();
    let (view, _) = world.watch(center)?;
    let load = view.load_bounds(8);
    stream.location = Some((center, 8, load));
    stream.pending = stream.limit;
    stream.waiting.push_back(pos);
    for attempt in 1u8..=4 {
        let (job, reply) = Job::test_channel(load.tile(pos), vec![pos]);
        reply
            .send(Err(io::Error::other("test terrain I/O")))
            .unwrap();
        stream.jobs.push(job);
        assert_eq!(stream.poll(&world, i64::from(attempt), -1., true)?, 0);
        let (count, until) = stream.failures[&pos];
        assert_eq!(count, attempt);
        assert!(until > Instant::now());
        assert!(stream.waiting.contains(&pos));
        assert!(!stream.sent.contains_key(&pos));
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn sustained_high_speed_flight_streams_across_regions_with_concurrent_autosave() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    let world = Arc::new(world);
    world.weak.set(Arc::downgrade(&world)).unwrap();

    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    conn.batch_play();
    let mut stream = Stream::joining(-1);
    stream.acknowledged(32.0);
    let mut view = world.watch(ChunkPos::new(0, 0))?.0;
    let mut total_sent = 0usize;

    // Rapidly fly 48 chunks across multiple Folia region boundaries while
    // triggering concurrent background chunk autosaves and verifying zero stalls.
    let deadline = Instant::now() + Duration::from_secs(20);
    for step in 0..16 {
        let center = ChunkPos::new(step * 3, (step % 3) * 3);
        let (next, _) = world.watch_from(center, Some(&view))?;
        view = next;
        stream.relocate(&mut conn, &view, 6)?;
        if step % 4 == 0 {
            world.edit(
                &view,
                [center.x * 16, 64, center.z * 16],
                Some(BlockState::new("minecraft:stone")),
            )?;
            world.trigger_background_autosave();
        }
        let mut delivered_this_step = 0usize;
        for tick in 0..200 {
            assert!(
                Instant::now() < deadline,
                "flight step {step} stalled: sent={total_sent}, diag={:?}",
                world.diagnostics()
            );
            let count = stream.poll(&world, i64::from(step * 200 + tick), -1., true)?;
            if count > 0 {
                for _ in 0..count {
                    let (_, col) = stream.ready.pop_front().unwrap();
                    stream.sent.insert(col.pos, col.stamp);
                }
                stream.sent_batch();
                stream.acknowledged(32.0);
                delivered_this_step += count;
                total_sent += count;
                if delivered_this_step >= 9 {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            delivered_this_step > 0,
            "flight step {step} delivered zero chunks; diag={:?}",
            world.diagnostics()
        );
    }
    assert!(
        total_sent >= 144,
        "expected sustained delivery, got {total_sent}"
    );
    drop((stream, view));
    world.stop_streaming()?;
    let diag = world.diagnostics();
    assert_eq!(diag.dispatch_queue, 0);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn player_chunk_events_match_outer_delivery_and_forget_packet() -> io::Result<()> {
    use crate::level::BuiltinDimension::Nether;

    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), TickRate::default())?;
    let pos = ChunkPos::new(-19, 42);
    let stamp = world::streaming::outer_stamp(&world, pos)?;
    let (send, receive) = std::sync::mpsc::channel();
    let events: PlayerChunkEvents = Arc::new(move |event| send.send(event).unwrap());
    let mut stream = Stream::default();
    stream.set_events(Some(&events), 17, Nether);

    stream.sent_outer(pos, stamp);
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    stream.reset(&mut conn, None)?;
    let transport::Transport::Memory(bytes) = conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(io::Cursor::new(bytes.get_ref().clone()));
    assert_eq!(
        client.receive()?,
        Packet {
            id: 38,
            payload: pos.packed().to_be_bytes().to_vec(),
        }
    );
    assert_eq!(
        receive.try_iter().collect::<Vec<_>>(),
        [true, false].map(|loaded| PlayerChunkEvent {
            player: 17,
            world: Nether,
            chunk: pos,
            loaded,
        })
    );
    executor.shutdown().unwrap();
    Ok(())
}
