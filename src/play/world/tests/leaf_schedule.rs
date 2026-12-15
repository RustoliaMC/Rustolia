use super::*;
use crate::gamerules::SavedRules;
use crate::nbt::Tag;
use crate::registry::VANILLA_SNAPSHOT;
use crate::tick::Action;

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn cross_chunk_leaf_tick_survives_restart_and_drains_once() -> io::Result<()> {
    const EAST: ChunkPos = ChunkPos::new(3, 2);
    const LOG: [i32; 3] = [47, 67, 40];
    const LEAF: [i32; 3] = [48, 67, 40];
    let leaf = |distance| {
        BlockState::new("minecraft:oak_leaves")
            .with_property("distance", distance)
            .with_property("persistent", "false")
            .with_property("waterlogged", "false")
    };
    let dir = TestDir::new();
    {
        let save = Save::open(&dir.0)?;
        let mut rules = SavedRules::open_disposable(&dir.0)?;
        rules.values.random_tick_speed = 0;
        rules.save()?;
        let log = BlockState::new("minecraft:oak_log").with_property("axis", "y");
        for (key, [x, y, z], state) in [(CENTER, LOG, log), (EAST, LEAF, leaf("1"))] {
            let mut chunk = crate::storage::flat_chunk(key);
            chunk.set_block(x, y, z, state).unwrap();
            save.write(&chunk)?;
        }
    }

    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let roster = Roster::default();
    let open = || -> io::Result<_> {
        let (mut world, executor) = World::open(&dir.0, TickRate::default())?;
        world.registry = Some(registry.clone());
        world.install_ground(
            &dir.0,
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(&dir.0, &registry, &world, None)?);
        world.install_circuit(false, 1_000_000, None);
        world.install_mobs(
            &dir.0,
            registry.clone(),
            roster.entities(),
            &PlaySettings::default(),
            false,
        )?;
        let (view, _) = world.watch(CENTER)?;
        Ok((world, executor, view))
    };
    let queued = |chunk: &ChunkData| {
        let [x, y, z] = LEAF;
        assert_eq!(chunk.block(x, y, z), Some(&leaf("1")));
        let [Tag::Compound(tick)] = chunk.block_ticks().unwrap() else {
            panic!("expected one leaf tick in the neighboring chunk");
        };
        assert_eq!(
            tick.get("i"),
            Some(&Tag::String("minecraft:oak_leaves".into()))
        );
        for (key, value) in [("x", x), ("y", y), ("z", z), ("t", 1), ("p", 0)] {
            assert_eq!(tick.get(key), Some(&Tag::Int(value)));
        }
    };
    let disk = || RegionFile::open(&dir.0, REGION)?.read_chunk(EAST);
    {
        let (world, executor, view) = open()?;
        let control = world.live.control(CENTER).unwrap();
        control.post(Action::Pause).unwrap();
        // A pass already in progress may receive the first callback
        // before it applies the pause command.
        world.call(CENTER, |_| ())?;
        world.call(CENTER, |_| ())?;
        assert!(control.is_frozen());
        assert!(view.chunk(EAST).unwrap().block_ticks().unwrap().is_empty());
        // The edit commits on the owner while the game clock is stopped.
        assert!(world.set_block(&view, LOG, BlockState::new("minecraft:air"))?);
        queued(&view.chunk(EAST).unwrap());
        assert!(
            view.chunk(CENTER)
                .unwrap()
                .block_ticks()
                .unwrap()
                .is_empty()
        );
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks()?;
    }
    queued(&disk()?.unwrap());
    {
        let (world, executor, view) = open()?;
        // The first active pass must drain the stored delay even though
        // random ticks are disabled. No fresh edit should be necessary.
        world.call(CENTER, |_| ())?;
        assert_eq!(view.block(LOG), Some(BlockState::new("minecraft:air")));
        assert_eq!(view.block(LEAF), Some(leaf("7")));
        assert!(view.chunk(EAST).unwrap().block_ticks().unwrap().is_empty());
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks()?;
    }
    let saved = disk()?.unwrap();
    let [x, y, z] = LEAF;
    assert_eq!(saved.block(x, y, z), Some(&leaf("7")));
    assert!(saved.block_ticks().unwrap().is_empty());
    Ok(())
}
