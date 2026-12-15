use super::*;
use crate::gamerules::SavedRules;
use crate::nbt::Tag;
use crate::registry::VANILLA_SNAPSHOT;
use crate::tick::Action;

fn open(dir: &TestDir) -> io::Result<(World, Executor, View, mpsc::Receiver<RedstoneEvent>)> {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(&dir.0, TickRate::new(100.).unwrap())?;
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
    let (send, events) = mpsc::channel();
    let release: RedstoneEvents = Arc::new(move |event| {
        // Stop the next pass so the successor retains its exact delay.
        let control = event.owner.control(CENTER).unwrap();
        control.post(Action::Pause).unwrap();
        let current = event.new_current;
        send.send(event).unwrap();
        current
    });
    world.install_circuit(false, 1_000_000, Some(release));
    let roster = Roster::default();
    world.install_mobs(
        &dir.0,
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;

    Ok((world, executor, view, events))
}

fn drive(world: &World, entries: [([i32; 3], BlockState, i32); 4]) -> io::Result<()> {
    let circuit = world.circuit.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let loaded = chunks.get_mut(&CENTER).unwrap();
        {
            let mut data = loaded.chunk.write().unwrap();
            let chunk = Arc::make_mut(&mut data);
            for ([x, y, z], state, _) in &entries {
                if *state.name() == "minecraft:fire" {
                    chunk
                        .set_block(*x, *y - 1, *z, BlockState::new("minecraft:stone"))
                        .unwrap();
                }
                chunk.set_block(*x, *y, *z, state.clone()).unwrap();
            }
        }
        let power = circuit.get().unwrap();
        for (pos, state, priority) in entries {
            loaded.schedule(pos, &state.name().to_string_lossy(), 1, priority, power)?;
        }
        Ok(())
    })??;
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;

    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_and_leaf_ticks_interleave_with_button_release() -> io::Result<()> {
    const FIRE: [i32; 3] = [37, 64, 37];
    const FIRST: [i32; 3] = [42, 65, 37];
    const BUTTON: [i32; 3] = [37, 64, 42];
    const LAST: [i32; 3] = [42, 65, 42];

    let dir = TestDir::new();
    let (world, executor, view, events) = open(&dir)?;
    let base = |name: &str| {
        let registry = world.registry.as_ref().unwrap();
        let id = registry.default_block_state(name).unwrap();
        let state = registry.block_state(id).unwrap();
        state
            .pairs()
            .fold(BlockState::new(name), |s, (k, v)| s.with_property(k, v))
    };
    let leaf = base("minecraft:oak_leaves").with_property("distance", "1");
    let button = base("minecraft:oak_button")
        .with_property("face", "floor")
        .with_property("powered", "true");
    let fire = base("minecraft:fire").with_property("age", "15");
    // All four are due together. Fire has highest priority, then the
    // first leaf and button tie in insertion order, then the last leaf.
    let entries = [
        (LAST, leaf.clone(), 1),
        (FIRST, leaf.clone(), 0),
        (BUTTON, button.clone(), 0),
        (FIRE, fire, -1),
    ];
    drive(&world, entries)?;
    let event = events.try_recv().unwrap();
    assert_eq!(
        (event.pos, event.old_current, event.new_current),
        (BUTTON, 15, 0)
    );
    let during = |[x, y, z]: [i32; 3]| event.chunk.block(x, y, z).unwrap();
    let distant = leaf.clone().with_property("distance", "7");
    assert_eq!(during(FIRE), &BlockState::new("minecraft:air"));
    assert_eq!(during(FIRST), &distant);
    assert_eq!(during(BUTTON), &button);
    assert_eq!(during(LAST), &leaf);
    assert_eq!(view.block(LAST), Some(distant));
    assert_eq!(
        view.block(BUTTON),
        Some(button.with_property("powered", "false"))
    );
    let order: Vec<_> = view.changes()?.map(|c| c.pos).collect();
    assert_eq!(order, [FIRE, FIRST, BUTTON, LAST]);
    let snapshot = view.chunk(CENTER).unwrap();
    let [Tag::Compound(tick)] = snapshot.block_ticks().unwrap() else {
        panic!("expected only the fire successor");
    };
    assert_eq!(tick.get("i"), Some(&Tag::String("minecraft:fire".into())));
    assert!(matches!(tick.get("t"), Some(Tag::Int(30..=39))));
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

const LEFT: [i32; 3] = [36, 65, 39];
const RIGHT: [i32; 3] = [41, 65, 39];
const LEFT_LEAF: [i32; 3] = [37, 65, 39];
const RIGHT_LEAF: [i32; 3] = [42, 65, 39];

fn observer_entries(mask: u8) -> [([i32; 3], BlockState, i32); 4] {
    let observer = BlockState::new("minecraft:observer")
        .with_property("facing", "east")
        .with_property("powered", "true");
    let leaf = BlockState::new("minecraft:oak_leaves")
        .with_property("distance", "1")
        .with_property("persistent", "false")
        .with_property("waterlogged", "false");
    let mut entries = [
        (LEFT, observer.clone(), 0),
        (LEFT_LEAF, leaf.clone(), 0),
        (RIGHT, observer, 0),
        (RIGHT_LEAF, leaf, 0),
    ];
    if mask & 1 != 0 {
        entries.swap(0, 1);
    }
    if mask & 2 != 0 {
        entries.swap(2, 3);
    }
    entries
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn only_leaf_change_after_observer_falling_edge_retriggers() -> io::Result<()> {
    let dir = TestDir::new();
    let (world, executor, view, events) = open(&dir)?;
    // Equal deadline and priority. LEFT sees its leaf while powered.
    // RIGHT has already fallen when its leaf sends the shape change.
    drive(&world, observer_entries(1))?;
    let changes: Vec<_> = view.changes()?.map(|c| c.pos).collect();
    assert_eq!(changes, [LEFT_LEAF, LEFT, RIGHT, RIGHT_LEAF]);
    let edges: Vec<_> = events
        .try_iter()
        .map(|e| (e.pos, e.old_current, e.new_current))
        .collect();
    assert_eq!(edges, [(LEFT, 15, 0), (RIGHT, 15, 0)]);
    let snapshot = view.chunk(CENTER).unwrap();
    // Both falling edges send a shape update back to the adjacent
    // leaf. Only the later leaf change starts a fresh observer pulse.
    let queued = snapshot.block_ticks().unwrap();
    let expected = [
        (LEFT_LEAF, "minecraft:oak_leaves", 1),
        (RIGHT_LEAF, "minecraft:oak_leaves", 1),
        (RIGHT, "minecraft:observer", 2),
    ];
    assert_eq!(queued.len(), expected.len(), "{queued:?}");
    for (entry, ([x, y, z], name, delay)) in queued.iter().zip(expected) {
        let Tag::Compound(tick) = entry else {
            panic!("expected SavedTick")
        };
        assert_eq!(tick.get("i"), Some(&Tag::String(name.into())), "{queued:?}");
        for (key, n) in [("x", x), ("y", y), ("z", z), ("t", delay), ("p", 0)] {
            assert_eq!(tick.get(key), Some(&Tag::Int(n)), "{queued:?}");
        }
    }
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn mixed_leaf_observer_deadlines_match_canvas() -> io::Result<()> {
    use crate::chunk_wire::ChunkIds;
    use std::fmt::Write;

    let expected = farming::comparisons::canvas(
        "parity/redstone/MixedTicks.gradle",
        ":canvas-server:rustoliaMixedTicks",
    )?;
    let mut actual = String::new();
    let mut counts = [0; 3];
    for mask in 0..4 {
        let dir = TestDir::new();
        let (world, executor, view, events) = open(&dir)?;
        let registry = world.registry.as_ref().unwrap();
        drive(&world, observer_entries(mask))?;
        writeln!(actual, "case {mask}").unwrap();
        for change in view.changes()? {
            let [x, y, z] = change.pos;
            assert_eq!((y, z), (65, 39));
            let id = registry.block_id(&change.state).unwrap();
            writeln!(actual, "write {x} {id}").unwrap();
            counts[0] += 1;
        }
        for edge in events.try_iter() {
            // The watched leaf must have the same distance at the instant
            // each listener runs, even when the final states are identical.
            let [x, y, z] = edge.pos;
            assert_eq!((y, z), (65, 39));
            let watched = edge.chunk.block(x + 1, y, z).unwrap();
            let id = registry.block_id(watched).unwrap();
            writeln!(
                actual,
                "edge {x} {} {} {id}",
                edge.old_current, edge.new_current
            )
            .unwrap();
            counts[1] += 1;
        }
        let snapshot = view.chunk(CENTER).unwrap();
        for entry in snapshot.block_ticks().unwrap() {
            let Tag::Compound(tick) = entry else {
                panic!("expected SavedTick")
            };
            let Some(Tag::String(name)) = tick.get("i") else {
                panic!("missing block")
            };
            let int = |key| match tick.get(key) {
                Some(Tag::Int(n)) => *n,
                _ => panic!("missing {key}"),
            };
            assert_eq!((int("y"), int("z")), (65, 39));
            writeln!(
                actual,
                "pending {} {} {} {}",
                int("x"),
                name.to_string_lossy(),
                int("t"),
                int("p")
            )
            .unwrap();
            counts[2] += 1;
        }
        drop(view);
        executor.shutdown().unwrap();
    }
    assert_eq!(actual, expected);
    assert_eq!(counts, [16, 8, 12]);
    Ok(())
}
