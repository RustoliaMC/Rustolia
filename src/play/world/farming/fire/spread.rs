//! FireBlock.tick after rescheduling and the canSpreadFireAround gate.
use super::*;

pub(super) fn tick<const LIVE: bool>(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
    difficulty: u32,
    increased_burnout: bool,
    rain: impl Fn(&Patch<'_>, Pos) -> bool,
) -> io::Result<()> {
    // The first fade does not return. Even an unsupported fire can still
    // age before the second location check, including after a veto.
    if !can_survive(patch, pos) {
        fade(patch, pos)?;
    }
    let below = offset(pos, 0);
    let infinite = read(patch, below).is_some_and(|b| rules::infinite(patch.registry, b));
    let age = age(state);
    if !infinite && near_rain(patch, pos, &rain) && random.next_float() < 0.2 + age as f32 * 0.03 {
        return fade(patch, pos);
    }

    // Only the state write uses the new age. Both spread passes use the
    // age at tick entry, including the max-age burnout test.
    let next = (age + random.next_bounded(3) as u32 / 2).min(15);
    if next != age {
        let mut aged = state.clone();
        if state.properties().is_none() {
            for key in ["west", "east", "north", "south", "up"] {
                aged = aged.with_property(key, "false");
            }
        }
        write::<LIVE>(patch, pos, aged.with_property("age", next.to_string()))?;
    }
    if !infinite {
        if !valid(patch, pos) {
            if !read(patch, below).is_some_and(|b| rules::sturdy(patch.registry, b)) || age > 3 {
                fade(patch, pos)?;
            }
            return Ok(());
        }
        if age == 15
            && random.next_bounded(4) == 0
            && read(patch, below).is_none_or(|b| rules::ignite(b) == 0)
        {
            return fade(patch, pos);
        }
    }

    // East, west, down, up, north, south. Each attempt sees prior edits.
    let extra = if increased_burnout { -50 } else { 0 };
    for face in [5, 4, 0, 1, 2, 3] {
        let chance = if face < 2 { 250 } else { 300 };
        burn_out::<LIVE>(
            patch,
            pos,
            offset(pos, face),
            chance + extra,
            age,
            random,
            &rain,
        )?;
    }

    let [x, y, z] = pos;
    for dx in -1..=1 {
        for dz in -1..=1 {
            for dy in -1..=4 {
                let target = [x + dx, y + dy, z + dz];
                if target == pos {
                    continue;
                }
                let ignite = ignite_odds(patch, target);
                if ignite == 0 {
                    continue;
                }
                let mut odds = (ignite + 40 + difficulty * 7) / (age + 30);
                if increased_burnout {
                    odds /= 2;
                }
                if odds > 0
                    && random.next_bounded(100 * dy.max(1)) as u32 <= odds
                    && !near_rain(patch, target, &rain)
                {
                    let spread_age = (age + random.next_bounded(5) as u32 / 4).min(15);
                    if patch.sim.dimension.build_range().contains(&target[1])
                        && allow_ignite(patch, pos, target)
                    {
                        let new = placement(patch, target, spread_age);
                        spread_to::<LIVE>(patch, pos, target, new)?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn burn_out<const LIVE: bool>(
    patch: &mut Patch<'_>,
    source: Pos,
    pos: Pos,
    chance: i32,
    age: u32,
    random: &mut impl RandomSource,
    rain: &impl Fn(&Patch<'_>, Pos) -> bool,
) -> io::Result<()> {
    // checkBurnOut draws even for a non-flammable neighbor or void air.
    let roll = random.next_bounded(chance) as u32;
    let Some(old) = read(patch, pos) else {
        return Ok(());
    };
    let tnt = *old.name() == mobs::tnt::ID;
    if roll >= rules::burn(old)
        || (tnt
            && (!LIVE
                || patch.writing.contains(&cell(pos))
                || !patch.terrain[&cell(pos)].bed_space(pos)))
        || patch
            .registry
            .chunk_metadata(old)
            .is_none_or(|m| m.has_block_entity)
        || !allow_burn(patch, source, pos)
        || (tnt
            && patch
                .sim
                .tnt_event(
                    &patch.terrain[&cell(pos)],
                    pos,
                    crate::play::TntAction::Fire(source),
                )
                .is_none())
    {
        return Ok(());
    }
    if random.next_bounded(age as i32 + 10) < 5 && !rain(patch, pos) {
        let new_age = (age + random.next_bounded(5) as u32 / 4).min(15);
        let new = placement(patch, pos, new_age);
        let Some(proposal) = spread_proposal(patch, source, pos, new) else {
            return Ok(());
        };
        write::<LIVE>(patch, pos, proposal)?;
    } else if !tnt {
        write::<LIVE>(patch, pos, BlockState::new("minecraft:air"))?;
    }
    if tnt {
        // FireBlock removes even a newly spread flame here. The game rule
        // controls whether the removed block also produces a primed entity.
        let index = patch.batch.edits.len();
        if write::<LIVE>(patch, pos, BlockState::new("minecraft:air"))? {
            patch.batch.notify_neighbors.push(index);
        }
        if patch.sim.clock.rules().tnt_explodes {
            patch.batch.tnt.push(patch.sim.new_tnt(pos, None, false)?);
            patch.batch.primed.push(pos);
        }
    }
    Ok(())
}

fn near_rain(patch: &Patch<'_>, pos: Pos, rain: &impl Fn(&Patch<'_>, Pos) -> bool) -> bool {
    rain(patch, pos)
        || [4, 5, 2, 3]
            .into_iter()
            .any(|face| rain(patch, offset(pos, face)))
}

fn ignite_odds(patch: &Patch<'_>, pos: Pos) -> u32 {
    // Level.getBlockState supplies void air beyond the build height. Keep
    // its draws when the adjacent in-bounds block is flammable.
    if patch.sim.dimension.build_range().contains(&pos[1])
        && !read(patch, pos).is_some_and(|b| patch.registry.is_air(b))
    {
        return 0;
    }
    (0..6)
        .filter_map(|face| read(patch, offset(pos, face)))
        .map(rules::ignite)
        .max()
        .unwrap_or(0)
}

// Borrow the staged palette entries for the 53 possible spread locations.
fn read<'a>(patch: &'a Patch<'_>, pos @ [x, y, z]: Pos) -> Option<&'a BlockState> {
    patch.terrain.get(&cell(pos))?.block(x, y, z)
}
