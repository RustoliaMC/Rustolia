use super::*;
use crate::chunk::CHEST_SLOTS;
use crate::player_data::Item;

fn chest(
    chunks: &Chunks,
    pos @ [x, y, z]: Pos,
    side: &str,
    slots: &[Option<Item>],
    registry: &RegistrySnapshot,
) -> io::Result<()> {
    let mut data = chunks[&chunk(pos)].chunk.write().unwrap();
    let data = Arc::make_mut(&mut data);
    data.set_block(
        x,
        y,
        z,
        BlockState::new("minecraft:chest")
            .with_property("facing", if y == 65 { "north" } else { "south" })
            .with_property("type", side)
            .with_property("waterlogged", "false"),
    )
    .map_err(io::Error::other)?;
    if y == 65 {
        // Hopper transfers ignore obstructions over either lid.
        data.set_block(x, y + 1, z, BlockState::new("minecraft:stone"))
            .map_err(io::Error::other)?;
    }
    assert!(StorageGrid::CHEST_HALF.write(data, pos, slots, registry)?);
    Ok(())
}

fn place_hopper(
    chunks: &Chunks,
    pos @ [x, y, z]: Pos,
    hopper: &Hopper,
    registry: &RegistrySnapshot,
) -> io::Result<()> {
    let mut data = chunks[&chunk(pos)].chunk.write().unwrap();
    let data = Arc::make_mut(&mut data);
    data.set_block(
        x,
        y,
        z,
        BlockState::new(HOPPER)
            .with_property("facing", "down")
            .with_property("enabled", "true"),
    )
    .map_err(io::Error::other)?;
    data.set_hopper(x, y, z, hopper, registry)?;
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn hopper_double_chests_commit_both_directions_or_defer_on_missing_partner() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let store = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let ctx = Context {
            registry: &registry,
            barrel_rows: 3,
            furnaces: None,
            brewing: None,
            events: None,
            pickup_events: None,
        };
        let ground = store.get().unwrap();
        // The hopper touches both LEFT halves. The RIGHT halves point in
        // opposite directions so just the source or just the target can be busy.
        for (x, z) in [(42, 38), (47, 40), (48, 42)] {
            let pos = [x, 64, z];
            let src = [x + 1, 65, z];
            let dst = [x - 1, 63, z];
            let dirty = Dirty::default();
            let step = |chunks: &mut Chunks| ctx.step(chunks, ground, &dirty, pos, &HashSet::new());
            let mut hopper = Hopper {
                cooldown: 0,
                ..Default::default()
            };
            hopper.slots[0] = Some(Item::new("stone", 1)?);
            place_hopper(chunks, pos, &hopper, &registry)?;
            let mut left = vec![None; CHEST_SLOTS];
            left[0] = Some(Item::new("emerald", 3)?);
            let mut source = vec![None; CHEST_SLOTS];
            source[26] = Some(Item::new("diamond", 2)?);
            let mut target = vec![Some(Item::new("stone", 64)?); CHEST_SLOTS];
            target[26] = Some(Item::new("stone", 63)?);
            let mut empty = vec![None; CHEST_SLOTS];
            chest(chunks, [x, 65, z], "left", &left, &registry)?;
            chest(chunks, src, "right", &source, &registry)?;
            chest(chunks, [x, 63, z], "left", &empty, &registry)?;
            chest(chunks, dst, "right", &target, &registry)?;

            let read = |chunks: &Chunks, at: Pos| {
                StorageGrid::CHEST_HALF.read(
                    &chunks[&chunk(at)].chunk.read().unwrap(),
                    at,
                    &registry,
                )
            };
            let current = |chunks: &Chunks| {
                chunks[&chunk(pos)]
                    .chunk
                    .read()
                    .unwrap()
                    .hopper(x, 64, z, &registry)
            };
            if let Some(other) = [src, dst]
                .map(chunk)
                .into_iter()
                .find(|&at| at != chunk(pos))
            {
                let token = chunks.get_mut(&other).unwrap().begin_write();
                step(chunks)?;
                drop(token);
                let loaded = chunks.remove(&other).unwrap();
                step(chunks)?;
                chunks.insert(other, loaded);
                chunks.get_mut(&other).unwrap().copied = true;
                step(chunks)?;
                chunks.get_mut(&other).unwrap().copied = false;
                assert!(dirty.pending(other).is_none() && dirty.pending(chunk(pos)).is_none());
                assert_eq!(current(chunks)?, hopper);
                assert_eq!(read(chunks, dst)?, target);
                assert_eq!(read(chunks, src)?, source);
            }
            step(chunks)?;
            for at in [src, dst, pos] {
                assert!(dirty.pending(chunk(at)).is_some());
            }
            source[26] = Some(Item::new("diamond", 1)?);
            target[26] = Some(Item::new("stone", 64)?);
            hopper.slots[0] = source[26].clone();
            hopper.cooldown = 8;
            assert_eq!(current(chunks)?, hopper);
            assert_eq!(read(chunks, dst)?, target);
            assert_eq!(read(chunks, src)?, source);
            assert_eq!(read(chunks, [x, 65, z])?, left);
            assert_eq!(read(chunks, [x, 63, z])?, empty);

            // The first half is now full. The next transfer reaches slot
            // 27 even though pulling the same item leaves the hopper unchanged.
            for _ in 0..7 {
                step(chunks)?;
            }
            assert_eq!(current(chunks)?.cooldown, 1);
            step(chunks)?;
            empty[0] = source[26].take();
            assert_eq!(current(chunks)?, hopper);
            assert_eq!(read(chunks, dst)?, target);
            assert_eq!(read(chunks, src)?, source);
            assert_eq!(read(chunks, [x, 65, z])?, left);
            assert_eq!(read(chunks, [x, 63, z])?, empty);
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn hopper_move_events_preview_staged_slots_and_preserve_source_counts() -> io::Result<()> {
    use InventoryMoveReply::{Cancel, Replace};
    use std::sync::atomic::AtomicUsize;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let owner = Arc::downgrade(&world.live);
    let store = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let pos = [47, 64, 40];
        let src = [48, 65, 40];
        let dst = [46, 63, 40];
        let mut hopper = Hopper::default();
        hopper.slots[0] = Some(Item::new("stone", 3)?);
        place_hopper(chunks, pos, &hopper, &registry)?;
        let mut source = vec![None; CHEST_SLOTS];
        source[26] = Some(Item::new("coal", 2)?);
        let mut target = vec![None; CHEST_SLOTS];
        chest(chunks, [47, 65, 40], "left", &target, &registry)?;
        chest(chunks, src, "right", &source, &registry)?;
        chest(chunks, [47, 63, 40], "left", &target, &registry)?;
        chest(chunks, dst, "right", &target, &registry)?;

        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let published = [pos, src].map(|at| chunks[&chunk(at)].chunk.clone());
        let handler: InventoryMoveEvents = Arc::new(move |event| {
            let n = count.fetch_add(1, Ordering::Relaxed);
            assert!(published.iter().all(|data| data.try_write().is_ok()));
            assert!(event.chunks.keys().all(|&key| event.owner.owns(key)));
            assert_eq!(event.source.slots[event.slot].as_ref(), Some(&event.item));
            assert_eq!(event.item.count, 1);
            if event.push {
                assert_eq!(event.slot, 0);
                assert_eq!(event.source.pos, pos);
                assert_eq!(event.destination.pos, dst);
                assert_eq!(event.destination.partner, Some([47, 63, 40]));
                assert_eq!(event.item.id, "minecraft:stone");
                match n {
                    0 => Cancel,
                    2 => Replace(Item::new("diamond", 1).unwrap()),
                    4 => Replace(Item::new("diamond", 2).unwrap()),
                    _ => panic!("unexpected push {n}"),
                }
            } else {
                assert_eq!(event.slot, 26);
                assert_eq!(event.chunks.len(), 2);
                assert_eq!(event.source.pos, src);
                assert_eq!(event.source.partner, Some([47, 65, 40]));
                assert_eq!(event.destination.pos, pos);
                assert_eq!(event.item.id, "minecraft:coal");
                let remaining = 3 - (n / 2) as u8;
                assert_eq!(
                    event.destination.slots[0],
                    Some(Item::new("stone", remaining).unwrap())
                );
                match n {
                    1 => Replace(Item::new("gold_ingot", 1).unwrap()),
                    3 | 5 => Cancel,
                    _ => panic!("unexpected pull {n}"),
                }
            }
        });
        let ctx = Context {
            registry: &registry,
            barrel_rows: 3,
            furnaces: None,
            brewing: None,
            events: Some((&handler, &owner)),
            pickup_events: None,
        };
        let dirty = Dirty::default();
        for round in 0..3 {
            for _ in 0..if round == 0 { 1 } else { 8 } {
                ctx.step(chunks, store.get().unwrap(), &dirty, pos, &HashSet::new())?;
            }
            assert_eq!(calls.load(Ordering::Relaxed), (round + 1) * 2);
            if round == 0 {
                hopper.cooldown = 8;
                hopper.slots[1] = Some(Item::new("gold_ingot", 1)?);
                source[26] = Some(Item::new("coal", 1)?);
            } else {
                hopper.slots[0] = Some(Item::new("stone", 3 - round as u8)?);
                target[0] = Some(Item::new("diamond", if round == 1 { 1 } else { 3 })?);
            }
            assert_eq!(
                chunks[&chunk(pos)]
                    .chunk
                    .read()
                    .unwrap()
                    .hopper(47, 64, 40, &registry)?,
                hopper
            );
            for (at, expected) in [(src, &source), (dst, &target)] {
                let data = chunks[&chunk(at)].chunk.read().unwrap();
                assert_eq!(
                    &StorageGrid::CHEST_HALF.read(&data, at, &registry)?,
                    expected
                );
            }
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn shelf_transfers_recheck_snapshots_and_publish_both_occupied_states() -> io::Result<()> {
    use crate::books::{Text, Writable};
    use crate::chunk::Shelf;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let (view, _) = world.watch(CENTER)?;
    let _ticket = view.window.clone();
    let store = world.ground.clone();
    let owner = Arc::downgrade(&world.live);
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let mut journal = Item::new("writable_book", 1)?;
        journal.set_writable_book(&Writable {
            pages: vec![Text::plain("Draft 雪")],
        })?;
        let book = Item::new("book", 1)?;
        for x in [42, 47] {
            let pos = [x, 65, 40];
            let input = [x, 66, 40];
            let output = [x + 1, 65, 40];
            let mut hopper = Hopper {
                cooldown: 0,
                ..Default::default()
            };
            hopper.slots[0] = Some(Item::new("book", 3)?);
            place_hopper(chunks, pos, &hopper, &registry)?;
            let mut source = Shelf::default();
            source.set_item(2, Some(journal.clone()), &registry)?;
            source.set_item(5, Some(book.clone()), &registry)?;
            let mut destination = Shelf::default();
            destination.set_item(0, Some(book.clone()), &registry)?;
            let edit =
                |at @ [x, y, z]: Pos, block: BlockState, shelf: Option<&Shelf>| -> io::Result<()> {
                    let mut data = chunks[&chunk(at)].chunk.write().unwrap();
                    let data = Arc::make_mut(&mut data);
                    data.set_block(x, y, z, block).map_err(io::Error::other)?;
                    if let Some(shelf) = shelf {
                        data.set_shelf(x, y, z, shelf, &registry)?;
                    }
                    Ok(())
                };
            edit(
                pos,
                BlockState::new(HOPPER)
                    .with_property("facing", "east")
                    .with_property("enabled", "true"),
                None,
            )?;
            for (at, shelf) in [(input, &source), (output, &destination)] {
                edit(at, shelf.state("west"), Some(shelf))?;
            }
            let dirty = Dirty::default();
            let ground = store.get().unwrap();
            let mut ctx = Context {
                registry: &registry,
                barrel_rows: 3,
                furnaces: None,
                brewing: None,
                events: None,
                pickup_events: None,
            };
            if chunk(output) != chunk(pos) {
                let writer = chunks.get_mut(&chunk(output)).unwrap().begin_write();
                ctx.step(chunks, ground, &dirty, pos, &HashSet::new())?;
                drop(writer);
            }
            // Replace an unrelated field of the output chunk during the
            // callback. The original snapshot must not erase this edit.
            let target = chunks[&chunk(output)].chunk.clone();
            let handler: InventoryMoveEvents = Arc::new(move |event| {
                if event.push {
                    assert_eq!(event.destination.slots.len(), 6);
                    let mut data = target.write().unwrap();
                    Arc::make_mut(&mut data)
                        .set_block(x + 1, 69, 40, BlockState::new("minecraft:stone"))
                        .unwrap();
                }
                InventoryMoveReply::Allow
            });
            ctx.events = Some((&handler, &owner));
            ctx.step(chunks, ground, &dirty, pos, &HashSet::new())?;
            ctx.events = None;
            assert_eq!(
                view.block([x + 1, 69, 40]),
                Some(BlockState::new("minecraft:stone"))
            );
            assert!(dirty.pending(chunk(output)).is_none());
            assert!(view.changes()?.next().is_none());
            let read =
                |at @ [x, y, z]: Pos| view.chunk(chunk(at)).unwrap().shelf(x, y, z, &registry);
            assert_eq!(read(input)?, source);
            assert_eq!(read(output)?, destination);
            let read_hopper = || view.chunk(chunk(pos)).unwrap().hopper(x, 65, 40, &registry);
            assert_eq!(read_hopper()?, hopper);

            ctx.step(chunks, ground, &dirty, pos, &HashSet::new())?;
            hopper.cooldown = 8;
            hopper.slots[0] = Some(Item::new("book", 2)?);
            hopper.slots[1] = Some(journal.clone());
            destination.set_item(1, Some(book.clone()), &registry)?;
            source.set_item(2, None, &registry)?;
            assert_eq!(read_hopper()?, hopper);
            assert_eq!(read(input)?, source);
            assert_eq!(read(output)?, destination);
            let updates = view.changes()?.collect::<Vec<_>>();
            assert_eq!(updates.len(), 2);
            assert_eq!(
                (updates[0].pos, &updates[0].state),
                (output, &destination.state("west"))
            );
            assert_eq!(
                (updates[1].pos, &updates[1].state),
                (input, &source.state("west"))
            );
            if chunk(output) == chunk(input) {
                assert_eq!(updates[0].revision + 1, updates[1].revision);
            }
            assert!(dirty.pending(chunk(output)).is_some());
            assert!(dirty.pending(chunk(input)).is_some());

            // This pull merges with the hopper's remaining plain book.
            // Java removes the item without changing occupied bits/last.
            for _ in 0..8 {
                ctx.step(chunks, ground, &dirty, pos, &HashSet::new())?;
            }
            destination.set_item(2, Some(book.clone()), &registry)?;
            assert_eq!(view.block(input), Some(source.state("west")));
            source.slots[5] = None;
            assert_eq!(read(input)?, source);
            assert_eq!(read(output)?, destination);
            assert_eq!(read_hopper()?, hopper);
            assert_eq!(view.changes()?.map(|v| v.pos).collect::<Vec<_>>(), [output]);
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn hopper_cycles_a_playing_jukebox_without_losing_discs() -> io::Result<()> {
    use crate::chunk::{JUKEBOX, Jukebox};

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let store = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let pos @ [x, y, z] = [40, 66, 40];
        let input = [x, y + 1, z];
        let output = [x, y - 1, z];
        let first = Item::new("music_disc_cat", 1)?;
        let second = Item::new("music_disc_13", 1)?;
        let dirty = Dirty::default();
        let ctx = Context {
            registry: &registry,
            barrel_rows: 3,
            furnaces: None,
            brewing: None,
            events: None,
            pickup_events: None,
        };
        let step = |chunks: &mut Chunks, at| {
            ctx.step(chunks, store.get().unwrap(), &dirty, at, &HashSet::new())
        };
        let available = Hopper {
            cooldown: 0,
            ..Default::default()
        };
        let mut feeder = available.clone();
        feeder.slots[0] = Some(second.clone());
        place_hopper(chunks, input, &feeder, &registry)?;
        place_hopper(chunks, output, &available, &registry)?;
        {
            let mut data = chunks[&chunk(pos)].chunk.write().unwrap();
            let data = Arc::make_mut(&mut data);
            data.set_block(
                x,
                y,
                z,
                BlockState::new(JUKEBOX).with_property("has_record", "true"),
            )
            .map_err(io::Error::other)?;
            data.set_jukebox(
                pos,
                &Jukebox {
                    record: Some(first.clone()),
                    ticks: Some(1),
                },
                &registry,
            )?;
        }
        step(chunks, output)?;
        assert_eq!(
            chunks[&chunk(pos)]
                .chunk
                .read()
                .unwrap()
                .jukebox(pos, &registry)?,
            Jukebox::default()
        );
        step(chunks, input)?;
        let data = chunks[&chunk(pos)].chunk.read().unwrap();
        assert_eq!(
            data.jukebox(pos, &registry)?,
            Jukebox {
                record: Some(second),
                ticks: Some(0)
            }
        );
        assert_eq!(data.hopper(x, y - 1, z, &registry)?.slots[0], Some(first));
        assert!(data.hopper(x, y + 1, z, &registry)?.slots[0].is_none());
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
