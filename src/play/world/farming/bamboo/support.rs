//! BambooSaplingBlock.updateShape breaks immediately. BambooStalkBlock
//! schedules a recheck instead, even when it also thickens in this update.
use super::*;

pub(in crate::play::world::farming) fn shape(
    below: &BlockState,
    current: &BlockState,
    above: &BlockState,
    face: usize,
) -> (BlockState, bool) {
    let unsupported = !plant::supports_bamboo(below);
    let stalk_above = face == 1 && *above.name() == STALK;
    if *current.name() == SAPLING {
        if unsupported {
            return (BlockState::new("minecraft:air"), false);
        }
        if stalk_above {
            return (stalk(0, "none", 0), false);
        }
    } else if *current.name() == STALK {
        if stalk_above && age(above) > age(current) {
            let thick = if current.properties().is_some() {
                current.clone().with_property("age", "1")
            } else {
                stalk(1, "none", 0)
            };
            return (thick, unsupported);
        }
        return (current.clone(), unsupported);
    }
    (current.clone(), false)
}

fn destroy(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if patch.set(pos, BlockState::new("minecraft:air"))? {
        if let Some(id) = patch.registry.block_id(state) {
            patch.batch.events.push((pos, 2001, id));
        }
        // Both ordinary block loot tables yield a single bamboo. Patch
        // applies the block drops rule when preparing the publication.
        patch
            .drops
            .push((ground::Source::Block(pos), Item::new(STALK, 1)?));
    }
    Ok(())
}

/// Replay upward-neighbor changes in order, including a thickening cascade.
/// The shared neighbor queue records delayed checks when edits are published.
pub(in crate::play::world::farming) fn propagate(
    patch: &mut Patch<'_>,
    placed: Pos,
) -> io::Result<()> {
    let mut pos = offset(placed, 0);
    let mut above = patch
        .block(placed)
        .unwrap_or_else(|| BlockState::new("minecraft:air"));
    while let Some(current) = patch.block(pos).filter(is_bamboo) {
        let down = offset(pos, 0);
        let below = patch
            .block(down)
            .unwrap_or_else(|| BlockState::new("minecraft:void_air"));
        let (next, _) = shape(&below, &current, &above, 1);
        if *next.name() == "minecraft:air" {
            return destroy(patch, pos, &current);
        }
        if next == current || !patch.set(pos, next.clone())? {
            break;
        }
        above = next;
        pos = down;
    }
    Ok(())
}

pub(in crate::play::world::farming) fn tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
) -> io::Result<()> {
    if *state.name() == STALK
        && !patch
            .block(offset(pos, 0))
            .as_ref()
            .is_some_and(plant::supports_bamboo)
    {
        destroy(patch, pos, state)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn bamboo_support_break_survives_restart_and_pulses_the_observer_once() -> io::Result<()> {
    use crate::gamerules::SavedRules;
    use crate::nbt::Tag;
    use crate::play::{CENTER, PlaySettings, Roster, time};
    use crate::registry::VANILLA_SNAPSHOT;
    use crate::tick::Action;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let stalk = stalk(1, "none", 1);
    let air = BlockState::new("minecraft:air");
    {
        let save = Save::open(root)?;
        let mut rules = SavedRules::open_disposable(root)?;
        rules.values.random_tick_speed = 0;
        rules.save()?;
        let mut chunk = crate::storage::flat_chunk(CENTER);
        let observer = BlockState::new("minecraft:observer")
            .with_property("facing", "east")
            .with_property("powered", "false");
        chunk.set_block(39, 64, 40, observer).unwrap();
        chunk.set_block(40, 64, 40, stalk.clone()).unwrap();
        chunk.set_block(40, 65, 40, stalk.clone()).unwrap();
        chunk
            .set_block(42, 64, 40, BlockState::new(SAPLING))
            .unwrap();
        save.write(&chunk)?;
    }
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let roster = Roster::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let open = || -> io::Result<_> {
        let (mut world, executor) = World::open(root, TickRate::new(80.).unwrap())?;
        world.registry = Some(registry.clone());
        world.install_ground(
            root,
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(root, &registry, &world, None)?);
        let tx = tx.clone();
        world.install_circuit(
            false,
            1_000_000,
            Some(Arc::new(move |event| {
                tx.send((event.pos, event.new_current)).unwrap();
                event.new_current
            })),
        );
        world.install_mobs(
            root,
            registry.clone(),
            roster.entities(),
            &PlaySettings::default(),
            false,
        )?;
        let (view, _) = world.watch(CENTER)?;
        Ok((world, executor, view))
    };
    let drops = |world: &World| {
        world
            .drops(CENTER, 0)
            .items
            .values()
            .filter_map(|d| d.item())
            .filter(|item| item.id == STALK)
            .map(|item| item.count)
            .sum::<u8>()
    };
    {
        let (world, executor, view) = open()?;
        world
            .live
            .control(CENTER)
            .unwrap()
            .post(Action::Pause)
            .unwrap();
        world.call(CENTER, |_| ())?;
        world.call(CENTER, |_| ())?;
        assert!(world.set_block(&view, [42, 63, 40], air.clone())?);
        assert_eq!(view.block([42, 64, 40]), Some(air.clone()));
        assert_eq!(drops(&world), 1);
        assert!(world.set_block(&view, [40, 63, 40], air.clone())?);
        assert_eq!(view.block([40, 64, 40]), Some(stalk));
        let chunk = view.chunk(CENTER).unwrap();
        let [Tag::Compound(tick)] = chunk.block_ticks().unwrap() else {
            panic!("expected one pending stalk tick");
        };
        assert_eq!(tick.get("i"), Some(&Tag::String(STALK.into())));
        for (field, n) in [("x", 40), ("y", 64), ("z", 40), ("t", 1), ("p", 0)] {
            assert_eq!(tick.get(field), Some(&Tag::Int(n)));
        }
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks()?;
        world.save_ground()?;
    }
    let (world, executor, view) = open()?;
    for _ in 0..8 {
        world.call(CENTER, |_| ())?;
    }
    assert_eq!(view.block([40, 64, 40]), Some(air.clone()));
    assert_eq!(view.block([40, 65, 40]), Some(air));
    assert_eq!(drops(&world), 3);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [([39, 64, 40], 15), ([39, 64, 40], 0)]
    );
    assert!(
        view.chunk(CENTER)
            .unwrap()
            .block_ticks()
            .unwrap()
            .is_empty()
    );
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
