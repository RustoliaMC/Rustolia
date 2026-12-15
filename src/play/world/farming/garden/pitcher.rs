//! PitcherCropBlock. Age three is the first age requiring an upper
//! block, but bonemeal and random growth always start from the lower.
use super::*;
pub(in crate::play::world::farming) const ID: &str = "minecraft:pitcher_crop";

fn age(state: &BlockState) -> i32 {
    state
        .property("age")
        .and_then(|v| v.to_string_lossy().parse().ok())
        .unwrap_or(0)
}
fn crop(n: i32, half: &str) -> BlockState {
    BlockState::new(ID)
        .with_property("age", n.to_string())
        .with_property("half", half)
}

pub(in crate::play::world::farming) fn ticks(state: &BlockState) -> bool {
    *state.name() == ID && !upper(state) && age(state) < 4
}
pub(super) fn paired(state: &BlockState) -> bool {
    *state.name() == ID && age(state) >= 3
}

fn light(patch: &mut Patch<'_>, pos: Pos) -> io::Result<bool> {
    Ok(patch.settings.crops_ignore_light_check || patch.brightness(pos)? >= 8)
}
pub(in crate::play::world::farming) fn survives(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
) -> io::Result<bool> {
    if upper(state) {
        return Ok(patch
            .block(offset(pos, 0))
            .is_some_and(|s| *s.name() == ID && !upper(&s)));
    }
    Ok(patch
        .block(offset(pos, 0))
        .is_some_and(|s| *s.name() == "minecraft:farmland")
        && light(patch, pos)?
        && (!paired(state)
            || patch
                .block(offset(pos, 1))
                .is_some_and(|s| *s.name() == ID && upper(&s))))
}

pub(in crate::play::world::farming) fn random_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if ticks(state)
        && let Some(speed) = crops::growth_speed(patch, pos, state)
        && f64::from(random.next_float()) < 1. / (f64::from(25. / speed).floor() + 1.)
    {
        grow(patch, pos, state)?;
    }
    Ok(())
}

pub(super) fn grow(patch: &mut Patch<'_>, pos: Pos, current: &BlockState) -> io::Result<bool> {
    let pos = if upper(current) { offset(pos, 0) } else { pos };
    let Some(old) = patch.block(pos).filter(ticks) else {
        return Ok(false);
    };
    let next = age(&old) + 1;
    let at = offset(pos, 1);
    if !light(patch, pos)?
        || !patch.sim.dimension.build_range().contains(&at[1])
        || next >= 3
            && !patch
                .block(at)
                .is_some_and(|s| patch.registry.is_air(&s) || *s.name() == ID)
    {
        return Ok(false);
    }
    if let Some(approved) = fire::grow_proposal(patch, pos, crop(next, "lower")) {
        patch.set(pos, approved)?;
        if next >= 3 {
            let i = patch.batch.edits.len();
            if patch.set(at, crop(next, "upper"))? {
                patch.batch.notify_neighbors.push(i);
            }
        }
    }
    Ok(true)
}
