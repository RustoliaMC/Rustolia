use super::*;
use crate::loot::treasure::{ChestRoll, ChestTable, buried, dungeon};
use crate::nbt::Tag;
use crate::registry::VANILLA_SNAPSHOT;
use crate::terrain::structure::GeneratedChest;
use std::sync::Barrier;

const POS: [i32; 3] = [42, 64, 40];

fn fixture(table: ChestTable, loot_seed: i64) -> (TestDir, Arc<RegistrySnapshot>) {
    let dir = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let [x, y, z] = POS;
    let chest = GeneratedChest {
        pos: POS,
        loot_table: table.key(),
        loot_seed,
    };
    let save = Save::open(&dir.0).unwrap();
    let mut chunk = crate::storage::flat_chunk(CENTER);
    chunk
        .set_block(x, y, z, BlockState::new("minecraft:chest"))
        .unwrap();
    let mut fields = chunk.into_nbt();
    fields.insert(
        "block_entities",
        Tag::List(vec![Tag::Compound(chest.to_nbt())]),
    );
    save.write(&ChunkData::from_nbt(fields).unwrap()).unwrap();
    (dir, registry)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn racing_treasure_opens_cannot_restore_taken_loot_across_restart() {
    racing_opens(ChestTable::Buried, 424242);
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn racing_simple_dungeon_opens_preserve_only_the_remaining_book_across_restart() {
    // Canvas Treasure.java rolls Breach II and Thorns III in slots 3 and 19.
    racing_opens(ChestTable::Dungeon, -1_276_719_701_289_645_353);
}

fn racing_opens(table: ChestTable, seed: i64) {
    let (dir, registry) = fixture(table, seed);
    let pos @ [x, y, z] = POS;
    let start = || {
        let (mut world, executor) = World::open(&dir.0, TickRate::default()).unwrap();
        world.registry = Some(registry.clone());
        (world, executor)
    };
    let slots = |chunk: &ChunkData| chunk.chest(x, y, z, &registry).unwrap();
    let (world, executor) = start();
    let (mut left, _) = world.watch(CENTER).unwrap();
    let (mut right, _) = world.watch(ChunkPos::new(3, 2)).unwrap();
    let seeded = left.chunk(CENTER).unwrap();
    let grid = StorageGrid::SINGLE_CHEST;
    assert_eq!(
        grid.chest_roll(&seeded, pos).unwrap(),
        Some(ChestRoll { table, seed })
    );
    assert!(Arc::ptr_eq(&seeded, &right.chunk(CENTER).unwrap()));

    let barrier = Barrier::new(2);
    let open = |view: &mut View| {
        barrier.wait();
        world
            .unpack_loot(view, pos, seeded.clone(), None)
            .unwrap()
            .unwrap()
    };
    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| open(&mut left));
        let b = scope.spawn(|| open(&mut right));
        [a.join().unwrap(), b.join().unwrap()]
    });
    let current = left.chunk(CENTER).unwrap();
    assert_eq!(grid.chest_roll(&current, pos).unwrap(), None);
    let mut contents = slots(&current);
    let take = match table {
        ChestTable::Buried => {
            assert_eq!(contents, buried(seed).unwrap());
            contents
                .iter()
                .position(|slot| {
                    slot.as_ref()
                        .is_some_and(|item| item.id == "minecraft:heart_of_the_sea")
                })
                .unwrap()
        }
        ChestTable::Dungeon => {
            assert_eq!(contents, dungeon(seed, &registry).unwrap());
            let breach = contents[3].as_ref().unwrap();
            let thorns = contents[19].as_ref().unwrap();
            assert_eq!(breach.stored_enchantment("breach"), 2);
            assert_eq!(thorns.stored_enchantment("thorns"), 3);
            3
        }
        _ => panic!("no expected loot for race fixture {table:?}"),
    };
    assert_eq!(slots(&right.chunk(CENTER).unwrap()), contents);
    for opened in results {
        assert_eq!(slots(&opened), contents);
    }
    let mut file = RegionFile::open(&dir.0, REGION).unwrap();
    assert_eq!(slots(&file.read_chunk(CENTER).unwrap().unwrap()), contents);
    drop(file);

    // Taking the heart or first book makes any reroll of the same seed observable.
    assert_eq!(contents[take].take().unwrap().count, 1);
    assert!(contents.iter().any(Option::is_some));
    world
        .write_container(&left, pos, current, contents.clone(), false)
        .unwrap()
        .unwrap();
    let reopened = world
        .unpack_loot(&right, pos, seeded.clone(), None)
        .unwrap()
        .unwrap();
    assert_eq!(slots(&reopened), contents);
    assert_eq!(slots(&right.chunk(CENTER).unwrap()), contents);
    drop((left, right));
    executor.shutdown().unwrap();
    drop(world);

    let (world, executor) = start();
    let (viewer, _) = world.watch(CENTER).unwrap();
    assert_eq!(slots(&viewer.chunk(CENTER).unwrap()), contents);
    let reopened = world.unpack_loot(&viewer, pos, seeded, None).unwrap().unwrap();
    assert_eq!(slots(&reopened), contents);
    assert_eq!(grid.chest_roll(&reopened, pos).unwrap(), None);
    assert_eq!(slots(&viewer.chunk(CENTER).unwrap()), contents);
    drop(viewer);
    executor.shutdown().unwrap();
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn treasure_break_veto_preserves_the_first_roll_and_removal_drops_every_slot_once() {
    // Seed zero draws from the named sequence. A cancelled break that
    // silently consumed the roll would change the next successful batch.
    let (dir, registry) = fixture(ChestTable::Buried, 0);
    let (mut world, executor) = World::open(&dir.0, TickRate::default()).unwrap();
    world.registry = Some(registry.clone());
    world
        .install_ground(&dir.0, registry, Default::default(), Default::default())
        .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    world.break_events = Some(Arc::new(move |event, rewards| {
        assert!(event.owner.owns(CENTER));
        (seen.fetch_add(1, Ordering::SeqCst) > 0).then_some(rewards)
    }));
    let (view, _) = world.watch(CENTER).unwrap();
    // Service owner callbacks while keeping item physics and merging paused.
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(CENTER, |_| ()).unwrap();
    let seeded = view.chunk(CENTER).unwrap();
    let remove = || {
        let edit = events::PlayerEdit {
            expected: BlockState::new("minecraft:chest"),
            player: "Builder".into(),
            uuid: [12; 16],
            action: events::Action::Break,
        };
        world
            .modify(
                &view,
                POS,
                Some(BlockState::new("minecraft:air")),
                true,
                Some(edit),
                None,
            )
            .unwrap()
            .1
            .is_some()
    };
    assert!(!remove());
    assert!(Arc::ptr_eq(&seeded, &view.chunk(CENTER).unwrap()));
    let mut file = RegionFile::open(&dir.0, REGION).unwrap();
    let unchanged = file.read_chunk(CENTER).unwrap().unwrap();
    drop(file);
    assert_eq!(
        StorageGrid::SINGLE_CHEST
            .chest_roll(&unchanged, POS)
            .unwrap()
            .map(|r| r.seed),
        Some(0)
    );
    assert!(world.drops(CENTER, 0).items.is_empty());

    assert!(remove());
    assert_eq!(view.block(POS), Some(BlockState::new("minecraft:air")));
    assert!(
        view.chunk(CENTER)
            .unwrap()
            .block_entities()
            .unwrap()
            .is_empty()
    );
    let mut random =
        crate::random::XoroshiroRandomSource::for_sequence(0, Some(ChestTable::Buried.key()));
    let expected = crate::loot::treasure::buried_with_random(&mut random).unwrap();
    let drops = world.drops(CENTER, 0).items;
    assert!(!drops.is_empty());
    assert!(
        drops
            .values()
            .map(|d| d.item().unwrap())
            .eq(expected.iter().flatten())
    );
    assert!(!remove());
    assert!(world.unpack_loot(&view, POS, seeded, None).unwrap().is_none());
    assert_eq!(world.drops(CENTER, 0).items, drops);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    drop(view);
    executor.shutdown().unwrap();
}
