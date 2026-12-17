#[cfg(target_os = "linux")]
mod copied_heightmaps;
#[cfg(any(windows, target_os = "linux"))]
mod crabgen_ticks;
mod farm_reload;
mod fire_schedule;
mod lava_ignition;
mod leaf_schedule;
mod mixed_ticks;
mod portal;
mod sapling_save;
mod spawners;
mod treasure;
use super::save::{MARKER, REGION, timestamp};
use super::*;
use crate::storage::RegionFile;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "rustolia-world-{}-{}-{}",
            std::process::id(),
            timestamp(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn flat_world_commits_edits_and_preserves_adjacent_chunks_across_restart() {
    let directory = TestDir::new();
    let (world, executor) = World::open(&directory.0, TickRate::default()).unwrap();
    assert!(World::open(&directory.0, TickRate::default()).is_err());
    let mut file = RegionFile::open(&directory.0, REGION).unwrap();
    let other = ChunkPos::new(1, 1);
    let original = file.read(other).unwrap().unwrap();
    let air = BlockState::new("minecraft:air");
    let stone = BlockState::new("minecraft:stone");
    let pos = [42, 63, 40];
    let (view, chunks) = world.watch(CENTER).unwrap();
    assert_eq!(chunks.len(), 25);
    assert_eq!(world.edit(&view, pos, Some(air.clone())).unwrap(), None);
    assert_eq!(
        world
            .edit(&view, [42, 64, 41], Some(stone.clone()))
            .unwrap(),
        None
    );
    assert_eq!(
        world.edit(&view, [-1, 63, 0], Some(air.clone())).unwrap(),
        None
    );
    assert_eq!(
        world
            .edit(&view, [42, 320, 40], Some(stone.clone()))
            .unwrap(),
        None
    );
    executor.shutdown().unwrap();
    drop(world);
    let mut file = RegionFile::open(&directory.0, REGION).unwrap();
    assert_eq!(file.read(other).unwrap().unwrap(), original);
    let (world, executor) = World::open(&directory.0, TickRate::default()).unwrap();
    let (_view, chunks) = world.watch(CENTER).unwrap();
    assert_eq!(chunks[0].pos(), CENTER);
    assert_eq!(chunks[0].block(42, 63, 40), Some(&air));
    assert_eq!(chunks[0].block(42, 64, 41), Some(&stone));
    executor.shutdown().unwrap();
}

#[test]
fn unknown_world_or_damaged_save_is_never_initialized_over_existing_files() {
    let directory = TestDir::new();
    let region = directory.0.join(REGION.name());
    fs::write(&region, b"untouched").unwrap();
    assert!(Save::open(&directory.0).is_err());
    assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    fs::write(directory.0.join("rustolia.flat"), MARKER).unwrap();
    assert!(Save::open(&directory.0).is_err());
    assert_eq!(fs::read(&region).unwrap(), b"untouched");
}

#[test]
fn overlapping_views_serialize_edits_and_receive_each_update_in_owner_order() {
    let dir = TestDir::new();
    let (world, executor) = World::open(&dir.0, TickRate::default()).unwrap();
    let (a, _) = world.watch(CENTER).unwrap();
    let (b, _) = world.watch(ChunkPos::new(3, 2)).unwrap();
    let (remote, _) = world.watch(ChunkPos::new(-100, 2)).unwrap();
    assert_ne!(world.live.owner(a.center), world.live.owner(remote.center));
    let pos = [42, 65, 40];
    let other = [45, 65, 40];
    let first = BlockState::new("minecraft:stone");
    let second = BlockState::new("minecraft:dirt");
    {
        let world = &world;
        let first = first.clone();
        let second = second.clone();
        let a = &mut { a };
        let b = &mut { b };
        let pair = std::thread::scope(|t| {
            let a = &mut *a;
            let b = &mut *b;
            let left = t.spawn(move || world.edit(a, pos, Some(first)));
            let right = t.spawn(move || world.edit(b, other, Some(second)));
            (
                left.join().unwrap().unwrap(),
                right.join().unwrap().unwrap(),
            )
        });
        assert_eq!(pair, (None, None));
        let drain = |view: &View| view.changes().unwrap().map(|c| c.pos).collect::<Vec<_>>();
        let updates = drain(a);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates, drain(b));
        assert!(drain(&remote).is_empty());
    }
    let negative = [-1592, 65, 40];
    world.edit(&remote, negative, Some(first.clone())).unwrap();
    world
        .edit(
            &remote,
            [-1580, 63, 40],
            Some(BlockState::new("minecraft:air")),
        )
        .unwrap();
    assert_eq!(remote.changes().unwrap().count(), 2);
    drop(remote);
    executor.shutdown().unwrap();
    drop(world);
    let (world, executor) = World::open(&dir.0, TickRate::default()).unwrap();
    let (_, chunks) = world.watch(CENTER).unwrap();
    assert_eq!(chunks[0].block(42, 65, 40), Some(&first));
    assert_eq!(chunks[0].block(45, 65, 40), Some(&second));
    let (_, chunks) = world.watch(ChunkPos::new(-100, 2)).unwrap();
    assert_eq!(chunks[0].block(-1592, 65, 40), Some(&first));
    assert_eq!(
        chunks
            .iter()
            .find(|c| c.pos().x == -99 && c.pos().z == 2)
            .unwrap()
            .block(-1580, 63, 40),
        Some(&BlockState::new("minecraft:air"))
    );
    executor.shutdown().unwrap();
}

