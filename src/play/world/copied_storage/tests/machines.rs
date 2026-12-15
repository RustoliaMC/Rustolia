use super::*;
use crate::brewing::{Brewing, BrewingStand, STAND, VANILLA_BREWING};
use crate::furnace::{Furnace, FurnaceKind, Furnaces, VANILLA_FURNACES};
use crate::tick::Action;

const OVEN: i32 = -15;
const BREWER: i32 = -14;
const LOCKED: [i32; 2] = [-13, -12];
const MALFORMED: [i32; 2] = [-11, -10];
const DUPLICATE: [i32; 2] = [-9, -7];

fn at(x: i32) -> [i32; 3] {
    [x, 64, 8]
}

fn stocked(cooking: &Furnaces, brewing: &Brewing) -> (Furnace, BrewingStand) {
    let registry = registry();
    let item = |id| Some(Item::new(id, 1).unwrap());
    let mut oven = Furnace::new(FurnaceKind::Furnace);
    oven.set_slots(&[item("sand"), item("coal"), None], cooking, &registry)
        .unwrap();
    let mut potion = Item::new("potion", 1).unwrap();
    potion.set_potion("awkward", &registry).unwrap();
    let mut stand = BrewingStand::default();
    stand
        .set_slots(
            &[
                Some(potion),
                None,
                None,
                item("sugar"),
                item("blaze_powder"),
            ],
            brewing,
            &registry,
        )
        .unwrap();
    (oven, stand)
}

fn seed(path: &Path, cooking: &Furnaces, brewing: &Brewing) {
    let registry = registry();
    let (mut oven, mut stand) = stocked(cooking, brewing);
    // Five ticks remain for both machines. Their lit and bottle flags
    // already match, so the whole section and its light must survive.
    for _ in 0..195 {
        oven.tick(cooking);
    }
    for _ in 0..396 {
        stand.tick(brewing);
    }
    let mut chunk = read(path, WEST);
    for [x, bx] in [LOCKED, MALFORMED, DUPLICATE, [OVEN, BREWER]] {
        let state = BlockState::new("minecraft:furnace")
            .with_property("facing", "north")
            .with_property("lit", "true");
        chunk.set_block(x, 64, 8, state).unwrap();
        chunk.set_furnace(x, 64, 8, &oven, &registry).unwrap();
        let state = BlockState::new(STAND)
            .with_property("has_bottle_0", "true")
            .with_property("has_bottle_1", "false")
            .with_property("has_bottle_2", "false");
        chunk.set_block(bx, 64, 8, state).unwrap();
        chunk
            .set_brewing_stand(bx, 64, 8, &stand, &registry)
            .unwrap();
    }
    let mut fields = with_fixture_fields(chunk);
    for x in [OVEN, BREWER] {
        entity(&mut fields, at(x)).insert("fixture:sentinel", Tag::Long(111));
    }
    for x in LOCKED {
        entity(&mut fields, at(x)).insert("lock", Tag::Compound(Compound::new()));
    }
    entity(&mut fields, at(MALFORMED[0])).insert("cooking_time_spent", Tag::Int(-1));
    entity(&mut fields, at(MALFORMED[1])).insert("BrewTime", Tag::String("five".into()));
    for x in DUPLICATE {
        let mut duplicate = entity(&mut fields, at(x)).clone();
        // Java folds a foreign X into the local chunk. Cover both an
        // exact duplicate and one visible only after this conversion.
        if x == DUPLICATE[1] {
            duplicate.insert("x", Tag::Int(x + 16));
        }
        let Some(Tag::List(entities)) = fields.get_mut("block_entities") else {
            panic!()
        };
        entities.push(Tag::Compound(duplicate));
    }
    write(path, WEST, &fields);
}

// Exclude only the changing timers, slots and recipe ledger. This also
// compares every rejected entity in place, including both duplicate rows.
fn unchanged(chunk: &ChunkData) -> Compound {
    let mut fields = chunk.to_nbt();
    let oven = entity(&mut fields, at(OVEN));
    for key in [
        "Items",
        "RecipesUsed",
        "lit_time_remaining",
        "cooking_time_spent",
    ] {
        oven.remove(key);
    }
    let stand = entity(&mut fields, at(BREWER));
    stand.remove("Items");
    stand.remove("BrewTime");
    fields
}

