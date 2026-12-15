use super::*;
use crate::gamerules::SavedRules;
use crate::registry::VANILLA_SNAPSHOT;

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn activation_repairs_saved_farm_support_without_random_ticks() -> io::Result<()> {
    let dir = TestDir::new();
    // Mature wheat is absent from the random-tick index.
    let wheat = BlockState::new("minecraft:wheat").with_property("age", "7");
    let farm = BlockState::new("minecraft:farmland").with_property("moisture", "5");
    let stem = BlockState::new("minecraft:attached_melon_stem").with_property("facing", "east");
    let melon = BlockState::new("minecraft:melon");
    {
        let save = Save::open(&dir.0)?;
        let mut rules = SavedRules::open_disposable(&dir.0)?;
        rules.values.random_tick_speed = 0;
        rules.save()?;

        // No live edits can queue neighbor checks. Each invalid plant has
        // a matching supported control four blocks to its east.
        let mut chunk = crate::storage::flat_chunk(CENTER);
        for (x, y, z, state) in [
            (35, 64, 35, wheat.clone()),
            (39, 63, 35, farm.clone()),
            (39, 64, 35, wheat.clone()),
            (35, 63, 40, farm.clone()),
            (35, 64, 40, stem.clone()),
            (39, 63, 40, farm.clone()),
            (39, 64, 40, stem.clone()),
            (40, 64, 40, melon.clone()),
            (43, 63, 35, farm.clone()),
            (43, 64, 35, BlockState::new("minecraft:stone")),
        ] {
            chunk.set_block(x, y, z, state).unwrap();
        }
        save.write(&chunk)?;
    }

    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(&dir.0, TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        &dir.0,
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let clock = time::Time::start(&dir.0, &registry, &world, None)?;
    assert_eq!(clock.rules().random_tick_speed, 0);
    world.time = Some(clock);
    let roster = Roster::default();
    world.install_mobs(
        &dir.0,
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    // The watch request installs the saved chunks at the end of the
    // owner's tick. Wait for the next simulation pass before reading them.
    world.call(CENTER, |_| ())?;
    let verify = |chunk: &ChunkData| {
        assert_eq!(
            chunk.block(35, 64, 35),
            Some(&BlockState::new("minecraft:air"))
        );
        assert_eq!(
            chunk.block(35, 64, 40),
            Some(&BlockState::new("minecraft:melon_stem").with_property("age", "7"))
        );
        assert_eq!(
            chunk.block(43, 63, 35),
            Some(&BlockState::new("minecraft:dirt"))
        );
        assert_eq!(chunk.block(39, 63, 35), Some(&farm));
        assert_eq!(chunk.block(39, 64, 35), Some(&wheat));
        assert_eq!(chunk.block(39, 64, 40), Some(&stem));
        assert_eq!(chunk.block(40, 64, 40), Some(&melon));
    };
    verify(&view.chunk(CENTER).unwrap());
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks()?;
    drop(world);
    verify(
        &RegionFile::open(&dir.0, REGION)?
            .read_chunk(CENTER)?
            .unwrap(),
    );
    Ok(())
}
