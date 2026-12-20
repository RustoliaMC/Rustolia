//! SnifferEggBlock uses one saved deadline per stage. Random selection
//! can repair a missing placement tick but never advances a hatch.
use super::*;
use crate::nbt::Tag;
use crate::random::RandomSource;

pub(in crate::play) const ID: &str = "minecraft:sniffer_egg";
const BOOST: &str = "minecraft:moss_block";

fn delay(below: Option<&BlockState>) -> i32 {
    if below.is_some_and(|b| *b.name() == BOOST) {
        4000
    } else {
        8000
    }
}

fn next(state: &BlockState) -> Option<BlockState> {
    match state
        .property("hatch")
        .map(|s| s.to_string_lossy())
        .as_deref()
    {
        Some("2") => None,
        Some("1") => Some(state.clone().with_property("hatch", "2")),
        _ => Some(state.clone().with_property("hatch", "1")),
    }
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    _state: &BlockState,
    _random: &mut impl RandomSource,
) -> io::Result<()> {
    let ticks = delay(patch.block(offset(pos, 0)).as_ref());
    patch.batch.plant_ticks.push((pos, ID, ticks));
    Ok(())
}

fn egg_tick(entry: &Tag) -> Option<(Pos, i32)> {
    let Tag::Compound(fields) = entry else {
        return None;
    };
    if !matches!(fields.get("i"), Some(Tag::String(name)) if *name == ID) {
        return None;
    }
    let int = |key: &str| match fields.get(key) {
        Some(&Tag::Int(i)) => Some(i),
        _ => None,
    };
    Some(([int("x")?, int("y")?, int("z")?], int("t")?))
}

pub(in crate::play::world) fn has_saved_ticks(data: &ChunkData) -> bool {
    // Preserve the tick path's error for malformed SavedTicks.
    data.block_ticks().map_or(true, |entries| {
        entries.iter().any(|entry| egg_tick(entry).is_some())
    })
}

// The circuit queue leaves unrecognised SavedTicks untouched. Advance
// only our entries, retaining their relative order and extra fields.
pub(in crate::play::world) fn advance(
    loaded: &mut Loaded,
    power: &circuit::Simulation,
    due: &mut Vec<Pos>,
) -> io::Result<()> {
    if loaded.jukeboxes.is_some() && loaded.farm.changed.is_empty() {
        loaded.tick_entities.refresh(&loaded.chunk);
        if !loaded.tick_entities.sniffer_egg_ticks {
            return Ok(());
        }
    }
    let mut schedule = Vec::new();
    let snapshot = loaded.chunk.read().unwrap();
    let key = snapshot.pos();
    // Initial activation and snapshot replacements invalidate the loaded
    // block entity index. Discover placed eggs in the same pass.
    if loaded.jukeboxes.is_none() {
        for section in snapshot.sections() {
            if !section
                .block_palette()
                .is_some_and(|p| p.iter().any(|s| *s.name() == ID))
            {
                continue;
            }
            for i in 0..4096 {
                if section.block_at(i).is_some_and(|s| *s.name() == ID) {
                    let n = i as i32;
                    let pos = [
                        (key.x << 4) | (n & 15),
                        (i32::from(section.y()) << 4) | (n >> 8),
                        (key.z << 4) | ((n >> 4) & 15),
                    ];
                    schedule.push(pos);
                }
            }
        }
    } else {
        schedule.extend(loaded.farm.changed.iter().copied());
    }
    let entries = snapshot.block_ticks().map_err(io::Error::other)?;
    let mut saved = None;
    let mut removed = Vec::new();
    let mut pending = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some((pos @ [x, y, z], ticks)) = egg_tick(entry) else {
            continue;
        };
        if cell(pos) != key {
            continue;
        }
        let updated = saved.get_or_insert_with(|| entries.to_vec());
        if !snapshot.block(x, y, z).is_some_and(|s| *s.name() == ID) || !pending.insert(pos) {
            removed.push(index);
        } else if ticks <= 1 {
            removed.push(index);
            due.push(pos);
        } else if let Tag::Compound(fields) = &mut updated[index] {
            fields.insert("t", Tag::Int(ticks - 1));
        }
    }
    let additions = schedule
        .into_iter()
        .filter(|&pos @ [x, y, z]| {
            !pending.contains(&pos) && snapshot.block(x, y, z).is_some_and(|s| *s.name() == ID)
        })
        .map(|pos @ [x, y, z]| (pos, delay(snapshot.block(x, y - 1, z))))
        .collect::<Vec<_>>();
    drop(snapshot);
    if let Some(mut ticks) = saved {
        for &index in removed.iter().rev() {
            ticks.remove(index);
        }
        {
            let mut data = loaded.chunk.write().unwrap();
            Arc::make_mut(&mut data).set_block_ticks(ticks);
        }
        loaded.retire_egg_ticks(&removed, power);
    }
    for (pos, ticks) in additions {
        // Placement was committed before this owner pass. Count the
        // current tick once, just as for an existing saved deadline.
        loaded.schedule_block(pos, ID, ticks - 1, 0, power)?;
    }
    Ok(())
}

