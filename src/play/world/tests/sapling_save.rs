use super::*;
use crate::gamerules::SavedRules;
use crate::nbt::Tag;
use crate::player_data::Item;
use crate::registry::VANILLA_SNAPSHOT;
use crate::storage::RegionPos;
use crate::tick::Action;

const ROOT: [i32; 3] = [511, 64, 511];
const EAST: [i32; 3] = [512, 64, 511];
const CORNER: ChunkPos = ChunkPos::new(31, 31);
const KEYS: [ChunkPos; 4] = [
    CORNER,
    ChunkPos::new(32, 31),
    ChunkPos::new(31, 32),
    ChunkPos::new(32, 32),
];

fn birch() -> BlockState {
    BlockState::new("minecraft:birch_sapling").with_property("stage", "1")
}

fn observer() -> BlockState {
    BlockState::new("minecraft:observer")
        .with_property("facing", "west")
        .with_property("powered", "false")
}

fn open(
    dir: &TestDir,
    settings: &PlaySettings,
) -> io::Result<(World, Executor, View, roster::Slot)> {
    open_world(dir, settings, false)
}

fn open_world(
    dir: &TestDir,
    settings: &PlaySettings,
    circuits: bool,
) -> io::Result<(World, Executor, View, roster::Slot)> {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(&dir.0, TickRate::new(200.).unwrap())?;
    let mut rules = SavedRules::open_disposable(&dir.0)?;
    rules.values.random_tick_speed = 0;
    rules.values.fire_spread_radius_around_player = -1;
    rules.save()?;
    world.registry = Some(registry.clone());
    world.install_ground(
        &dir.0,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(&dir.0, &registry, &world, None)?);
    if circuits {
        world.install_circuit(false, 1_000_000, None);
    }
    let roster = Roster::default();
    world.install_mobs(&dir.0, registry, roster.entities(), settings, false)?;
    let (view, _) = world.watch(CORNER)?;
    let actor = roster
        .reserve(
            &world,
            &Profile {
                name: "Birch".into(),
                id: [7; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    actor.move_to(CORNER)?;
    assert!(world.set_block(&view, ROOT, birch())?);
    assert_eq!(view.changes()?.count(), 1);
    Ok((world, executor, view, actor))
}

fn bonemeal(world: &World, view: &View, actor: &roster::Slot) -> io::Result<FarmResult> {
    let action = farming::FarmAction::Use(BlockPlacement {
        door: None,
        against: ROOT,
        hand: 0,
        item: Item::new("bone_meal", 1)?,
    });
    world.farm(view, birch(), actor, 1, action)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn checkpoint_during_fire_veto_persists_successor() -> io::Result<()> {
    let dir = TestDir::new();
    let active = Arc::new(std::sync::OnceLock::<Weak<World>>::new());
    let handle = active.clone();
    let (send, entered) = mpsc::channel();
    let vetoed = AtomicBool::new(false);
    let settings = PlaySettings {
        decay_events: Some(Arc::new(move |event| {
            assert_eq!(event.pos, ROOT);
            assert!(event.chunk.block_ticks().unwrap().is_empty());
            let world = handle.get().unwrap().upgrade().unwrap();
            assert_eq!(
                world.save_chunks().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            event
                .owner
                .control(CORNER)
                .unwrap()
                .post(Action::Pause)
                .unwrap();
            send.send(()).unwrap();
            // Hold the callback after dequeue until the checkpoint has
            // captured that intermediate state. Only veto the first fade.
            let until = Instant::now() + Duration::from_secs(5);
            while !world.dirty.capturing_owner() {
                assert!(Instant::now() < until);
                std::thread::yield_now();
            }
            vetoed.swap(true, Ordering::Relaxed)
        })),
        ..Default::default()
    };
    let (world, executor, view, actor) = open_world(&dir, &settings, true)?;
    let world = Arc::new(world);
    active.set(Arc::downgrade(&world)).unwrap();
    let fire = BlockState::new("minecraft:fire")
        .with_property("age", "15")
        .with_property("east", "false")
        .with_property("north", "false")
        .with_property("south", "false")
        .with_property("up", "false")
        .with_property("west", "false");
    assert!(world.set_block(&view, [511, 63, 511], BlockState::new("minecraft:stone"))?);
    assert!(world.set_block(&view, ROOT, fire.clone())?);
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    world.save_chunks()?;
    let saved = RegionFile::open(&dir.0, CORNER.into())?
        .read_chunk(CORNER)?
        .unwrap();
    assert_eq!(saved.block(511, 64, 511), Some(&fire));
    let [Tag::Compound(tick)] = saved.block_ticks().unwrap() else {
        panic!("expected the vetoed fire to retain its successor");
    };
    assert_eq!(tick.get("i"), Some(&Tag::String("minecraft:fire".into())));
    assert!(matches!(tick.get("t"), Some(Tag::Int(30..=39))));
    assert_eq!(
        view.chunk(CORNER).unwrap().block_ticks().unwrap(),
        saved.block_ticks().unwrap()
    );

    // On the next attempt the observer can only become dirty *after* the
    // same checkpoint has started, in a different Anvil file.
    assert!(world.set_block(&view, EAST, observer())?);
    world.save_chunks()?;
    assert!(world.dirty.pending(KEYS[1]).is_none());
    world
        .live
        .control(CORNER)
        .unwrap()
        .post(Action::Play)
        .unwrap();
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    world.save_chunks()?;
    let read = |key: ChunkPos| RegionFile::open(&dir.0, key.into())?.read_chunk(key);
    let source = read(CORNER)?.unwrap();
    assert_eq!(
        source.block(511, 64, 511),
        Some(&BlockState::new("minecraft:air"))
    );
    let east = read(KEYS[1])?.unwrap();
    let [Tag::Compound(tick)] = east.block_ticks().unwrap() else {
        panic!("missing observer after fire went out during checkpoint");
    };
    assert_eq!(
        tick.get("i"),
        Some(&Tag::String("minecraft:observer".into()))
    );
    assert_eq!(tick.get("t"), Some(&Tag::Int(2)));
    drop(actor);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn restored_sapling_queues_neighbor_only_after_approval() -> io::Result<()> {
    for listen in [false, true] {
        let dir = TestDir::new();
        let attempts = Arc::new(AtomicUsize::new(0));
        let count = attempts.clone();
        let mut settings = PlaySettings::default();
        if listen {
            settings.growth_events = Some(Arc::new(move |event| {
                assert_eq!(event.changes, [(ROOT, birch())]);
                match count.fetch_add(1, Ordering::Relaxed) {
                    0 => None,
                    1 => Some(Vec::new()),
                    _ => Some(event.changes),
                }
            }));
        }
        let (world, executor, view, actor) = open_world(&dir, &settings, true)?;
        let control = world.live.control(CORNER).unwrap();
        control.post(Action::Pause).unwrap();
        world.call(CORNER, |_| ())?;
        world.call(CORNER, |_| ())?;
        assert!(control.is_frozen());
        assert!(world.set_block(&view, [511, 66, 511], BlockState::new("minecraft:stone"))?);
        assert!(world.set_block(&view, EAST, observer())?);
        assert_eq!(view.changes()?.count(), 2);
        let revision = view.chunk(CORNER).unwrap().block_revision();
        let pending = || view.chunk(KEYS[1]).unwrap().block_ticks().unwrap().to_vec();
        assert!(pending().is_empty());
        for _ in 0..96 {
            let before = attempts.load(Ordering::Relaxed);
            let result = bonemeal(&world, &view, &actor)?;
            let n = attempts.load(Ordering::Relaxed);
            assert_eq!(
                result == FarmResult::BonemealCancelled,
                before == 0 && n == 1
            );
            if listen && n < 3 {
                assert!(pending().is_empty());
            } else if !pending().is_empty() {
                break;
            }
        }
        let ticks = pending();
        let [Tag::Compound(tick)] = ticks.as_slice() else {
            panic!("expected one observer pulse after restored sapling");
        };
        assert_eq!(
            tick.get("i"),
            Some(&Tag::String("minecraft:observer".into()))
        );
        assert_eq!(tick.get("t"), Some(&Tag::Int(2)));
        assert_eq!(view.block(ROOT), Some(birch()));
        assert_eq!(view.chunk(CORNER).unwrap().block_revision(), revision);
        assert_eq!(view.changes()?.count(), 0);
        world.save_chunks()?;
        let saved = RegionFile::open(&dir.0, KEYS[1].into())?
            .read_chunk(KEYS[1])?
            .unwrap();
        assert_eq!(saved.block_ticks().unwrap(), ticks);
        drop(actor);
        drop(view);
        executor.shutdown().unwrap();
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn blocked_birch_bonemeal_captures_restored_sapling_for_listener_edit() -> io::Result<()> {
    let dir = TestDir::new();
    let (send, events) = mpsc::channel();
    let skipped = Arc::new(AtomicBool::new(false));
    let edit = skipped.clone();
    let settings = PlaySettings {
        growth_events: Some(Arc::new(move |event| {
            let owned = event.owner.owns(CORNER);
            send.send((event, owned)).unwrap();
            // Keep the sapling until one use skips the growth attempt.
            let state = if edit.load(Ordering::Relaxed) {
                BlockState::new("minecraft:stone")
            } else {
                birch()
            };
            Some(vec![(ROOT, state)])
        })),
        ..Default::default()
    };
    let (world, executor, view, actor) = open(&dir, &settings)?;
    let ceiling = [511, 65, 511];
    let stone = BlockState::new("minecraft:stone");
    assert!(world.set_block(&view, ceiling, stone.clone())?);
    assert_eq!(view.changes()?.count(), 1);
    let before = view.chunk(CORNER).unwrap();
    for _ in 0..96 {
        assert_eq!(bonemeal(&world, &view, &actor)?, FarmResult::Bonemeal);
        if let Ok((event, owned)) = events.try_recv() {
            assert!(owned && Arc::ptr_eq(&event.owner, &world.live));
            assert_eq!(event.pos, ROOT);
            assert_eq!(event.player, Some([7; 16]));
            assert_eq!(event.feature.as_deref(), Some("minecraft:birch"));
            assert_eq!(event.changes, [(ROOT, birch())]);
            assert!(Arc::ptr_eq(&event.chunks[&CORNER], &before));
            assert!(events.try_recv().is_err());
            if skipped.load(Ordering::Relaxed) {
                break;
            }
        } else {
            skipped.store(true, Ordering::Relaxed);
        }
        assert_eq!(view.block(ROOT), Some(birch()));
        assert_eq!(view.changes()?.count(), 0);
    }
    let edits: Vec<_> = view.changes()?.map(|c| (c.pos, c.state)).collect();
    assert_eq!(edits, [(ROOT, stone.clone())]);
    assert_eq!(view.block(ROOT), Some(stone.clone()));
    assert_eq!(view.block(ceiling), Some(stone.clone()));
    let saved = RegionFile::open(&dir.0, CORNER.into())?
        .read_chunk(CORNER)?
        .unwrap();
    assert_eq!(saved.block(511, 64, 511), Some(&stone));
    drop(actor);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn bonemeal_birch_commits_four_region_files_and_survives_restart() -> io::Result<()> {
    let dir = TestDir::new();
    let (world, executor, view, actor) = open(&dir, &PlaySettings::default())?;

    // A birch always needs the diagonal neighbor. A held write there must
    // leave the trunk, soil and every part of the canopy unpublished.
    let before = KEYS.map(|key| view.chunk(key).unwrap());
    let token = world.call(CORNER, move |chunks| {
        chunks.get_mut(&KEYS[3]).unwrap().begin_write()
    })?;
    for _ in 0..32 {
        assert_eq!(bonemeal(&world, &view, &actor)?, FarmResult::Bonemeal);
    }
    assert_eq!(view.changes()?.count(), 0);
    for (key, prior) in KEYS.into_iter().zip(before) {
        assert!(Arc::ptr_eq(&prior, &view.chunk(key).unwrap()));
        if key != CORNER {
            assert!(!dir.0.join(RegionPos::from(key).name()).exists());
        }
    }
    drop(token);

    // A valid bone meal use still has a 55% chance to leave the sapling.
    for _ in 0..64 {
        assert_eq!(bonemeal(&world, &view, &actor)?, FarmResult::Bonemeal);
        if view.block(ROOT) != Some(birch()) {
            break;
        }
    }
    let mut edits = HashMap::new();
    for change in view.changes()? {
        assert_eq!(view.block(change.pos).as_ref(), Some(&change.state));
        assert!(edits.insert(change.pos, change.state).is_none());
    }
    assert_eq!(*edits[&ROOT].name(), "minecraft:birch_log");
    assert_eq!(*edits[&[511, 63, 511]].name(), "minecraft:dirt");
    for key in KEYS {
        assert!(edits.iter().any(|(&[x, _, z], state)| {
            ChunkPos::new(x >> 4, z >> 4) == key && *state.name() == "minecraft:birch_leaves"
        }));
    }
    drop(actor);
    drop(view);
    executor.shutdown().unwrap();
    drop(world);

    // Reopen directly from World::farm's grouped write before any separate
    // chunk checkpoint could repair a missing region file.
    let (world, executor) = World::open(&dir.0, TickRate::default())?;
    let (view, _) = world.watch(CORNER)?;
    for (pos, state) in edits {
        assert_eq!(view.block(pos), Some(state), "{pos:?}");
    }
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn player_bonemeal_growth_veto_invalid_and_edited_lists() -> io::Result<()> {
    let dir = TestDir::new();
    let (send, events) = mpsc::channel();
    let attempt = AtomicUsize::new(0);
    let settings = PlaySettings {
        growth_events: Some(Arc::new(move |event| {
            let diagonal = event
                .changes
                .iter()
                .find_map(|(at, state)| {
                    (at[0] >= 512 && at[2] >= 512 && *state.name() == "minecraft:birch_leaves")
                        .then_some(*at)
                })
                .unwrap();
            let owned = KEYS.iter().all(|&key| event.owner.owns(key));
            send.send((event, diagonal, owned)).unwrap();
            // Veto once, then return a valid change followed by an invalid
            // state. Only the final list should reach either region file.
            let leaf = match attempt.fetch_add(1, Ordering::Relaxed) {
                0 => return None,
                1 => "rustolia:unknown",
                _ => "minecraft:stone",
            };
            Some(vec![
                (ROOT, BlockState::new("minecraft:gold_block")),
                (diagonal, BlockState::new(leaf)),
            ])
        })),
        ..Default::default()
    };
    let (world, executor, view, actor) = open(&dir, &settings)?;
    let before = KEYS.map(|key| view.chunk(key).unwrap());
    let mut calls = 0;
    for _ in 0..128 {
        let result = bonemeal(&world, &view, &actor)?;
        let Ok((event, diagonal, owned)) = events.try_recv() else {
            // Failed growth rolls consume a use without firing an event.
            assert_eq!(result, FarmResult::Bonemeal);
            assert_eq!(view.changes()?.count(), 0);
            continue;
        };
        calls += 1;
        assert!(owned && Arc::ptr_eq(&event.owner, &world.live));
        assert_eq!(event.pos, ROOT);
        assert_eq!(event.player, Some([7; 16]));
        assert_eq!(event.feature.as_deref(), Some("minecraft:birch"));
        assert!(
            event
                .changes
                .iter()
                .any(|(pos, state)| *pos == ROOT && *state.name() == "minecraft:birch_log")
        );
        for (key, original) in KEYS.into_iter().zip(&before) {
            assert!(Arc::ptr_eq(&event.chunks[&key], original));
            if calls < 3 || (key != CORNER && key != KEYS[3]) {
                assert!(Arc::ptr_eq(&view.chunk(key).unwrap(), original));
                if key != CORNER {
                    assert!(!dir.0.join(RegionPos::from(key).name()).exists());
                }
            }
        }
        if calls < 3 {
            assert_eq!(result, FarmResult::BonemealCancelled);
            assert_eq!(view.changes()?.count(), 0);
            continue;
        }
        assert_eq!(result, FarmResult::Bonemeal);
        let mut edits = view
            .changes()?
            .map(|c| (c.pos, c.state))
            .collect::<Vec<_>>();
        edits.sort_by_key(|(pos, _)| *pos);
        assert_eq!(
            edits,
            [
                (ROOT, BlockState::new("minecraft:gold_block")),
                (diagonal, BlockState::new("minecraft:stone")),
            ]
        );
        for (pos @ [x, y, z], state) in edits {
            let key = ChunkPos::new(x >> 4, z >> 4);
            let mut region = RegionFile::open(&dir.0, key.into())?;
            assert_eq!(
                region.read_chunk(key)?.unwrap().block(x, y, z),
                Some(&state)
            );
            assert_eq!(view.block(pos), Some(state));
        }
        break;
    }
    assert_eq!(calls, 3);
    drop(actor);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