// Resume and pause from the owner so no wall-clock sleeps determine how
// many machine ticks occur before an inventory commit or checkpoint.
fn advance(world: &World, count: i64) {
    let live = world.live.clone();
    world
        .call(WEST, move |_| {
            let control = live.control(WEST).unwrap();
            assert!(control.is_frozen());
            control.post(Action::Play).unwrap();
            live.schedule(WEST, count, None, move |_, _| {
                control.post(Action::Pause).unwrap();
            })
            .unwrap();
        })
        .unwrap();
    for _ in 0..=count {
        world.call(WEST, |_| ()).unwrap();
    }
    assert!(world.live.control(WEST).unwrap().is_frozen());
}

fn open(
    fixture: &Fixture,
    ovens: &Arc<Furnaces>,
    stands: &Arc<Brewing>,
) -> io::Result<(World, Executor, View)> {
    let (world, executor, view) = fixture.open();
    world
        .live
        .control(WEST)
        .unwrap()
        .post(Action::Pause)
        .unwrap();
    world.call(WEST, |_| ())?;
    world.call(WEST, |_| ())?;
    world.install_ground(
        &fixture.root,
        registry(),
        Default::default(),
        Default::default(),
    )?;
    world.install_cooking(ovens.clone());
    world.install_brewing(stands.clone());
    Ok((world, executor, view))
}

