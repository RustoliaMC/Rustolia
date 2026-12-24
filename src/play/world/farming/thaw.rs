//! FrostedIceBlock. Paper's default retry window is
//! shorter than the onPlace delay and a scheduled tick can age nearby ice.
use super::*;
use crate::random::RandomSource;

#[cfg(test)]
mod comparison;

pub(super) const ICE: &str = "minecraft:frosted_ice";

pub(super) fn initial(random: &mut impl RandomSource) -> u8 {
    60 + random.next_bounded(61) as u8
}

fn age(state: &BlockState) -> u8 {
    match state.property("age").map(|s| s.as_utf16()) {
        Some(&[n @ 48..=51]) => (n - 48) as u8,
        _ => 0,
    }
}

fn fewer(patch: &Patch<'_>, pos: Pos, limit: usize) -> bool {
    (0..6)
        .filter(|&face| {
            let q @ [x, y, z] = offset(pos, face);
            // Treat a missing horizontal cell as potentially still connected.
            patch.sim.dimension.build_range().contains(&y)
                && patch
                    .terrain
                    .get(&cell(q))
                    .and_then(|c| c.block(x, y, z))
                    .is_none_or(|s| *s.name() == ICE)
        })
        .take(limit)
        .count()
        < limit
}

fn fade(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    replacement: BlockState,
) -> io::Result<bool> {
    if !patch.allow_decay(pos, state, Some(replacement.clone())) || !patch.set(pos, replacement)? {
        return Ok(false);
    }
    patch.batch.edits.last_mut().unwrap().thawed = true;
    Ok(true)
}

fn melt(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<bool> {
    let destination = frost::melt_target(patch.sim.dimension);
    let melted = fade(patch, pos, state, destination)?;
    if melted && !patch.sim.dimension.water_evaporates() {
        patch
            .batch
            .vibrations
            .push((pos, "minecraft:block_destroy", None));
    }
    Ok(melted)
}

pub(super) fn adjacent(pos: Pos) -> [Pos; 6] {
    // NeighborUpdater.UPDATE_ORDER differs from Direction.values().
    [4, 5, 0, 1, 2, 3].map(|side| offset(pos, side))
}

pub(super) fn recheck(patch: &mut Patch<'_>, mut pending: Vec<Pos>) -> io::Result<()> {
    // Use a stack so a long strip can collapse depth-first without recursion.
    pending.reverse();
    while let Some(pos) = pending.pop() {
        let Some(state) = patch.block(pos).filter(|s| *s.name() == ICE) else {
            continue;
        };
        if patch.writing.contains(&cell(pos)) {
            patch.batch.deferred_ice.push(pos);
        } else if fewer(patch, pos, 2) && melt(patch, pos, &state)? {
            pending.extend(adjacent(pos).into_iter().rev());
        }
    }
    Ok(())
}

// True means the final-age branch ran, including when a listener vetoed
// the replacement. Only a successful write sends neighbor updates.
fn slightly_melt(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
    queue: &mut impl FnMut(Pos, u8),
) -> io::Result<bool> {
    let age = age(state);
    if age == 3 {
        if melt(patch, pos, state)? {
            recheck(patch, adjacent(pos).to_vec())?;
        }
        return Ok(true);
    }
    let next = BlockState::new(ICE).with_property("age", (age + 1).to_string());
    if fade(patch, pos, state, next)? {
        // LevelChunk calls onPlace even for an age edit. Its delay wins
        // over the retry, but the worker must still draw the latter.
        queue(pos, initial(random));
    }
    Ok(false)
}

fn step(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
    brightness: impl FnOnce(&mut Patch<'_>, Pos) -> io::Result<u8>,
    mut queue: impl FnMut(Pos, u8),
) -> io::Result<()> {
    if random.next_bounded(3) == 0 || fewer(patch, pos, 4) {
        let dampening = patch
            .registry
            .chunk_metadata(state)
            .ok_or_else(|| invalid("unknown frosted ice state"))?
            .opacity;
        if brightness(patch, pos)? + age(state) + dampening > 11
            && slightly_melt(patch, pos, state, random, &mut queue)?
        {
            for direction in 0..6 {
                let q = offset(pos, direction);
                if let Some(next) = patch.block(q).filter(|s| *s.name() == ICE)
                    && !slightly_melt(patch, q, &next, random, &mut queue)?
                {
                    queue(q, 20 + random.next_bounded(21) as u8);
                }
            }
            return Ok(());
        }
    }
    queue(pos, 20 + random.next_bounded(21) as u8);
    Ok(())
}

pub(super) fn tick(
    patch: &mut Patch<'_>,
    chunks: &mut Chunks,
    pos: Pos,
    state: &BlockState,
) -> io::Result<()> {
    precipitation::with_level_random(|random| {
        step(
            patch,
            pos,
            state,
            random,
            |p, at| p.local_brightness(at),
            |p, ticks| {
                chunks
                    .get_mut(&cell(p))
                    .unwrap()
                    .farm
                    .timers
                    .frost(p, ticks);
            },
        )
    })
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn frosted_ice_resumes_ages_and_collapses_a_seam_without_random_ticks() -> io::Result<()> {
    use crate::gamerules::SavedRules;
    use crate::nbt::Tag;
    use crate::play::{CENTER, PlaySettings, Roster, time};
    use crate::registry::VANILLA_SNAPSHOT;
    use crate::tick::Action;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let pos = [47, 65, 40];
    let east = offset(pos, 5);
    let ice = |age: &str| BlockState::new(ICE).with_property("age", age);
    {
        let save = Save::open(root)?;
        let mut rules = SavedRules::open_disposable(root)?;
        rules.values.random_tick_speed = 0;
        rules.save()?;
        // The adjacent cell has no tick of its own. Only the melt of
        // the scheduled block can expose it to a neighbor update.
        let mut neighbor = crate::storage::flat_chunk(cell(east));
        neighbor.set_block(48, 65, 40, ice("0")).unwrap();
        save.write(&neighbor)?;
    }
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let roster = Roster::default();
    let open = || -> io::Result<_> {
        let (mut world, executor) = World::open(root, TickRate::new(240.).unwrap())?;
        world.registry = Some(registry.clone());
        world.install_ground(
            root,
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(root, &registry, &world, None)?);
        world.install_circuit(false, 1_000_000, None);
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
        assert!(world.set_block(
            &view,
            offset(pos, 0),
            BlockState::new("minecraft:glowstone")
        )?);
        assert!(world.set_block(&view, pos, ice("2"))?);
        let chunk = view.chunk(CENTER).unwrap();
        let [Tag::Compound(tick)] = chunk.block_ticks().unwrap() else {
            panic!("expected one placement delay")
        };
        assert_eq!(tick.get("i"), Some(&Tag::String(ICE.into())));
        assert!(matches!(tick.get("t"), Some(Tag::Int(60..=120))));
        drop(view);
        executor.shutdown().unwrap();
        world.save_chunks()?;
    }
    let (world, executor, view) = open()?;
    let water = BlockState::new("minecraft:water").with_property("level", "0");
    for _ in 0..250 {
        world.call(CENTER, |_| ())?;
        if view.block(pos).as_ref() == Some(&water) {
            break;
        }
    }
    assert_eq!(view.block(pos), Some(water.clone()));
    assert_eq!(view.block(east), Some(water));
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
