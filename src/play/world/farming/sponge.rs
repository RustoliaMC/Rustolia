//! SpongeBlock and WetSpongeBlock.
use super::*;
use crate::redstone::offset;
use std::collections::VecDeque;

pub(super) const DRY: &str = "minecraft:sponge";
pub(super) const WET: &str = "minecraft:wet_sponge";
const RANGE: u8 = 6;
const LIMIT: usize = 65;

pub(super) fn is_sponge(state: &BlockState) -> bool {
    *state.name() == DRY || *state.name() == WET
}

fn waterlogged(state: &BlockState) -> bool {
    state
        .property("waterlogged")
        .is_some_and(|value| *value == "true")
}

fn water_fluid(patch: &Patch<'_>, state: &BlockState) -> bool {
    patch
        .registry
        .chunk_metadata(state)
        .and_then(|meta| patch.registry.fluid_state(meta.fluid_state))
        .is_some_and(|fluid| {
            matches!(
                fluid.name.as_str(),
                "minecraft:water" | "minecraft:flowing_water"
            )
        })
}

/// The water cell is drained, or the plant growing in it is harvested.
/// Cells that cannot be drained block the search.
fn replacement(patch: &Patch<'_>, state: &BlockState) -> Option<BlockState> {
    if !water_fluid(patch, state) {
        return None;
    }
    match state.name().to_string_lossy().as_str() {
        "minecraft:water"
        | "minecraft:bubble_column"
        | "minecraft:kelp"
        | "minecraft:kelp_plant"
        | "minecraft:seagrass"
        | "minecraft:tall_seagrass" => Some(BlockState::new("minecraft:air")),
        _ if waterlogged(state) => Some(state.clone().with_property("waterlogged", "false")),
        _ => None,
    }
}

fn apply_cell(
    patch: &mut Patch<'_>,
    pos: Pos,
    old: &BlockState,
    next: BlockState,
) -> io::Result<bool> {
    if matches!(
        old.name().to_string_lossy().as_str(),
        "minecraft:kelp"
            | "minecraft:kelp_plant"
            | "minecraft:seagrass"
            | "minecraft:tall_seagrass"
    ) {
        patch.break_block_into(pos, old, next)?;
        Ok(true)
    } else {
        patch.set(pos, next)
    }
}

/// BlockPos.breadthFirstTraversal from the sponge, drained cells counted.
fn absorb(patch: &mut Patch<'_>, origin: Pos) -> io::Result<bool> {
    let mut queue = VecDeque::from([(origin, 0u8)]);
    let mut seen = HashSet::new();
    let mut count = 0;
    let mut proposed = Vec::new();
    let handler = patch.ground.sponge_absorb_events.as_ref();
    while let Some((pos, depth)) = queue.pop_front() {
        if !seen.insert(pos) {
            continue;
        }
        if pos != origin {
            let Some(state) = patch.block(pos) else {
                continue;
            };
            let Some(next) = replacement(patch, &state) else {
                continue;
            };
            if handler.is_some() {
                if patch.writing.contains(&cell(pos)) || !valid_edit(patch, &state, &next) {
                    continue;
                }
                let Some(id) = patch.registry.block_id(&next) else {
                    continue;
                };
                proposed.push((pos, id));
            } else if !apply_cell(patch, pos, &state, next)? {
                continue;
            }
        }
        count += 1;
        if count >= LIMIT {
            break;
        }
        if depth < RANGE {
            for side in 0..6 {
                queue.push_back((offset(pos, side), depth + 1));
            }
        }
    }
    let Some(handler) = handler else {
        return Ok(count > 1);
    };
    if proposed.is_empty() {
        return Ok(false);
    }
    let Some(edited) = handler(patch.sim.dimension, origin, proposed) else {
        return Ok(false);
    };
    // Validate the complete edit before creating any drops or block effects.
    let mut approved = Vec::with_capacity(edited.len());
    seen.clear();
    for (pos, id) in edited {
        if pos == origin
            || !seen.insert(pos)
            || patch.writing.contains(&cell(pos))
            || patch.registry.block_metadata(id).is_none()
        {
            return Ok(false);
        }
        let Some(old) = patch.block(pos) else {
            return Ok(false);
        };
        let new = liquid::state(patch.registry, id)?;
        if !valid_edit(patch, &old, &new) {
            return Ok(false);
        }
        approved.push((pos, old, new));
    }
    let mut changed = false;
    for (pos, old, new) in approved {
        if old != new {
            changed |= apply_cell(patch, pos, &old, new)?;
        }
    }
    Ok(changed)
}

fn valid_edit(patch: &Patch<'_>, old: &BlockState, new: &BlockState) -> bool {
    [old, new].into_iter().all(|state| {
        patch
            .registry
            .chunk_metadata(state)
            .is_some_and(|m| !m.has_block_entity)
    }) || patch.drains_block_entity(old, new)
}

/// onPlace and neighborChanged for both blocks. A wet sponge only reacts to
/// its own placement.
pub(super) fn update(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if *state.name() == WET {
        if patch.sim.dimension.water_evaporates() && patch.set(pos, BlockState::new(DRY))? {
            patch.batch.events.push((pos, 2009, 0));
            let roll = precipitation::with_level_random(|r| {
                use crate::random::RandomSource;
                Ok(r.next_float())
            })?;
            patch.sim.play_sound(
                "minecraft:block.wet_sponge.dries",
                4,
                pos.map(|v| f64::from(v) + 0.5),
                1.,
                (1. + roll * 0.2) * 0.7,
            );
        }
        return Ok(());
    }
    if absorb(patch, pos)? {
        patch.set(pos, BlockState::new(WET))?;
        if let Some(id) = patch
            .registry
            .block_id(&BlockState::new("minecraft:water").with_property("level", "0"))
        {
            patch.batch.events.push((pos, 2001, id));
        }
    }
    Ok(())
}