pub(in crate::play::world) fn hatch(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    power: &circuit::Simulation,
    positions: Vec<Pos>,
) -> io::Result<()> {
    if positions.is_empty() {
        return Ok(());
    }
    let mut patch = Patch::new(sim, chunks, ground);
    for pos in positions {
        let Some(old) = patch.block(pos).filter(|s| *s.name() == ID) else {
            continue;
        };
        let sound = if let Some(state) = next(&old) {
            if !patch.set(pos, state)? {
                continue;
            }
            let ticks = delay(patch.block(offset(pos, 0)).as_ref());
            patch.batch.plant_ticks.push((pos, ID, ticks));
            "minecraft:block.sniffer_egg.crack"
        } else {
            if !patch.set(pos, BlockState::new("minecraft:air"))? {
                continue;
            }
            if let Some(id) = patch.registry.block_id(&old) {
                patch.batch.events.push((pos, 2001, id));
            }
            if let Some(baby) = sim.snifflet(pos, &patch.terrain[&cell(pos)])? {
                patch.batch.block_spawns.push(baby);
            }
            "minecraft:block.sniffer_egg.hatch"
        };
        sim.play_sound(
            sound,
            4,
            pos.map(|v| f64::from(v) + 0.5),
            0.7,
            0.9 + reward_random()?.next_float() * 0.2,
        );
    }
    patch.finish(chunks)?.publish(
        sim,
        chunks,
        ground,
        power.collision_flow().as_ref().and_then(|f| f.get()),
        Some(power),
    )
}

#[test]
fn three_deadlines_and_no_fourth_stage() {
    for (base, total) in [
        (BOOST, 12000),
        ("minecraft:pale_moss_block", 24000),
        ("minecraft:dirt", 24000),
    ] {
        let mut egg = BlockState::new(ID).with_property("hatch", "0");
        let interval = delay(Some(&BlockState::new(base)));
        assert_eq!(3 * interval, total);
        for stage in ["1", "2"] {
            egg = next(&egg).unwrap();
            assert!(egg.property("hatch").is_some_and(|v| *v == stage));
        }
        assert_eq!(next(&egg), None);
    }
}

#[test]
fn saved_deadline_is_specific_to_the_egg_and_position() {
    let mut fields = crate::nbt::Compound::new();
    fields.insert("i", Tag::String(ID.into()));
    for (key, value) in [("x", -17), ("y", 64), ("z", 33), ("t", 4000), ("p", 0)] {
        fields.insert(key, Tag::Int(value));
    }
    assert_eq!(
        egg_tick(&Tag::Compound(fields.clone())),
        Some(([-17, 64, 33], 4000))
    );
    fields.insert("i", Tag::String("minecraft:frogspawn".into()));
    assert!(egg_tick(&Tag::Compound(fields)).is_none());
}