#[test]
fn player_entity_crosses_between_active_regions_and_retires_on_disconnect() {
    let dir = TestDir::new();
    let (world, executor) = World::open(&dir.0, TickRate::new(200.).unwrap()).unwrap();
    let roster = Roster::default();
    let profile = Profile {
        name: "Alex".to_owned(),
        id: [9; 16],
        properties: Vec::new(),
    };
    let client = roster.reserve(&world, &profile).unwrap().unwrap();
    assert!(roster.reserve(&world, &profile).unwrap().is_none());
    let (west, _) = world.watch(CENTER).unwrap();
    let east_pos = ChunkPos::new(98, 2);
    let (east, _) = world.watch(east_pos).unwrap();
    assert_ne!(world.live.owner(east.center), world.live.owner(west.center));
    assert_eq!(roster.online(), 0);
    for pos in [SPAWN, [1576.5, 64., 40.5], SPAWN] {
        let pose = roster::Pose {
            pos,
            ..Default::default()
        };
        client.move_to(pose.chunk()).unwrap();
        client.stage(
            pose,
            Default::default(),
            GameMode::Creative,
            Default::default(),
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let snapshots = roster.snapshots();
            if let Some(entry) = snapshots.first().filter(|v| v.pos == pos) {
                assert_eq!(Some(entry.region), world.live.owner(pose.chunk()));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "entity owner did not publish {pos:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert_eq!(roster.online(), 1);
    drop(client);
    assert!(roster.snapshots().is_empty());
    drop((east, west));
    let deadline = Instant::now() + Duration::from_secs(4);
    while world.live.owner(CENTER).is_some() || world.live.owner(east_pos).is_some() {
        assert!(
            Instant::now() < deadline,
            "region still held after disconnect"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    executor.shutdown().unwrap();
}

#[cfg(target_os = "linux")]
pub(in crate::play) fn java_world(root: &std::path::Path) -> PathBuf {
    use crate::chunk::DATA_VERSION;
    use crate::level::{ANVIL_VERSION, LevelMetadata, Spawn, dimension_path};
    use crate::nbt::{Compound, Tag};
    use crate::storage::{Compression, flat_chunk, write_new_chunks};
    let version: Compound = [
        ("Id", Tag::Int(DATA_VERSION)),
        ("Series", Tag::String("main".into())),
    ]
    .into_iter()
    .collect();
    let fields: Compound = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("version", Tag::Int(ANVIL_VERSION)),
        ("Version", Tag::Compound(version)),
    ]
    .into_iter()
    .collect();
    let mut meta =
        LevelMetadata::from_nbt([("Data", Tag::Compound(fields))].into_iter().collect()).unwrap();
    meta.set_name("Copy test");
    meta.set_spawn(Spawn {
        pos: [-7, 64, 8],
        ..Default::default()
    })
    .unwrap();
    meta.write_new(root.join("level.dat")).unwrap();
    let region = dimension_path(root, "minecraft:overworld")
        .unwrap()
        .join("region");
    fs::create_dir_all(&region).unwrap();
    let pos = ChunkPos::new(-1, 0);
    let mut chunk = flat_chunk(pos);
    chunk
        .set_block(-6, 63, 8, BlockState::new("minecraft:gold_block"))
        .unwrap();
    write_new_chunks(&region, pos.into(), &[chunk], Compression::Gzip, 124).unwrap();
    region
}

#[cfg(target_os = "linux")]
#[test]
fn disposable_world_copy_preserves_original_and_reopens_only_confirmed_edits() {
    use crate::level::{SessionLock, copy_world, dimension_path};
    let src = TestDir::new();
    let dst = TestDir::new();
    let target = dst.0.join("copy");
    let original = java_world(&src.0);
    let bytes = fs::read(original.join("r.-1.0.mca")).unwrap();
    let metadata = fs::read(src.0.join("level.dat")).unwrap();
    let lock = if src.0.join("session.lock").exists() {
        SessionLock::try_existing(&src.0).unwrap()
    } else {
        SessionLock::create_new(&src.0).unwrap()
    };
    assert!(copy_world(&src.0, &target).is_err());
    assert!(!target.exists());
    drop(lock);
    assert!(copy_world(&src.0, src.0.join("bad")).is_err());
    std::os::unix::fs::symlink("level.dat", src.0.join("link")).unwrap();
    assert!(copy_world(&src.0, &target).is_err());
    fs::remove_file(src.0.join("link")).unwrap();
    let copied = copy_world(&src.0, &target).unwrap();
    assert!(copy_world(&src.0, &target).is_err());
    let (world, executor) = World::open(&target, TickRate::new(200.).unwrap()).unwrap();
    assert!(SessionLock::is_locked(&copied).unwrap());
    assert!(!world.flat());
    assert_eq!(world.spawn().pos, [-6.5, 64., 8.5]);
    let (view, chunks) = world.watch(world.spawn().chunk()).unwrap();
    assert_eq!(
        chunks[0].block(-6, 63, 8),
        Some(&BlockState::new("minecraft:gold_block"))
    );
    let air = BlockState::new("minecraft:air");
    let stone = BlockState::new("minecraft:stone");
    // Uncreated Java chunks can be viewed as empty but never persisted.
    assert_eq!(
        world.edit(&view, [0, 64, 8], Some(stone)).unwrap(),
        Some(air.clone())
    );
    world.edit(&view, [-6, 63, 8], Some(air.clone())).unwrap();
    assert_eq!(view.changes().unwrap().count(), 1);
    drop(view);
    executor.shutdown().unwrap();
    drop(world);
    assert!(!SessionLock::is_locked(&copied).unwrap());
    assert_eq!(fs::read(original.join("r.-1.0.mca")).unwrap(), bytes);
    assert_eq!(fs::read(src.0.join("level.dat")).unwrap(), metadata);
    assert_eq!(fs::read(copied.join("level.dat")).unwrap(), metadata);
    let directory = dimension_path(&copied, "minecraft:overworld")
        .unwrap()
        .join("region");
    assert!(!directory.join("r.0.0.mca").exists());
    let center = ChunkPos::new(-1, 0);
    let mut file = RegionFile::open(directory, center.into()).unwrap();
    let reopened = file.read_chunk(center).unwrap().unwrap();
    assert_eq!(reopened.block(-6, 63, 8), Some(&air));
}

#[test]
fn player_events_are_owner_checked_and_can_veto_before_publication() {
    use crate::player_data::Item;
    let dir = TestDir::new();
    let (mut world, executor) = World::open(&dir.0, TickRate::new(100.).unwrap()).unwrap();
    let counter = Arc::new(AtomicUsize::new(0));
    let seen = counter.clone();
    let pos = [42, 64, 40];
    let air = BlockState::new("minecraft:air");
    let stone = BlockState::new("minecraft:stone");
    let access = world.access();
    let handle = access.clone();
    world.events = Some(Arc::new(move |event| {
        assert!(Arc::ptr_eq(
            &handle.owned_chunk(CENTER).unwrap(),
            &event.chunk
        ));
        assert!(handle.owned_chunk(ChunkPos::new(200, 200)).is_none());
        assert!(event.owner.owns(CENTER));
        assert_eq!(event.player, "Builder");
        assert_eq!(event.uuid, [12; 16]);
        assert_eq!(event.pos, pos);
        assert_eq!(event.chunk.block(42, 64, 40), Some(&event.old));
        let number = seen.fetch_add(1, Ordering::SeqCst);
        if number < 2 {
            let place = event.place.unwrap();
            assert_eq!(place.against, [42, 63, 40]);
            assert_eq!(place.item.id, "minecraft:stone");
            assert_eq!(place.hand, 0);
            assert!(*event.new.name() == "minecraft:stone");
        } else {
            assert!(event.place.is_none());
            assert!(*event.new.name() == "minecraft:air");
        }
        number % 2 == 1
    }));
    let (view, _) = world.watch(CENTER).unwrap();
    assert!(access.owned_chunk(CENTER).is_none());
    let profile = Profile {
        name: "Builder".into(),
        id: [12; 16],
        properties: Vec::new(),
    };
    let slot = Roster::default()
        .reserve(&world, &profile)
        .unwrap()
        .unwrap();
    let path = dir.0.join(REGION.name());
    for (before, after, placement) in [
        (
            air.clone(),
            stone.clone(),
            Some(BlockPlacement {
                door: None,
                against: [42, 63, 40],
                hand: 0,
                item: Item::new("stone", 1).unwrap(),
            }),
        ),
        (stone.clone(), air.clone(), None),
    ] {
        let bytes = fs::read(&path).unwrap();
        let apply = || {
            world
                .compare_and_set(
                    &view,
                    pos,
                    before.clone(),
                    after.clone(),
                    &slot,
                    placement
                        .clone()
                        .map_or(events::Action::Break, events::Action::Place),
                )
                .unwrap()
        };
        assert!(!apply());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(view.block(pos), Some(before.clone()));
        assert_eq!(view.changes().unwrap().count(), 0);
        assert!(apply());
        assert_eq!(view.block(pos), Some(after.clone()));
        assert_eq!(view.changes().unwrap().count(), 1);
        assert!(!apply(), "stale expected state");
    }
    assert_eq!(counter.load(Ordering::SeqCst), 4);
    drop(slot);
    drop(view);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires vanilla registry and furnace snapshots"]
fn furnace_clock_allows_timer_drift_but_rejects_stale_slots_and_resumes_after_unload() {
    use crate::furnace::{Furnaces, VANILLA_FURNACES};
    use crate::player_data::Item;
    use crate::registry::VANILLA_SNAPSHOT;

    let directory = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let tables = Arc::new(Furnaces::load(VANILLA_FURNACES, &registry).unwrap());
    let (mut world, executor) = World::open(&directory.0, TickRate::new(40.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    world
        .install_ground(
            &directory.0,
            registry.clone(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
    world.install_cooking(tables);
    let (view, _) = world.watch(CENTER).unwrap();
    let (second, _) = world.watch(CENTER).unwrap();
    let at = [42, 64, 40];
    let furnace = BlockState::new("minecraft:furnace")
        .with_property("lit", "false")
        .with_property("facing", "north");
    assert!(world.set_block(&view, at, furnace).unwrap());
    let initial = view.chunk(CENTER).unwrap();
    let items = |count| {
        vec![
            Some(Item::new("minecraft:sand", count).unwrap()),
            Some(Item::new("minecraft:coal", 2).unwrap()),
            None,
        ]
    };
    let (accepted, _) = world
        .write_container(&view, at, initial.clone(), items(2), false)
        .unwrap()
        .unwrap();
    assert!(
        world
            .write_container(&second, at, initial, items(3), false)
            .unwrap()
            .is_none()
    );
    let read = |c: &ChunkData| c.furnace(42, 64, 40, &registry).unwrap();
    let wait_for_tick = || world.call(CENTER, |_| ()).unwrap();
    wait_for_tick();
    let lit = view.chunk(CENTER).unwrap();
    assert!(read(&lit).is_lit());
    assert_eq!(read(&lit).slots()[1].as_ref().unwrap().count, 1);
    assert!(
        world
            .write_container(&second, at, accepted, items(4), false)
            .unwrap()
            .is_none()
    );

    let mut changed = read(&lit).slots().to_vec();
    changed[0].as_mut().unwrap().count = 5;
    wait_for_tick();
    let (new, _) = world
        .write_container(&view, at, lit.clone(), changed, false)
        .unwrap()
        .unwrap();
    assert!(read(&new).data()[2] > read(&lit).data()[2]);
    wait_for_tick();
    let elapsed = read(&view.chunk(CENTER).unwrap()).data()[2];
    drop(view);
    drop(second);
    let (distant, _) = world.watch(ChunkPos::new(98, 2)).unwrap();
    let (again, _) = world.watch(CENTER).unwrap();
    let resumed = read(&again.chunk(CENTER).unwrap());
    assert!(resumed.data()[2] >= elapsed);
    assert_eq!(resumed.slots()[0].as_ref().unwrap().count, 5);
    drop(distant);
    drop(again);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    let mut region = RegionFile::open(&directory.0, REGION).unwrap();
    let saved = read(&region.read_chunk(CENTER).unwrap().unwrap());
    assert!(saved.data()[2] >= resumed.data()[2]);
    assert_eq!(saved.slots(), resumed.slots());
}

#[test]
#[ignore = "requires vanilla registry and fluids snapshots"]
fn fluid_front_waits_for_block_ticks_then_crosses_a_saved_chunk_boundary() {
    use crate::fluids::{FluidKind, FluidTick, FluidTicks, Fluids, VANILLA_FLUIDS};
    use crate::registry::VANILLA_SNAPSHOT;
    let dir = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let flows = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry).unwrap());
    let start = || {
        let (mut world, executor) = World::open(&dir.0, TickRate::new(50.).unwrap()).unwrap();
        world.registry = Some(registry.clone());
        world
            .install_ground(
                &dir.0,
                registry.clone(),
                Default::default(),
                Default::default(),
            )
            .unwrap();
        world.install_fluids(flows.clone());
        let (view, _) = world.watch(CENTER).unwrap();
        let control = world.live.control(CENTER).unwrap();
        control.post(crate::tick::Action::Pause).unwrap();
        world.call(CENTER, |_| ()).unwrap();
        world.call(CENTER, |_| ()).unwrap();
        assert!(control.is_frozen());
        (world, executor, view)
    };
    let advance = |world: &World, count: usize| {
        let liquid = world.liquid.clone();
        let ground = world.ground.clone();
        let live = world.live.clone();
        world
            .call(CENTER, move |chunks| -> io::Result<()> {
                let flow = liquid.get().unwrap();
                let mut index = level_ticks::TickIndex::default();
                for _ in 0..count {
                    let ready = flow.begin_tick(chunks, &live)?;
                    flow.tick(chunks, ground.get().unwrap(), ready, &mut index)?;
                }
                Ok(())
            })
            .unwrap()
            .unwrap();
    };
    let source = [64, 63, 40];
    let next = [63, 63, 40];
    let edge = ChunkPos::new(4, 2);
    let saved = |view: &View| {
        let mut queue = FluidTicks::default();
        queue.load_chunk(&view.chunk(edge).unwrap(), 0).unwrap();
        queue
    };
    let air = BlockState::new("minecraft:air");
    let water = BlockState::new("minecraft:water").with_property("level", "0");
    let (world, executor, view) = start();
    world.set_block(&view, next, air.clone()).unwrap();
    world.set_block(&view, source, water.clone()).unwrap();
    assert_eq!(
        world.live.chunk_state(edge).unwrap().status,
        FullChunkStatus::Full
    );
    // A pending write to this chunk or its neighbour protects the queue.
    for key in [edge, ChunkPos::new(3, 2)] {
        let token = world
            .call(CENTER, move |chunks| {
                chunks.get_mut(&key).unwrap().begin_write()
            })
            .unwrap();
        advance(&world, 1);
        assert_eq!(saved(&view).next_due(), Some(5));
        drop(token);
    }
    advance(&world, 7);
    assert_eq!(view.block(next), Some(air.clone()));
    let queue = saved(&view);
    assert_eq!(queue.len(), 1);
    assert!(queue.contains(source, FluidKind::Water));
    assert_eq!(queue.next_due(), Some(-2));
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    drop(world);

    // Reload into the same non-ticking view. A neighbour update requests
    // the saved source again and schedules fresh water in the same chunk.
    // The duplicate is ignored and only the new delay counts down.
    let (world, executor, other) = start();
    let fresh = [65, 63, 40];
    assert_eq!(saved(&other).next_due(), Some(-2));
    world.set_block(&other, fresh, water.clone()).unwrap();
    world
        .set_block(&other, fresh, BlockState::new("minecraft:stone"))
        .unwrap();
    advance(&world, 3);
    let mut mixed = saved(&other);
    assert_eq!(
        mixed.drain_due(0, 2),
        [FluidTick::new(source, FluidKind::Water, -2)]
    );
    assert_eq!(mixed.len(), 1);
    assert!(mixed.contains(fresh, FluidKind::Water));
    assert_eq!(mixed.next_due(), Some(2));
    assert_eq!(other.block(next), Some(air.clone()));
    let (view, _) = world.watch(edge).unwrap();
    advance(&world, 1);
    let flowing = water.with_property("level", "1");
    assert_eq!(view.block(next), Some(flowing.clone()));
    assert!(
        other
            .changes()
            .unwrap()
            .any(|c| c.pos == next && c.state == flowing)
    );
    // Ticket grace periods expire only on a running clock. Protect the
    // fluid front until the extra ticket is gone and the clock paused.
    let token = world
        .call(CENTER, move |chunks| {
            chunks.get_mut(&edge).unwrap().begin_write()
        })
        .unwrap();
    drop(view);
    let control = world.live.control(CENTER).unwrap();
    control.post(crate::tick::Action::Play).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while world.live.chunk_state(edge).unwrap().status != FullChunkStatus::Full {
        assert!(Instant::now() < deadline, "edge ticket did not expire");
        world.call(CENTER, |_| ()).unwrap();
    }
    control.post(crate::tick::Action::Pause).unwrap();
    world.call(CENTER, |_| ()).unwrap();
    world.call(CENTER, |_| ()).unwrap();
    assert!(control.is_frozen());
    drop(token);
    // A second suspension keeps the already unpacked queue live.
    advance(&world, 2);
    assert_eq!(saved(&other).next_due(), Some(-1));
    let (view, _) = world.watch(edge).unwrap();
    world.set_block(&view, source, air.clone()).unwrap();
    advance(&world, 15);
    assert_eq!(view.block(next), Some(air.clone()));
    drop(view);
    drop(other);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    let mut region = RegionFile::open(&dir.0, REGION).unwrap();
    for x in [63, 64] {
        let data = region
            .read_chunk(ChunkPos::new(x >> 4, 2))
            .unwrap()
            .unwrap();
        assert_eq!(data.block(x, 63, 40), Some(&air));
        assert!(data.fluid_ticks().unwrap().is_empty());
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn pickup_follows_the_owner_and_rechecks_posture_and_competing_players() {
    use crate::drops::GroundItem;
    use crate::physics::PickupArea;
    use crate::player_data::Item;
    use crate::registry::VANILLA_SNAPSHOT;
    use roster::Stance;

    let dir = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let (world, executor) = World::open(&dir.0, TickRate::new(80.).unwrap()).unwrap();
    world
        .install_ground(&dir.0, registry, Default::default(), Default::default())
        .unwrap();
    let (west, _) = world.watch(CENTER).unwrap();
    let (east, _) = world.watch(ChunkPos::new(98, 2)).unwrap();
    assert_ne!(world.live.owner(west.center), world.live.owner(east.center));
    let roster = Roster::default();
    let [one, two] = ["First", "Second"].map(|name| {
        roster
            .reserve(
                &world,
                &Profile {
                    name: name.into(),
                    id: crate::protocol::Profile::offline(name).unwrap().id,
                    properties: Vec::new(),
                },
            )
            .unwrap()
            .unwrap()
    });
    let ground = world.ground.clone();
    let id = world
        .call(east.center, move |chunks| {
            let ground = ground.get().unwrap();
            let mut stack = ground
                .prepare(
                    chunks,
                    ground::Source::Block([1584, 66, 40]),
                    vec![Item::new("minecraft:diamond", 13).unwrap()],
                )
                .unwrap();
            let drop = stack.pop().unwrap();
            let mut tag = drop.to_nbt().unwrap();
            use crate::nbt::Tag;
            tag.insert("NoGravity", Tag::Byte(1));
            tag.insert("Motion", Tag::List(vec![Tag::Double(0); 3]));
            tag.insert(
                "Pos",
                Tag::List(
                    [1584.125_f64, 66.125, 40.5]
                        .map(|x| Tag::Double(x.to_bits()))
                        .to_vec(),
                ),
            );
            tag.insert("PickupDelay", Tag::Short(0));
            let hovering = GroundItem::from_nbt(drop.id(), &tag, &ground.registry).unwrap();
            ground.publish(vec![hovering]);
            drop.id()
        })
        .unwrap();

    // A stack is in the neighboring chunk, above a crouching player's reach.
    let pos = [1583.875, 64., 40.5];
    let area = |stance: Stance| PickupArea::new(stance.body(pos));
    let empty = || std::array::from_fn(|_| None);
    let take = |slot, stance| world.pick_up(&east, slot, area(stance), empty(), 0);
    assert!(take(&one, Stance::Standing).is_err());
    assert!(
        world
            .pick_up_experience(&east, &one, area(Stance::Standing), None)
            .is_err()
    );
    one.move_to(east.center).unwrap();
    two.move_to(east.center).unwrap();
    for pose in [Stance::Swimming, Stance::Crouching] {
        assert_eq!(take(&one, pose).unwrap(), empty());
    }
    assert!(world.drops(west.center, 0).items.is_empty());
    let original = world.drops(east.center, 0);
    assert_eq!(original.items[&id].item().unwrap().count, 13);
    assert_eq!(
        take(&two, Stance::Standing).unwrap()[0]
            .as_ref()
            .unwrap()
            .count,
        13
    );
    assert_eq!(take(&one, Stance::Standing).unwrap(), empty());
    let result = world.drops(east.center, original.sequence);
    assert!(result.items.is_empty());
    assert_eq!(result.collected, [(id, two.id, 13)]);
    assert!(
        world
            .drops(east.center, result.sequence)
            .collected
            .is_empty()
    );
    one.move_to(west.center).unwrap();
    assert!(take(&one, Stance::Standing).is_err());
    drop((one, two, west, east));
    executor.shutdown().unwrap();
}

#[test]
fn identical_views_share_one_active_window_until_the_last_disconnect() {
    let dir = TestDir::new();
    let (world, executor) = World::open(&dir.0, TickRate::new(100.).unwrap()).unwrap();
    let barrier = std::sync::Barrier::new(4);
    let mut viewers = std::thread::scope(|scope| {
        let threads = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    world.watch(CENTER).unwrap()
                })
            })
            .collect::<Vec<_>>();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect::<Vec<_>>()
    });
    let (first, before) = viewers.pop().unwrap();
    let weak = Arc::downgrade(&first.window);
    for (view, chunks) in &viewers {
        assert!(Arc::ptr_eq(&first.window, &view.window));
        assert!(chunks.iter().zip(&before).all(|(a, b)| Arc::ptr_eq(a, b)));
    }
    let pos = [42, 65, 40];
    let block = BlockState::new("minecraft:dirt");
    world.edit(&first, pos, Some(block.clone())).unwrap();
    assert_eq!(first.changes().unwrap().count(), 1);
    drop(first);
    let (last, _) = viewers.pop().unwrap();
    for (peer, _) in &viewers {
        let update = peer.changes().unwrap().next().unwrap();
        assert_eq!(update.pos, pos);
        assert_eq!(update.state, block);
    }
    drop(viewers);
    assert!(weak.upgrade().is_some());
    let (joined, after) = world.watch(CENTER).unwrap();
    assert_eq!(after[0].block(42, 65, 40), Some(&block));
    assert_eq!(joined.changes().unwrap().count(), 0);
    assert_ne!(before[0].block(42, 65, 40), Some(&block));
    assert_eq!(last.window.subscribers.0.lock().unwrap().len(), 2);
    assert!(
        world
            .set_block(&joined, pos, BlockState::new("minecraft:air"))
            .unwrap()
    );
    assert_eq!(joined.changes().unwrap().count(), 1);
    assert_eq!(last.changes().unwrap().count(), 2);
    drop((last, joined));
    assert!(weak.upgrade().is_none());
    let (reopened, _) = world.watch(CENTER).unwrap();
    assert_eq!(reopened.block(pos), Some(BlockState::new("minecraft:air")));
    executor.shutdown().unwrap();
    assert!(world.watch(CENTER).is_err());
}

#[test]
fn a_stalled_subscriber_cannot_interrupt_other_viewers() {
    let dir = TestDir::new();
    let (world, executor) = World::open(&dir.0, TickRate::new(100.).unwrap()).unwrap();
    let (stalled, _) = world.watch(CENTER).unwrap();
    let (current, _) = world.watch(CENTER).unwrap();
    world
        .call(CENTER, |chunks| {
            let chunk = chunks.get_mut(&CENTER).unwrap();
            for _ in 0..512 {
                chunk.publish(
                    [42, 65, 40],
                    &BlockState::new("minecraft:air"),
                    &BlockState::new("minecraft:stone"),
                );
            }
        })
        .unwrap();
    assert_eq!(current.changes().unwrap().count(), 512);
    let pos = [42, 65, 40];
    world
        .edit(&current, pos, Some(BlockState::new("minecraft:dirt")))
        .unwrap();
    assert!(stalled.changes().is_err());
    assert_eq!(current.changes().unwrap().count(), 1);
    let (new, _) = world.watch(CENTER).unwrap();
    assert_eq!(new.window.subscribers.0.lock().unwrap().len(), 2);
    assert!(
        world
            .set_block(&current, pos, BlockState::new("minecraft:air"))
            .unwrap()
    );
    assert_eq!(new.changes().unwrap().count(), 1);
    assert_eq!(current.changes().unwrap().count(), 1);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn brewing_owner_checks_stale_slots_and_preserves_the_started_ingredient_across_writes() {
    use crate::brewing::{Brewing, STAND, VANILLA_BREWING};
    use crate::player_data::Item;
    use crate::registry::VANILLA_SNAPSHOT;
    let dir = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let tables = Arc::new(Brewing::load(VANILLA_BREWING, &registry).unwrap());
    let (mut world, executor) = World::open(&dir.0, TickRate::new(40.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    world
        .install_ground(
            &dir.0,
            registry.clone(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
    world.install_brewing(tables);
    let (view, _) = world.watch(CENTER).unwrap();
    let (second, _) = world.watch(CENTER).unwrap();
    let at = [42, 64, 40];
    let state = BlockState::new(STAND)
        .with_property("has_bottle_0", "false")
        .with_property("has_bottle_1", "false")
        .with_property("has_bottle_2", "false");
    assert!(world.set_block(&view, at, state).unwrap());
    let empty = view.chunk(CENTER).unwrap();
    let mut potion = Item::new("potion", 1).unwrap();
    potion.set_potion("awkward", &registry).unwrap();
    let initial = vec![
        Some(potion),
        None,
        None,
        Some(Item::new("sugar", 1).unwrap()),
        Some(Item::new("blaze_powder", 1).unwrap()),
    ];
    let (loaded, _) = world
        .write_container(&view, at, empty.clone(), initial.clone(), false)
        .unwrap()
        .unwrap();
    assert!(
        world
            .write_container(&second, at, empty, initial.clone(), false)
            .unwrap()
            .is_none()
    );
    let tick = || world.call(CENTER, |_| ()).unwrap();
    tick();
    let first = view.chunk(CENTER).unwrap();
    let read = |data: &ChunkData| data.brewing_stand(42, 64, 40, &registry).unwrap();
    assert_eq!(read(&first).data()[1..], [19, 400, 20]);
    assert!(read(&first).slots()[4].is_none());
    assert!(*view.block(at).unwrap().property("has_bottle_0").unwrap() == "true");
    // Reject a stale write that would restore the spent powder.
    assert!(
        world
            .write_container(&second, at, loaded, initial, false)
            .unwrap()
            .is_none()
    );
    tick();
    let mut next = read(&first).slots().to_vec();
    next[3] = Some(Item::new("magma_cream", 1).unwrap());
    let (updated, _) = world
        .write_container(&view, at, first.clone(), next, false)
        .unwrap()
        .unwrap();
    assert!(read(&updated).data()[0] < read(&first).data()[0]);
    tick();
    tick();
    let new = read(&view.chunk(CENTER).unwrap());
    assert_eq!(new.data()[1], 18);
    assert_eq!(new.slots()[3].as_ref().unwrap().id, "minecraft:magma_cream");
    drop(view);
    drop(second);
    executor.shutdown().unwrap();
    world.save_chunks().unwrap();
    let mut region = RegionFile::open(&dir.0, REGION).unwrap();
    let saved = read(&region.read_chunk(CENTER).unwrap().unwrap());
    assert_eq!(saved.slots(), new.slots());
    assert!(saved.data()[0] <= new.data()[0]);
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn barrel_open_state_follows_the_first_and_last_viewers_and_ignores_old_handles() {
    use crate::registry::VANILLA_SNAPSHOT;
    let directory = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let (mut world, executor) = World::open(&directory.0, TickRate::new(40.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    world
        .install_ground(
            &directory.0,
            registry.clone(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
    let (a, _) = world.watch(CENTER).unwrap();
    let (b, _) = world.watch(ChunkPos::new(3, 2)).unwrap();
    let pos = [42, 64, 40];
    let barrel = BlockState::new("minecraft:barrel")
        .with_property("facing", "east")
        .with_property("open", "false");
    assert!(world.set_block(&a, pos, barrel.clone()).unwrap());
    let first = world.open_barrel(&a, pos).unwrap().unwrap();
    let second = world.open_barrel(&b, pos).unwrap().unwrap();
    let updates = |view: &View| {
        view.changes()
            .unwrap()
            .map(|change| change.state)
            .collect::<Vec<_>>()
    };
    let opened = barrel.clone().with_property("open", "true");
    for viewer in [&a, &b] {
        let changes = viewer.changes().unwrap().collect::<Vec<_>>();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].state, barrel);
        assert!(changes[0].relight);
        assert_eq!(changes[1].state, opened);
        assert!(!changes[1].relight);
    }
    world.release_barrel(&a, first, CENTER).unwrap();
    assert!(updates(&b).is_empty());
    assert_eq!(a.block(pos), Some(opened.clone()));
    let mut slots = vec![None; 27];
    slots[7] = Some(crate::player_data::Item::new("amethyst_shard", 8).unwrap());
    let snapshot = b.chunk(CENTER).unwrap();
    world
        .write_container(&b, pos, snapshot, slots.clone(), false)
        .unwrap()
        .unwrap();
    assert_eq!(a.block(pos), Some(opened));
    world.release_barrel(&b, second, CENTER).unwrap();
    for viewer in [&a, &b] {
        assert_eq!(updates(viewer), std::slice::from_ref(&barrel));
        let grid = StorageGrid::barrel(3).unwrap();
        assert_eq!(
            grid.read(&viewer.chunk(CENTER).unwrap(), pos, &registry)
                .unwrap(),
            slots
        );
    }
    let stale = world.open_barrel(&a, pos).unwrap().unwrap();
    assert!(
        world
            .set_block(&b, pos, BlockState::new("minecraft:air"))
            .unwrap()
    );
    assert!(stale.removed());
    assert!(world.set_block(&b, pos, barrel.clone()).unwrap());
    let current = world.open_barrel(&b, pos).unwrap().unwrap();
    world.release_barrel(&a, stale, CENTER).unwrap();
    assert!(!current.removed());
    assert_eq!(*a.block(pos).unwrap().property("open").unwrap(), "true");
    drop(current);
    world.call(a.center, |_| ()).unwrap();
    assert_eq!(a.block(pos), Some(barrel));
    drop((a, b));
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn paired_chests_share_commits_across_chunks_and_region_files() {
    use crate::chunk::ChestPair;
    use crate::player_data::Item;
    use crate::registry::VANILLA_SNAPSHOT;

    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let directory = TestDir::new();
    let start = || {
        let (mut world, executor) = World::open(&directory.0, TickRate::new(50.).unwrap()).unwrap();
        world.registry = Some(registry.clone());
        world
            .install_ground(
                &directory.0,
                registry.clone(),
                Default::default(),
                Default::default(),
            )
            .unwrap();
        (world, executor)
    };
    let mut stored = vec![None; 54];
    stored[1] = Some(Item::new("diamond", 3).unwrap());
    stored[53] = Some(Item::new("lapis_lazuli", 61).unwrap());
    let (world, executor) = start();
    // Same chunk, separate chunks, and negative coordinates across r.-1.0 and r.0.0.
    for x in [42, 47, -1] {
        let left = [x, 64, 40];
        let right = [x + 1, 64, 40];
        let (a, _) = world.watch(ChunkPos::new(x >> 4, 2)).unwrap();
        let (b, _) = world.watch(ChunkPos::new((x + 1) >> 4, 2)).unwrap();
        let single = ChestPair::placement(left, 0., [0, 1, 0], false, false, |p| a.block(p));
        assert!(world.set_block(&a, left, single).unwrap());
        let second = ChestPair::placement(right, 0., [0, 1, 0], false, false, |p| b.block(p));
        let pair = ChestPair::from_half(right, &second).unwrap();
        assert_eq!(pair.positions(), [right, left]);
        assert!(world.set_block(&b, right, second).unwrap());
        for viewer in [&a, &b] {
            let updates = viewer.changes().unwrap().collect::<Vec<_>>();
            assert_eq!(
                updates.iter().map(|v| v.pos).collect::<Vec<_>>(),
                [left, right, left]
            );
            assert!(updates[2].revision > updates[0].revision);
            if x == 42 {
                assert_eq!(updates[1].revision + 1, updates[2].revision);
            }
            assert_eq!(
                ChestPair::from_half(left, &viewer.block(left).unwrap()),
                Some(pair)
            );
        }
        let old = world.double_chest(&a, pair).unwrap().unwrap();
        assert_eq!(old.slots(&registry).unwrap(), vec![None; 54]);
        let mut first = stored.clone();
        first[1] = None;
        let latest = world
            .write_double_chest(&b, &old, first.clone())
            .unwrap()
            .unwrap();
        assert_eq!(latest.slots(&registry).unwrap(), first);
        assert!(old.changed(&a));
        assert!(
            world
                .write_double_chest(&a, &old, stored.clone())
                .unwrap()
                .is_none()
        );
        // Alter both halves in a single click.
        first[1] = Some(Item::new("diamond", 2).unwrap());
        first[53] = Some(Item::new("lapis_lazuli", 62).unwrap());
        let next = world
            .write_double_chest(&a, &latest, first.clone())
            .unwrap()
            .unwrap();
        assert_eq!(next.slots(&registry).unwrap(), first);
        assert!(
            world
                .write_double_chest(&b, &next, stored.clone())
                .unwrap()
                .is_some()
        );
    }
    executor.shutdown().unwrap();
    drop(world);
    let (world, executor) = start();
    for x in [42, 47, -1] {
        let left = [x, 64, 40];
        let right = [x + 1, 64, 40];
        let (view, _) = world.watch(ChunkPos::new(x >> 4, 2)).unwrap();
        let pair = ChestPair::from_half(left, &view.block(left).unwrap()).unwrap();
        let reopened = world.double_chest(&view, pair).unwrap().unwrap();
        assert_eq!(reopened.slots(&registry).unwrap(), stored);
        assert!(
            world
                .set_block(&view, right, BlockState::new("minecraft:air"))
                .unwrap()
        );
        assert!(world.double_chest(&view, pair).unwrap().is_none());
        assert!(
            world
                .write_double_chest(&view, &reopened, vec![None; 54])
                .unwrap()
                .is_none()
        );
        let retained = view.chunk(view.center).unwrap();
        assert_eq!(
            *view.block(left).unwrap().property("type").unwrap(),
            "single"
        );
        assert_eq!(retained.chest(x, 64, 40, &registry).unwrap(), &stored[27..]);
        assert_eq!(
            view.changes().unwrap().map(|v| v.pos).collect::<Vec<_>>(),
            [right, left]
        );
    }
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn viewers_receive_a_block_update_even_when_all_light_inputs_match() {
    use crate::registry::VANILLA_SNAPSHOT;
    let directory = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let (mut world, executor) = World::open(&directory.0, TickRate::new(100.).unwrap()).unwrap();
    world.registry = Some(registry.clone());
    let (a, _) = world.watch(CENTER).unwrap();
    let (b, _) = world.watch(CENTER).unwrap();
    let pos = [42, 64, 40];
    let slab = BlockState::new("minecraft:stone_slab").with_property("waterlogged", "false");
    let changes = [
        (BlockState::new("minecraft:stone"), true),
        (BlockState::new("minecraft:dirt"), false),
        (BlockState::new("minecraft:glowstone"), true),
        (BlockState::new("minecraft:sea_lantern"), false),
        (BlockState::new("minecraft:glass"), true),
        (slab.clone().with_property("type", "bottom"), true),
        (slab.with_property("type", "top"), true),
        (BlockState::new("minecraft:air"), true),
    ];
    for (state, relight) in changes {
        assert!(world.set_block(&a, pos, state.clone()).unwrap());
        for view in [&a, &b] {
            let mut notifications = view.changes().unwrap();
            let transition = notifications.next().unwrap();
            assert_eq!(transition.pos, pos);
            assert_eq!(transition.state, state);
            assert_eq!(transition.relight, relight, "{state:?}");
            assert!(notifications.next().is_none());
        }
    }
    executor.shutdown().unwrap();
}

#[test]
fn plugin_chunk_load_publishes_on_owner_and_reopens_saved_column() -> io::Result<()> {
    let directory = TestDir::new();
    let pos = ChunkPos::new(-51, 70);
    let missing = ChunkPos::new(-52, 70);
    for reopen in [false, true] {
        let (world, executor) = World::open(&directory.0, TickRate::default())?;
        let world = Arc::new(world);
        world.weak.set(Arc::downgrade(&world)).unwrap();
        let access = world.access();
        let request = |pos, generate| -> io::Result<(bool, bool, bool)> {
            let (send, recv) = mpsc::channel();
            let owner = access.clone();
            access.load_chunk_async(pos, generate, true, move |loaded| {
                let _ = send.send((
                    loaded,
                    owner.scheduler().owns(pos),
                    owner.owned_chunk(pos).is_some(),
                ));
            })?;
            recv.recv_timeout(Duration::from_secs(12))
                .map_err(io::Error::other)
        };
        assert_eq!(access.is_chunk_generated(pos), reopen);
        assert!(!access.is_chunk_loaded(pos.x, pos.z));
        assert_eq!(request(missing, false)?, (false, true, false));
        assert!(!access.is_chunk_generated(missing));
        assert_eq!(request(pos, !reopen)?, (true, true, true));
        assert!(access.is_chunk_generated(pos));
        world.stop_streaming()?;
        world.save_chunks()?;
        executor.shutdown().expect("chunk owner shutdown");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn mounted_java_plugin_writes_blocks_on_owner_and_preserves_foreign_nbt() -> io::Result<()> {
    use crate::level::MountedJava;
    use crate::nbt::Tag;
    use crate::registry::VANILLA_SNAPSHOT;
    use crate::storage::{Compression, RegionChunk, RegionPos, replace_inline};

    let directory = TestDir::new();
    let region = java_world(&directory.0);
    let pos = ChunkPos::new(-1, 0);
    let region_pos = RegionPos::from(pos);
    let mut fields = RegionFile::open(&region, region_pos)?
        .read_chunk(pos)?
        .unwrap()
        .into_nbt();
    fields.insert("foreign_chunk", Tag::Long(26));
    replace_inline(
        &region,
        RegionChunk {
            chunk: pos,
            timestamp: 125,
            compression: Compression::Gzip,
            bytes: &crate::nbt::write_file(&fields).map_err(io::Error::other)?,
        },
    )?;

    let (mut world, executor) = World::open_java(
        MountedJava::primary(&directory.0)?,
        &PlaySettings::default(),
    )?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let material = "minecraft:diamond_block";
    let state = registry.default_block_state(material).unwrap();
    world.registry = Some(registry);
    let world = Arc::new(world);
    world.weak.set(Arc::downgrade(&world)).unwrap();
    let block = [-6, 63, 8];
    let access = world.access();
    let owner = access.clone();
    let (send, recv) = mpsc::channel();
    access.load_chunk_async(pos, false, true, move |loaded| {
        let written = loaded.then(|| owner.plugin_set_block(block, state));
        let _ = send.send((loaded, owner.scheduler().owns(pos), written));
    })?;
    assert_eq!(
        recv.recv_timeout(Duration::from_secs(12))
            .map_err(io::Error::other)?,
        (true, true, Some(Ok(true)))
    );
    world.stop_streaming()?;
    world.save_chunks()?;
    executor.shutdown().unwrap();
    let saved = RegionFile::open(&region, region_pos)?
        .read_chunk(pos)?
        .unwrap();
    assert_eq!(
        *saved.block(block[0], block[1], block[2]).unwrap().name(),
        material
    );
    assert_eq!(
        saved.into_nbt().get("foreign_chunk"),
        fields.get("foreign_chunk")
    );
    Ok(())
}