#[test]
#[ignore = "requires vanilla registry, furnace and brewing snapshots"]
fn copied_machine_timers_survive_unload_and_restart_beside_rejected_entities() -> io::Result<()> {
    let registry = registry();
    let ovens = Arc::new(Furnaces::load(VANILLA_FURNACES, &registry)?);
    let stands = Arc::new(Brewing::load(VANILLA_BREWING, &registry)?);
    let fixture = Fixture::new(|dir| seed(dir, &ovens, &stands));
    let original = region_bytes(&fixture.original);
    let protected = unchanged(&read(&fixture.original, WEST));
    let timers = |chunk: &ChunkData| {
        let oven = chunk.furnace(OVEN, 64, 8, &registry).unwrap();
        let stand = chunk.brewing_stand(BREWER, 64, 8, &registry).unwrap();
        [oven.data()[2], stand.data()[0]]
    };
    let (world, executor, view) = open(&fixture, &ovens, &stands)?;
    let initial = view.chunk(WEST).unwrap();
    assert_eq!(timers(&initial), [195, 5]);
    advance(&world, 1);
    for pair in [LOCKED, MALFORMED, DUPLICATE] {
        for (x, slots) in pair.into_iter().zip([3, 5]) {
            assert!(world.storage_snapshot(&view, at(x))?.is_none());
            let current = view.chunk(WEST).unwrap();
            assert!(
                world
                    .write_container(&view, at(x), current, vec![None; slots], false)?
                    .is_none()
            );
        }
    }
    // Dirty timers may drift past a menu snapshot. Accepted edits must
    // retain that progress, and stale slots must not undo the edit.
    for (x, index, fuel) in [(OVEN, 1, "coal"), (BREWER, 4, "blaze_powder")] {
        let snapshot = world.storage_snapshot(&view, at(x))?.unwrap();
        let mut slots = if x == OVEN {
            snapshot.furnace(x, 64, 8, &registry)?.slots().to_vec()
        } else {
            snapshot
                .brewing_stand(x, 64, 8, &registry)?
                .slots()
                .to_vec()
        };
        let previous = slots.clone();
        slots[index] = Some(Item::new(fuel, 1)?);
        let (updated, _) = world
            .write_container(&view, at(x), initial.clone(), slots, false)?
            .unwrap();
        assert_eq!(timers(&updated), [196, 4]);
        assert!(
            world
                .write_container(&view, at(x), snapshot, previous, false)?
                .is_none()
        );
    }
    advance(&world, 1);
    assert_eq!(timers(&view.chunk(WEST).unwrap()), [197, 3]);
    let nearby = ChunkPos::new(-4, 0);
    let (other, _) = world.watch(nearby)?;
    drop(view);
    assert!(world.call(nearby, |chunks| !chunks.contains_key(&WEST))?);
    assert_eq!(timers(&read(&fixture.directory, WEST)), [196, 4]);
    let (view, _) = world.watch(WEST)?;
    assert_eq!(timers(&view.chunk(WEST).unwrap()), [197, 3]);
    advance(&world, 1);
    drop((other, view));
    executor.shutdown().unwrap();
    world.save_chunks()?;
    drop(world);
    let saved = read(&fixture.directory, WEST);
    assert_eq!(timers(&saved), [198, 2]);
    assert_eq!(unchanged(&saved), protected);

    let (world, executor, view) = open(&fixture, &ovens, &stands)?;
    assert_eq!(timers(&view.chunk(WEST).unwrap()), [198, 2]);
    advance(&world, 2);
    let finished = view.chunk(WEST).unwrap();
    let oven = finished.furnace(OVEN, 64, 8, &registry)?;
    assert_eq!(oven.data(), [1401, 1600, 0, 200]);
    assert_eq!(
        oven.slots(),
        &[
            None,
            Some(Item::new("coal", 1)?),
            Some(Item::new("glass", 1)?)
        ]
    );
    assert_eq!(oven.recipes_used().get("minecraft:glass"), Some(&1));
    let stand = finished.brewing_stand(BREWER, 64, 8, &registry)?;
    assert_eq!(stand.data(), [0, 19, 400, 20]);
    assert_eq!(
        stand.slots()[0].as_ref().unwrap().potion().as_deref(),
        Some("minecraft:swiftness")
    );
    assert!(stand.slots()[3].is_none());
    assert_eq!(stand.slots()[4], Some(Item::new("blaze_powder", 1)?));
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks()?;
    assert_eq!(read(&fixture.directory, WEST).into_nbt(), finished.to_nbt());
    assert_eq!(unchanged(&finished), protected);
    assert_eq!(region_bytes(&fixture.original), original);
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry, furnace and brewing snapshots"]
fn copied_bare_machine_defaults_expand_on_activation_and_reopen() -> io::Result<()> {
    let registry = registry();
    let ovens = Arc::new(Furnaces::load(VANILLA_FURNACES, &registry)?);
    let stands = Arc::new(Brewing::load(VANILLA_BREWING, &registry)?);
    let (oven, stand) = stocked(&ovens, &stands);
    let fixture = Fixture::new(|dir| {
        let mut chunk = read(dir, WEST);
        let furnace = BlockState::new("minecraft:furnace");
        chunk.set_block(OVEN, 64, 8, furnace.clone()).unwrap();
        chunk.set_furnace(OVEN, 64, 8, &oven, &registry).unwrap();
        chunk
            .set_block(BREWER, 64, 8, BlockState::new(STAND))
            .unwrap();
        chunk
            .set_brewing_stand(BREWER, 64, 8, &stand, &registry)
            .unwrap();
        // A partial property compound is not the canonical bare default.
        chunk
            .set_block(-13, 64, 8, furnace.with_property("lit", "false"))
            .unwrap();
        chunk.set_furnace(-13, 64, 8, &oven, &registry).unwrap();
        write(dir, WEST, &with_fixture_fields(chunk));
    });
    let (world, executor, view) = open(&fixture, &ovens, &stands)?;
    for x in [OVEN, BREWER] {
        assert!(view.block(at(x)).unwrap().properties().is_none());
        assert!(world.storage_snapshot(&view, at(x))?.is_some());
    }
    assert!(world.storage_snapshot(&view, at(-13))?.is_none());
    advance(&world, 1);
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks()?;
    drop(world);
    let saved = read(&fixture.directory, WEST);
    let before = read(&fixture.original, WEST).into_nbt();
    assert_eq!(saved.to_nbt().get("Heightmaps"), before.get("Heightmaps"));
    assert_eq!(saved.furnace(-13, 64, 8, &registry)?, oven);
    assert_eq!(
        saved.furnace(OVEN, 64, 8, &registry)?.data(),
        [1600, 1600, 1, 200]
    );
    assert_eq!(
        saved.brewing_stand(BREWER, 64, 8, &registry)?.data(),
        [400, 19, 400, 20]
    );
    let (world, executor, view) = open(&fixture, &ovens, &stands)?;
    let active = view.block(at(OVEN)).unwrap();
    assert_eq!(*active.property("facing").unwrap(), "north");
    assert_eq!(*active.property("lit").unwrap(), "true");
    assert_eq!(
        *view
            .block(at(BREWER))
            .unwrap()
            .property("has_bottle_0")
            .unwrap(),
        "true"
    );
    assert!(world.storage_snapshot(&view, at(OVEN))?.is_some());
    assert!(world.storage_snapshot(&view, at(BREWER))?.is_some());
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
