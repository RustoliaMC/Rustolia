//! Blocked TreeGrower captures, including observers across the chunk seam.
use super::super::comparisons::{canvas, take};
use super::*;
use crate::nbt::Tag;
use crate::random::LegacyRandomSource;
use crate::registry::VANILLA_SNAPSHOT;

const ROOT: Pos = [47, 64, 47];

fn put(chunks: &Chunks, pos @ [x, y, z]: Pos, state: BlockState) {
    let mut data = chunks[&cell(pos)].chunk.write().unwrap();
    Arc::make_mut(&mut data).set_block(x, y, z, state).unwrap();
}

fn pending(chunks: &Chunks, keys: &[ChunkPos], mut watchers: HashSet<Pos>) -> Vec<(i64, Pos, i32)> {
    let mut ticks = Vec::new();
    for key in keys {
        let data = chunks[key].chunk.read().unwrap();
        for (index, entry) in data.block_ticks().unwrap().iter().enumerate() {
            let Tag::Compound(fields) = entry else {
                panic!()
            };
            assert!(
                matches!(fields.get("i"), Some(Tag::String(id)) if *id == "minecraft:observer")
            );
            let int = |key: &str| match fields.get(key) {
                Some(Tag::Int(n)) => *n,
                _ => panic!("missing {key}"),
            };
            let pos = ["x", "y", "z"].map(int);
            assert_eq!(cell(pos), *key);
            assert!(
                watchers.remove(&pos),
                "unexpected or duplicate observer at {pos:?}"
            );
            assert_eq!(int("p"), 0);
            let order = chunks[key].circuit.tick_order(index);
            ticks.push((order, pos, int("t")));
        }
    }
    ticks.sort_unstable_by_key(|t| t.0);
    assert!(ticks.windows(2).all(|pair| pair[0].0 < pair[1].0));
    ticks
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn restored_sapling_observer_notifications_match_canvas() -> io::Result<()> {
    let trace = canvas(
        "parity/redstone/TreeObserver.gradle",
        ":canvas-server:rustoliaTreeObserver",
    )?;
    let (tx, rx) = mpsc::channel();
    let veto = Arc::new(AtomicBool::new(false));
    let cancel = veto.clone();
    let settings = PlaySettings {
        growth_events: Some(Arc::new(move |event| {
            tx.send((event.player, event.changes.clone())).unwrap();
            (!cancel.load(Ordering::Relaxed)).then_some(event.changes)
        })),
        ..Default::default()
    };
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (_view, _) = world.watch(CENTER)?;
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    let circuit = world.circuit.clone();
    // The whole trace is one owner task so no live tick consumes a pending pulse.
    let result = world.call(CENTER, move |chunks| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> io::Result<()> {
            let sim = residents.get().unwrap();
            let ground = ground.get().unwrap();
            let power = circuit.get().unwrap();
            let keys = [
                ChunkPos::new(2, 2),
                ChunkPos::new(2, 3),
                ChunkPos::new(3, 2),
                ChunkPos::new(3, 3),
            ];
            let initial = keys.map(|key| chunks[&key].chunk.read().unwrap().clone());
            let mut cases = Vec::new();
            // Java advances naturally. Replay the same square via the
            // player's deferred approval path as well.
            let square = trace
                .lines()
                .find(|line| line.starts_with("case square "))
                .unwrap();
            for (line, fertilizing) in trace
                .lines()
                .map(|line| (line, false))
                .chain([(square, true)])
            {
                let mut fields = line.split_ascii_whitespace();
                assert_eq!(fields.next(), Some("case"));
                let id = fields.next().unwrap();
                cases.push(id);
                let count: usize = take(&mut fields);
                let powered: bool = take(&mut fields);
                let toward: bool = take(&mut fields);
                let same_y: bool = take(&mut fields);
                let flags: i32 = take(&mut fields);
                let notifications: usize = take(&mut fields);
                let ticks: usize = take(&mut fields);
                let delay: i32 = take(&mut fields);
                let expected_order = fields.next().unwrap();
                assert_eq!(fields.next(), None);
                for (key, snapshot) in keys.into_iter().zip(&initial) {
                    let loaded = chunks.get_mut(&key).unwrap();
                    loaded.replace(snapshot.clone());
                    loaded.circuit = Default::default();
                }
                let square = id == "square";
                let species = if square {
                    "minecraft:dark_oak_sapling"
                } else {
                    "minecraft:birch_sapling"
                };
                let mut original = Vec::new();
                let mut watchers = HashSet::new();
                put(chunks, [47, 66, 47], BlockState::new("minecraft:stone"));
                for i in 0..if square { 4 } else { 1 } {
                    let pos @ [x, y, z] = [47 + i % 2, 64, 47 + i / 2];
                    let state =
                        BlockState::new(species).with_property("stage", (1 - i % 2).to_string());
                    put(chunks, pos, state.clone());
                    original.push((pos, state));
                    let east = !square || i % 2 == 1;
                    let watch = [if east { x + 1 } else { x - 1 }, y, z];
                    watchers.insert(watch);
                    let facing = if east == toward { "west" } else { "east" };
                    put(
                        chunks,
                        watch,
                        BlockState::new("minecraft:observer")
                            .with_property("facing", facing)
                            .with_property("powered", powered.to_string()),
                    );
                    if id == "pending" {
                        chunks.get_mut(&cell(watch)).unwrap().schedule(
                            watch,
                            "minecraft:observer",
                            7,
                            0,
                            power,
                        )?;
                    }
                }
                // The live event API permits neither a new position nor arbitrary
                // Bukkit update flags. Replay those two probes at placement only.
                let known_shape = flags & 16 != 0;
                let substitution = !same_y || known_shape;
                veto.store(id == "cancelled" || substitution, Ordering::Relaxed);
                let mut patch = Patch::new(sim, chunks, ground);
                if fertilizing {
                    patch.fertilizing = true;
                    // Seed 1 wins the dark oak bone meal roll after canGrow.
                    assert!(saplings::bonemeal(
                        &mut patch,
                        ROOT,
                        &original[0].1,
                        &mut LegacyRandomSource::new(1),
                    )?);
                    assert!(rx.try_recv().is_err());
                    assert!(patch.approve_fertilization(chunks, ROOT, [7; 16])?);
                } else {
                    saplings::advance(
                        &mut patch,
                        ROOT,
                        &original[0].1,
                        &mut LegacyRandomSource::new(0),
                    )?;
                }
                let (player, changes) = rx.try_recv().unwrap();
                assert_eq!(player, fertilizing.then_some([7; 16]));
                assert_eq!(changes.len(), count, "{line}");
                assert_eq!(changes, original, "{line}");
                if substitution {
                    let trigger_y = if same_y { 64 } else { 63 };
                    patch.place_capture(changes, (!known_shape).then_some(trigger_y))?;
                }
                assert!(patch.batch.edits.is_empty(), "{line}");
                assert_eq!(
                    patch.batch.restored_shapes.len(),
                    if known_shape { 0 } else { notifications },
                    "{line}"
                );
                patch
                    .finish(chunks)?
                    .publish(sim, chunks, ground, None, None)?;
                power.flush_container_changes(chunks, ground)?;
                let mut actual = pending(chunks, &keys, watchers);
                if id == "pending" {
                    assert_eq!(actual.pop().map(|t| t.2), Some(7));
                }
                assert_eq!(actual.len(), ticks, "{line}");
                assert_eq!(actual.first().map_or(-1, |t| t.2), delay, "{line}");
                assert!(actual.iter().all(|t| t.2 == delay), "{line}");
                let order = actual
                    .iter()
                    .map(|(_, [x, y, z], _)| format!("{x},{y},{z}"))
                    .collect::<Vec<_>>()
                    .join(";");
                assert_eq!(
                    if order.is_empty() { "-" } else { &order },
                    expected_order,
                    "{line}"
                );
            }
            assert_eq!(
                cases,
                [
                    "single",
                    "square",
                    "above",
                    "known_shape",
                    "cancelled",
                    "powered",
                    "away",
                    "pending",
                    "square"
                ]
            );
            Ok(())
        }))
    })?;
    executor.shutdown().unwrap();
    result.unwrap_or_else(|error| std::panic::resume_unwind(error))
}
