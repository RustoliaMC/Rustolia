use super::*;
use crate::player_data::Item;

#[test]
fn indexed_entities_follow_their_current_column() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let center = ChunkPos::new(2, 2);
    let east = ChunkPos::new(3, 2);
    let (_view, _) = world.watch(center)?;
    let live = world.live.clone();
    world.call(center, move |chunks| {
        let mut entities = EntityIndex::default();
        entities.insert(3, center, 30);
        entities.insert(1, center, 10);
        entities.insert(2, east, 20);
        let mut visited = Vec::new();
        entities.retain_active(chunks, &live, |key, value| {
            assert_eq!(key, center);
            visited.push(*value);
            *value != 10
        });
        assert_eq!(visited, [10, 30]);
        assert!(entities.get(&1).is_none());
        entities.insert(3, east, 31);
        entities.retain_active(chunks, &live, |_, _| panic!("dormant entity ticked"));
        assert_eq!(entities.nearby(center, 0).count(), 0);
        assert!(entities.nearby(center, 1).copied().eq([20, 31]));
    })?;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn publication_replaces_sources_and_appends_to_dormant_destinations() {
    let [source, empty, dest, dormant] = [0, 1, 2, 3].map(|x| ChunkPos::new(x, 0));
    let mut index = HashMap::from([
        (source, Arc::new(vec![1, 2])),
        (empty, Arc::new(vec![3])),
        (dest, Arc::new(vec![4])),
        (dormant, Arc::new(vec![5])),
    ]);
    let before = index.clone();
    publish_groups(
        &mut index,
        [source, empty].into_iter(),
        HashMap::from([(source, vec![1]), (dest, vec![2, 3])]),
    );
    assert_eq!(*index[&source], [1]);
    assert!(!index.contains_key(&empty));
    assert_eq!(*index[&dest], [4, 2, 3]);
    assert_eq!(*before[&dest], [4]);
    assert!(Arc::ptr_eq(&before[&dormant], &index[&dormant]));
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn dormant_columns_preserve_snapshots_and_accept_arrivals() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let center = ChunkPos::new(7, 7);
    let east = ChunkPos::new(8, 7);
    let (_view, _) = world.watch(center)?;
    let mut tiles = Vec::new();
    for x in [2, 7, 12] {
        for z in [2, 7, 12] {
            let pos = ChunkPos::new(x, z);
            if pos != center {
                tiles.push(world.full_tile(pos, true, None, || false)?.unwrap());
            }
        }
    }
    let live = world.live.clone();
    let residents = world.mobs.clone();
    let items = world.ground.clone();
    world.call(center, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let ground = items.get().unwrap();
        // Dispatch requests run after the normal scheduler scope has closed.
        let lists = &mut chunks.tick_lists;
        lists.clear();
        let _scope = live
            .tick_columns(
                live.owner(center).unwrap(),
                chunks.visible.iter().map(|(&key, _)| (key, ())),
                |key, (), status, _| lists.record(key, status, false),
            )
            .unwrap();
        lists.ready = true;
        assert_eq!(chunks.entity_ticking_keys().as_slice(), &[center]);
        assert_eq!(
            live.tick_readiness(east).unwrap().status,
            FullChunkStatus::BlockTicking
        );
        let mut full = 0;
        let mut dormant = Vec::new();
        for &key in chunks.keys() {
            let active = key == center;
            if live.tick_readiness(key).unwrap().status == FullChunkStatus::Full {
                full += 1;
            }
            let pos = |x, z| [f64::from(key.x * 16) + x, 65., f64::from(key.z * 16) + z];
            let pose = EntityPose {
                pos: pos(4., 12.),
                ..Default::default()
            };
            let id = sim.allocate()?;
            sim.boats.lock().unwrap().insert(
                key,
                vec![Boat::new(
                    id,
                    (id as i128).to_be_bytes(),
                    "minecraft:oak_boat",
                    pose,
                )],
            );
            sim.stands
                .lock()
                .unwrap()
                .insert(key, vec![ArmorStand::new(sim.allocate()?, pose)?]);
            let mut drops = ground.prepare(
                chunks,
                ground::Source::Mob(pos(8., 8.)),
                vec![Item::new("minecraft:stone", 1)?],
            )?;
            drops[0].dispensed([0.; 3]);
            ground.publish(drops);
            let mut state = sim.state.lock().unwrap();
            for i in 0..if active { 2 } else { 10 } {
                let mut cow = sim.spawn(Kind::Cow, pos(4. + f64::from(i), 5.), true)?;
                cow.no_ai = !active;
                state.insert(cow);
            }
            if !active {
                dormant.push((key, state.by_chunk[&key].clone()));
            }
        }
        assert!(full >= 200);
        let tick = |chunks: &mut Chunks| {
            ground.tick(chunks, &live, None, Some(sim))?;
            sim.tick(chunks, &live, ground, None)
        };
        tick(chunks)?;
        let start = Instant::now();
        for _ in 0..16 {
            tick(chunks)?;
        }
        let elapsed = start.elapsed() / 16;
        eprintln!("{full} full columns, two active mobs, boat, stand and item: {elapsed:?}/tick");
        {
            let mut state = sim.state.lock().unwrap();
            for (key, original) in &dormant {
                assert!(Arc::ptr_eq(original, &state.by_chunk[key]));
            }
            let cows = Arc::make_mut(state.by_chunk.get_mut(&center).unwrap());
            assert_eq!(cows.len(), 2);
            assert!(cows.iter().all(|m| m.ticks == 17));
            let cow = &mut cows[0];
            cow.pose.pos = [127.95, 65., 116.];
            cow.pose.motion = [0.4, 0., 0.];
        }
        for (&key, group) in sim.boats.lock().unwrap().iter() {
            assert_eq!(group[0].ticks, if key == center { 17 } else { 0 });
        }
        for (&key, group) in sim.stands.lock().unwrap().iter() {
            assert_eq!(group[0].ticks, if key == center { 17 } else { 0 });
        }
        for (key, _) in &dormant {
            let items = ground.hook_items(*key);
            let item = items.iter().find(|g| g[0].chunk() == *key).unwrap();
            assert_eq!(item[0].age(), 0);
        }
        assert!(
            ground
                .hook_items(center)
                .iter()
                .any(|g| g[0].chunk() == center && g[0].age() == 17)
        );
        {
            let mut boats = sim.boats.lock().unwrap();
            let boat = &mut boats.get_mut(&center).unwrap()[0];
            boat.pose.pos = [127.95, 65., 124.];
            boat.pose.motion = [0.4, 0., 0.];
        }
        tick(chunks)?;
        {
            let boats = sim.boats.lock().unwrap();
            assert!(!boats.contains_key(&center));
            assert_eq!(boats[&east].len(), 2);
            assert_eq!(boats[&east][0].ticks, 0);
            assert_eq!(boats[&east][1].ticks, 18);
        }
        let state = sim.state.lock().unwrap();
        assert_eq!(state.by_chunk[&center].len(), 1);
        let arrived = &state.by_chunk[&east];
        assert_eq!(arrived.len(), 11);
        assert_eq!(arrived[10].ticks, 18);
        assert!(arrived[..10].iter().all(|m| m.ticks == 0));
        chunks.tick_lists.ready = false;
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

// RUSTOLIA_TICK_TRACE=all cargo test --release --lib dense_resident_ticks -- --ignored --nocapture
// Use the real scheduler so the mob_init through mob_publish splits include
// publication and contention with observers, and exclude ticket setup.
#[test]
#[ignore = "release benchmark requiring the vanilla registry snapshot"]
fn dense_resident_ticks() -> io::Result<()> {
    const COUNT: usize = 3306;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let center = ChunkPos::new(4, 4);
    let mut views = Vec::new();
    for z in 2..6 {
        for x in 2..6 {
            views.push(world.watch(ChunkPos::new(x, z))?.0);
        }
    }
    let player = roster
        .reserve(
            &world,
            &Profile {
                name: "Alex".into(),
                id: [1; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    player.move_to(center)?;
    player.stage(
        roster::Pose {
            pos: [64.5, 64., 64.5],
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    player.set_mob_active(true);
    let deadline = Instant::now() + Duration::from_secs(90);
    while roster.entities().mob_targets().is_empty() {
        assert!(Instant::now() < deadline);
        world.call(center, |_| ())?;
    }
    let sim = world.mobs.get().unwrap();
    let kinds = [
        Kind::Zombie,
        Kind::Cow,
        Kind::Pig,
        Kind::Sheep,
        Kind::Chicken,
        Kind::Villager,
        Kind::Bat,
        Kind::Skeleton,
    ];
    let mut batch = Vec::with_capacity(COUNT);
    for i in 0..COUNT {
        let pos = [35.5 + (i % 58) as f64, 64., 35.5 + (i / 58) as f64];
        batch.push(sim.spawn(kinds[i % kinds.len()], pos, true)?);
    }
    let first = batch[0].id;
    let residents = world.mobs.clone();
    world.call(center, move |_| {
        let mut state = residents.get().unwrap().state.lock().unwrap();
        for mob in batch {
            state.insert(mob);
        }
    })?;
    let mut verified = false;
    loop {
        assert!(Instant::now() < deadline);
        world.call(center, |_| ())?;
        let state = sim.state.lock().unwrap();
        let sample = state
            .by_chunk
            .values()
            .flat_map(|g| g.iter())
            .filter(|m| (first..first + COUNT as i32).contains(&m.id));
        let ticks = sample.clone().map(|m| m.ticks).max().unwrap();
        if !verified && ticks > 0 {
            assert_eq!(sample.filter(|m| m.ticks > 0).count(), COUNT);
            verified = true;
        }
        if ticks >= 48 {
            break;
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}

impl World {
    // Publish the whole fixture on the owner, including the empty snapshot
    // used to verify a single removal packet. Keep the nearest IDs last.
    pub(in crate::play) fn join_test_herd(&self, count: usize) -> io::Result<Vec<i32>> {
        let spawn = self.spawn();
        let key = spawn.chunk();
        let residents = self.mobs.clone();
        self.call(key, move |_| {
            let sim = residents.get().unwrap();
            let mut state = sim.state.lock().unwrap();
            state.by_chunk.remove(&key);
            let mut ids = Vec::with_capacity(count);
            for i in 0..count {
                let mut pos = spawn.pos;
                if i + 128 < count {
                    pos[0] += if pos[0].rem_euclid(16.) < 8. { 4. } else { -4. };
                }
                let mut mob = sim.spawn(Kind::Cow, pos, true)?;
                mob.invulnerable = true;
                mob.no_ai = true;
                ids.push(mob.id);
                state.insert(mob);
            }
            Ok(ids)
        })?
    }
}