#[test]
fn sponge_drains_flowing_water_and_reaches_sources_only_within_six_steps() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor, _, _) = dispense::tests::world(dir.path(), PlaySettings::default())?;
    let (_view, _) = world.watch(CENTER)?;
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let mut patch = Patch::new(mobs.get().unwrap(), chunks, ground.get().unwrap());
        let sponge = BlockState::new(DRY);
        let origin = [40, 75, 40];
        assert!(patch.set(origin, sponge.clone())?);
        for (x, level) in [
            (41, "1"),
            (42, "7"),
            (43, "8"),
            (44, "15"),
            (45, "2"),
            (46, "0"),
            (47, "0"),
        ] {
            assert!(patch.set(
                [x, 75, 40],
                BlockState::new("minecraft:water").with_property("level", level),
            )?);
        }
        update(&mut patch, origin, &sponge)?;
        assert_eq!(patch.block(origin), Some(BlockState::new(WET)));
        for x in 41..=46 {
            assert_eq!(
                patch.block([x, 75, 40]),
                Some(BlockState::new("minecraft:air"))
            );
        }
        assert_eq!(
            patch.block([47, 75, 40]),
            Some(BlockState::new("minecraft:water").with_property("level", "0")),
        );

        let origin = [40, 85, 40];
        let water = BlockState::new("minecraft:water").with_property("level", "1");
        let mut pool = Vec::new();
        for x in 38..=42 {
            for y in 83..=87 {
                for z in 38..=42 {
                    let pos = [x, y, z];
                    if pos != origin {
                        assert!(patch.set(pos, water.clone())?);
                        pool.push(pos);
                    }
                }
            }
        }
        assert!(patch.set(origin, sponge.clone())?);
        update(&mut patch, origin, &sponge)?;
        assert_eq!(
            pool.into_iter()
                .filter(|&pos| patch.block(pos) == Some(water.clone()))
                .count(),
            60,
        );
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn sponge_event_drains_a_chest_without_replacing_its_tile() -> io::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempfile::tempdir()?;
    let calls = Arc::new(AtomicUsize::new(0));
    let event_calls = calls.clone();
    let sponge_pos = [40, 75, 40];
    let chest_pos = [41, 75, 40];
    let water_pos = [42, 75, 40];
    let settings = PlaySettings {
        sponge_absorb_events: Some(Arc::new(move |_, origin, cells| {
            assert_eq!(origin, sponge_pos);
            assert_eq!(cells.len(), 2);
            assert_eq!(cells[0].0, chest_pos);
            assert_eq!(cells[1].0, water_pos);
            match event_calls.fetch_add(1, Ordering::SeqCst) {
                0 => None,
                1 => Some(vec![cells[1], (chest_pos, cells[1].1)]),
                2 => Some(cells),
                _ => panic!("unexpected absorption event"),
            }
        })),
        ..Default::default()
    };
    let (world, executor, _, registry) = dispense::tests::world(dir.path(), settings)?;
    let (_view, _) = world.watch(CENTER)?;
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let ground = ground.get().unwrap();
        let dry = BlockState::new("minecraft:chest")
            .with_property("facing", "north")
            .with_property("type", "single")
            .with_property("waterlogged", "false");
        let wet = dry.clone().with_property("waterlogged", "true");
        let mut slots = vec![None; crate::chunk::CHEST_SLOTS];
        slots[0] = Some(Item::new("stone", 12)?);
        let before = {
            let mut chunk = chunks[&CENTER].chunk.write().unwrap();
            let data = Arc::make_mut(&mut chunk);
            let [x, y, z] = chest_pos;
            data.set_block(x, y, z, wet.clone())
                .map_err(io::Error::other)?;
            assert!(data.set_chest(x, y, z, &slots, &registry)?);
            let mut metadata = crate::nbt::Compound::new();
            metadata.insert("test:key", Tag::Int(42));
            assert!(data.set_tile_data(chest_pos, "minecraft:chest", metadata)?);
            data.tile_record(chest_pos, "minecraft:chest")?.clone()
        };
        let mut patch = Patch::new(sim, chunks, ground);
        let water = BlockState::new("minecraft:water").with_property("level", "0");
        let sponge = BlockState::new(DRY);
        assert!(patch.set(water_pos, water.clone())?);
        assert!(patch.set(sponge_pos, sponge.clone())?);
        for _ in 0..2 {
            update(&mut patch, sponge_pos, &sponge)?;
            assert_eq!(patch.block(sponge_pos), Some(sponge.clone()));
            assert_eq!(patch.block(chest_pos), Some(wet.clone()));
            assert_eq!(patch.block(water_pos), Some(water.clone()));
        }
        update(&mut patch, sponge_pos, &sponge)?;
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, None, None)?;
        let data = chunks[&CENTER].chunk.read().unwrap();
        assert_eq!(data.block(40, 75, 40), Some(&BlockState::new(WET)));
        assert_eq!(data.block(41, 75, 40), Some(&dry));
        assert_eq!(
            data.block(42, 75, 40),
            Some(&BlockState::new("minecraft:air"))
        );
        assert_eq!(data.chest(41, 75, 40, &registry)?, slots);
        assert_eq!(data.tile_record(chest_pos, "minecraft:chest")?, &before);
        Ok(())
    })??;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    executor.shutdown().unwrap();
    Ok(())
}
