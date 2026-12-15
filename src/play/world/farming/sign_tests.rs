//! Secondary palette edits never go through the clicked block's support walk.
use super::*;
use crate::loot::{LootTables, VANILLA_LOOT};
use crate::play::{CENTER, PlaySettings, Roster};
use crate::registry::VANILLA_SNAPSHOT;

#[test]
#[ignore = "requires the vanilla registry and loot snapshots"]
fn paired_breaks_and_natural_decay_detach_signs_once() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    {
        let save = Save::open(dir.path())?;
        let mut chunk = crate::storage::flat_chunk(CENTER);
        for z in [38, 41] {
            for (y, half) in [(64, "lower"), (65, "upper")] {
                let state = BlockState::new("minecraft:oak_door")
                    .with_property("facing", "north")
                    .with_property("half", half)
                    .with_property("hinge", "left")
                    .with_property("open", "false")
                    .with_property("powered", "false");
                chunk.set_block(47, y, z, state).unwrap();
            }
        }
        save.write(&chunk)?;
    }
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    world.registry = Some(registry.clone());
    world.loot = Some(Arc::new(LootTables::load(VANILLA_LOOT)?));
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    let clock = world.live.control(CENTER).unwrap();
    clock.post(crate::tick::Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(clock.is_frozen());
    let air = BlockState::new("minecraft:air");
    let wall = BlockState::new("minecraft:spruce_wall_sign")
        .with_property("facing", "east")
        .with_property("waterlogged", "false");
    let standing = BlockState::new("minecraft:birch_sign")
        .with_property("rotation", "0")
        .with_property("waterlogged", "false");
    // Break the first door directly and the second by removing its floor.
    for (z, y) in [(38, 64), (41, 63)] {
        assert!(world.set_block(&view, [47, 66, z], standing.clone())?);
        assert!(world.set_block(&view, [48, 64, z], wall.clone())?);
        assert!(world.set_block(&view, [47, y, z], air.clone())?);
        for pos in [[47, 64, z], [47, 65, z], [47, 66, z], [48, 64, z]] {
            assert_eq!(view.block(pos), Some(air.clone()), "door at {pos:?}");
        }
    }
    let bed = crate::chunk::Bed::placement("minecraft:red_bed", [47, 64, 44], -90.).unwrap();
    assert!(world.set_block(&view, bed.foot, bed.states()[0].clone())?);
    assert!(world.set_block(&view, [48, 65, 44], standing.clone())?);
    assert!(world.set_block(&view, bed.foot, air.clone())?);
    assert_eq!(view.block([48, 65, 44]), Some(air.clone()));

    let leaf = [47, 68, 46];
    let ice = [40, 68, 44];
    let natural = BlockState::new("minecraft:oak_leaves")
        .with_property("distance", "7")
        .with_property("persistent", "false")
        .with_property("waterlogged", "false");
    assert!(world.set_block(&view, leaf, natural)?);
    assert!(world.set_block(&view, offset(leaf, 5), wall)?);
    assert!(world.set_block(
        &view,
        offset(ice, 3),
        BlockState::new("minecraft:glowstone")
    )?);
    assert!(world.set_block(&view, ice, BlockState::new("minecraft:ice"))?);
    assert!(world.set_block(&view, offset(ice, 1), standing)?);
    let items = world.ground.clone();
    let residents = world.mobs.clone();
    world.call(CENTER, move |chunks| {
        let sim = residents.get().unwrap();
        let ground = items.get().unwrap();
        let mut patch = Patch::new(sim, chunks, ground);
        let leaves = patch.block(leaf).unwrap();
        let frozen = patch.block(ice).unwrap();
        leaves::random_tick(&mut patch, leaf, &leaves)?;
        frost::melt(&mut patch, ice, &frozen)?;
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, None, None)
    })??;
    assert_eq!(view.block(leaf), Some(air.clone()));
    assert_eq!(
        view.block(ice),
        Some(BlockState::new("minecraft:water").with_property("level", "0"))
    );
    assert_eq!(view.block(offset(leaf, 5)), Some(air.clone()));
    assert_eq!(view.block(offset(ice, 1)), Some(air.clone()));
    let drops = world.drops(CENTER, 0);
    let count = |id: &str| {
        drops
            .items
            .values()
            .filter_map(|e| e.item())
            .filter(|i| i.id == id)
            .map(|i| u32::from(i.count))
            .sum::<u32>()
    };
    assert_eq!(count("minecraft:spruce_sign"), 3);
    assert_eq!(count("minecraft:birch_sign"), 4);

    world.save_chunks()?;
    drop(view);
    executor.shutdown().unwrap();
    drop(world);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (saved, _) = world.watch(CENTER)?;
    for pos in [
        [47, 66, 38],
        [48, 64, 41],
        [48, 65, 44],
        offset(leaf, 5),
        offset(ice, 1),
    ] {
        assert_eq!(saved.block(pos), Some(air.clone()), "reloaded {pos:?}");
    }
    executor.shutdown().unwrap();
    Ok(())
}
