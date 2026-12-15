//! Replay the same arrivals, removals and re-entry as DropsTrace.movingPickups.
//! Velocity is supplied to a single live owner step. All list maintenance,
//! collection, saving and loading follow the normal world paths.
use super::*;

const WEST: ChunkPos = ChunkPos::new(0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0);
const POS: [f64; 3] = [16., 80., 8.5];
const TRACE: &str = include_str!("../../../../../parity/drops/moving.tsv");
const NAMES: [&str; 6] = ["coal", "stone", "diamond", "iron_ingot", "book", "emerald"];

fn label(uuid: [u8; 16]) -> i32 {
    i128::from_be_bytes(uuid) as i32 - FIRST_ID + 1
}

fn record(world: &World, name: &str) -> Vec<i32> {
    let snapshot = world.drops(EAST, 0);
    let mut items = snapshot.items.values().collect::<Vec<_>>();
    items.sort_unstable_by_key(|item| pickup::order(item));
    let live = items.iter().map(|i| label(i.uuid())).collect::<Vec<_>>();
    let mut saved = Vec::new();
    world
        .ground
        .get()
        .unwrap()
        .saved_entities(None, |cell, uuid, _| {
            if cell == EAST {
                saved.push(label(uuid));
            }
            Ok(())
        })
        .unwrap();
    let mut row = TRACE
        .lines()
        .map(|line| line.split('\t'))
        .find(|fields| fields.clone().next() == Some(name))
        .unwrap();
    assert_eq!(row.next(), Some(name));
    let mut values = || {
        row.next()
            .unwrap()
            .split(',')
            .map(|id| id.parse::<i32>().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(live, values(), "lookup after {name}");
    assert_eq!(saved, values(), "chunk array after {name}");
    live
}

fn velocity(ground: &Ground, id: i32, v: [f64; 3]) {
    let mut state = ground.state.lock().unwrap();
    let item = state
        .items
        .values_mut()
        .find_map(|list| {
            Arc::make_mut(list)
                .iter_mut()
                .find(|i| label(i.uuid()) == id)
        })
        .unwrap();
    let mut fields = item.to_nbt().unwrap();
    fields.insert(
        "Motion",
        Tag::List(v.map(|n| Tag::Double(n.to_bits())).to_vec()),
    );
    let rank = item.pickup_order;
    *item = GroundItem::from_nbt(item.id(), &fields, &ground.registry).unwrap();
    item.pickup_order = rank;
}

fn transfer(world: &World, id: i32, motion: [f64; 3], step: &str) {
    let ground = world.ground.clone();
    let live = world.live.clone();
    world
        .call(EAST, move |chunks| {
            let ground = ground.get().unwrap();
            velocity(ground, id, motion);
            ground.tick(chunks, &live, None, None).unwrap();
            velocity(ground, id, [0.; 3]);
        })
        .unwrap();
    record(world, step);
}

fn claim(world: &World, view: &View, slot: &roster::Slot, controlled: bool, step: &str) {
    let expected = record(world, step);
    let before = world.drops(EAST, 0);
    let mut queue = before.items.values().collect::<Vec<_>>();
    queue.sort_unstable_by_key(|item| pickup::order(item));
    let inventory = if controlled {
        let mut inventory = empty();
        for entity in queue.iter() {
            let want = entity.id();
            let controls: PlayerControls = Arc::new(move |_, event| {
                let PlayerControl::PickupItem { item, .. } = event else {
                    panic!()
                };
                assert_eq!(item.id(), want);
                ControlReply::default()
            });
            let mut request = attempt(entity, inventory);
            request.area = area(POS);
            inventory = world
                .pick_up_controlled(view, slot, request, &controls)
                .unwrap()
                .0;
        }
        inventory
    } else {
        world.pick_up(view, slot, area(POS), empty(), 0).unwrap()
    };
    let actual = inventory
        .into_iter()
        .flatten()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    let expected = expected
        .into_iter()
        .map(|id| format!("minecraft:{}", NAMES[id as usize - 1]))
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
    let after = world.drops(EAST, before.sequence);
    assert!(after.items.is_empty());
    assert_eq!(
        after.collected,
        queue
            .into_iter()
            .map(|entity| (entity.id(), slot.id, 1))
            .collect::<Vec<_>>()
    );
    assert!(
        world
            .ground
            .get()
            .unwrap()
            .saved_entities(None, |_, _, _| panic!("removed item"))
            .is_ok()
    );
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn moved_items_follow_moonrise_live_and_reloaded_section_order() {
    for (controlled, reopen) in [(false, false), (true, false), (false, true), (true, true)] {
        let directory = tempfile::tempdir().unwrap();
        let (world, executor) = open(directory.path());
        let west = world.watch(WEST).unwrap().0;
        let east = world.watch(EAST).unwrap().0;
        let slot = player(&world, &Roster::default(), "Visitor");
        slot.move_to(EAST).unwrap();
        let ground = world.ground.clone();
        world
            .call(EAST, move |_| {
                let ground = ground.get().unwrap();
                let drops = NAMES
                    .iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let x = if i == 0 { 15.875 } else { 16.125 };
                        let y = if i == 1 { 79.875 } else { 80.125 };
                        hovering(ground, [x, y, 8.5], Item::new(name, 1).unwrap())
                    })
                    .collect();
                ground.publish(drops);
            })
            .unwrap();
        record(&world, "initial");
        transfer(&world, 1, [0.25, 0., 0.], "cross");
        transfer(&world, 2, [0., 0.25, 0.], "rise");
        transfer(&world, 3, [0.375, 0., 0.], "within");
        for (id, step) in [(4, "remove_middle"), (3, "remove_first")] {
            let items = world.drops(EAST, 0).items;
            let entity = items
                .values()
                .find(|item| label(item.uuid()) == id)
                .unwrap();
            let controls: PlayerControls = Arc::new(|_, _| ControlReply::default());
            world
                .pick_up_controlled(&east, &slot, attempt(entity, empty()), &controls)
                .unwrap();
            record(&world, step);
        }
        transfer(&world, 5, [0., -0.25, 0.], "descend");
        transfer(&world, 5, [0., 0.25, 0.], "return_vertical");
        transfer(&world, 1, [-0.25, 0., 0.], "leave");
        transfer(&world, 1, [0.25, 0., 0.], "return_horizontal");
        if !controlled && !reopen {
            let distant = world.watch(ChunkPos::new(97, 0)).unwrap().0;
            let bridge = (-3..=3)
                .map(|z| ChunkPos::new(49, z * 16))
                .collect::<Vec<_>>();
            let live = &world.live;
            assert_ne!(live.owner(EAST), live.owner(distant.center));
            for &cell in &bridge {
                live.load(cell).unwrap();
            }
            until("owners did not merge", || {
                live.owner(EAST) == live.owner(distant.center)
            });
            record(&world, "return_horizontal");
            for cell in bridge {
                live.unload(cell).unwrap();
            }
            until("owners did not split", || {
                live.owner(EAST) != live.owner(distant.center)
            });
            record(&world, "return_horizontal");
        }
        // An observer leaving does not recreate the resident entities.
        let outside = world.watch(ChunkPos::new(6, 0)).unwrap().0;
        drop((west, east));
        // The current owner tick may already have pruned its watchers.
        until("old chunk stayed watched", || {
            world
                .call(outside.center, |chunks| !chunks.contains_key(&EAST))
                .unwrap()
        });
        let view = world.watch(EAST).unwrap().0;
        record(&world, "return_horizontal");
        if !reopen {
            claim(&world, &view, &slot, controlled, "return_horizontal");
        }
        drop((outside, view, slot));
        executor.shutdown().unwrap();
        world.save_ground().unwrap();
        drop(world);
        if reopen {
            let (world, executor) = open(directory.path());
            let view = world.watch(EAST).unwrap().0;
            let slot = player(&world, &Roster::default(), "Visitor");
            slot.move_to(EAST).unwrap();
            claim(&world, &view, &slot, controlled, "reopen");
            drop((slot, view));
            executor.shutdown().unwrap();
        }
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn merge_discards_swap_chunk_slots_in_actual_discard_order() {
    let directory = tempfile::tempdir().unwrap();
    let (world, executor) = open(directory.path());
    let view = world.watch(EAST).unwrap().0;
    let ground = world.ground.clone();
    let pos = [16.125, 80.125, 8.5];
    world
        .call(EAST, move |_| {
            let ground = ground.get().unwrap();
            let items = [
                diamonds(2),
                diamonds(1),
                diamonds(10),
                Item::new("book", 1).unwrap(),
                Item::new("coal", 1).unwrap(),
            ];
            ground.publish(
                items
                    .into_iter()
                    .map(|item| hovering(ground, pos, item))
                    .collect(),
            );
        })
        .unwrap();
    until("items did not merge", || {
        world.drops(EAST, 0).items.len() == 3
    });
    let current = world.drops(EAST, 0);
    assert_eq!(current.items[&(FIRST_ID + 2)].item(), Some(&diamonds(13)));
    // First 1 consumes 2, then 3 consumes 1. Removing the same IDs in
    // sorted order would incorrectly place 5 before 4 in the saved array.
    let mut order = Vec::new();
    world
        .ground
        .get()
        .unwrap()
        .saved_entities(None, |_, uuid, _| {
            order.push(label(uuid));
            Ok(())
        })
        .unwrap();
    assert_eq!(order, [4, 5, 3]);
    drop(view);
    executor.shutdown().unwrap();
}
