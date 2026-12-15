//! BambooSaplingBlock and BambooStalkBlock with Paper's default height
//! bounds and Spigot's default 100 percent growth modifier.
use super::*;
use crate::random::RandomSource;

#[cfg(test)]
mod comparison;
pub(super) mod support;

pub(super) const SAPLING: &str = "minecraft:bamboo_sapling";
pub(super) const STALK: &str = "minecraft:bamboo";
const MIN: i32 = 11;
const MAX: i32 = 16;

pub(super) fn stalk(age: u8, leaves: &str, stage: u8) -> BlockState {
    BlockState::new(STALK)
        .with_property("age", age.to_string())
        .with_property("leaves", leaves)
        .with_property("stage", stage.to_string())
}

pub(super) fn age(state: &BlockState) -> u8 {
    u8::from(state.property("age").is_some_and(|value| *value == "1"))
}

pub(super) fn is_bamboo(state: &BlockState) -> bool {
    *state.name() == STALK || *state.name() == SAPLING
}

pub(super) fn ticks(state: &BlockState) -> bool {
    *state.name() == SAPLING
        || (*state.name() == STALK && state.property("stage").is_none_or(|v| *v == "0"))
}

fn segment(patch: &Patch<'_>, pos: Pos) -> Option<BlockState> {
    patch.block(pos).filter(|s| *s.name() == STALK)
}

impl Patch<'_> {
    /// The second BlockSpreadEvent can see the first captured segment.
    /// Only materialize an overlay when a listener actually needs it.
    pub(super) fn spread_view(&self, key: ChunkPos) -> Option<Arc<ChunkData>> {
        let mut chunk = self.terrain.get(&key)?.clone();
        for &(pos @ [x, y, z], ref state) in &self.pending_bamboo {
            if cell(pos) == key {
                Arc::make_mut(&mut chunk)
                    .set_block(x, y, z, state.clone())
                    .ok()?;
            }
        }
        Some(chunk)
    }
}

fn count(patch: &Patch<'_>, mut pos: Pos, step: i32) -> i32 {
    let mut height = 0;
    while height < MAX {
        pos[1] += step;
        if segment(patch, pos).is_none() {
            break;
        }
        height += 1;
    }
    height
}

/// A natural spread updates the stalk below immediately. Captured meal
/// writes run the same shape changes only after BlockFertilizeEvent.
pub(super) fn place(patch: &mut Patch<'_>, pos: Pos, state: BlockState) -> io::Result<()> {
    if patch.set(pos, state)? {
        support::propagate(patch, pos)?;
    }
    Ok(())
}

fn write(patch: &mut Patch<'_>, pos: Pos, state: BlockState) -> io::Result<()> {
    if !patch.fertilizing {
        return place(patch, pos, state);
    }
    // The two possible meal iterations can write the same lower leaf.
    // Keep the first insertion order and the final state for each position.
    if let Some((_, existing)) = patch.pending_bamboo.iter_mut().find(|(p, _)| *p == pos) {
        *existing = state;
    } else {
        patch.pending_bamboo.push((pos, state));
    }
    Ok(())
}

fn spread(patch: &mut Patch<'_>, pos: Pos, new: BlockState) -> io::Result<bool> {
    let above = offset(pos, 1);
    let Some(state) = fire::spread_proposal(patch, pos, above, new) else {
        return Ok(false);
    };
    write(patch, above, state)?;
    Ok(true)
}

fn grow(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    height: i32,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    if *state.name() == SAPLING {
        spread(patch, pos, stalk(0, "small", 0))?;
        return Ok(());
    }
    // Canvas reads the two lower states directly from the chunk, bypassing
    // any pending bone meal writes. Keep the snapshots across shape updates.
    let below = offset(pos, 0);
    let two_below = offset(below, 0);
    let lower = segment(patch, below);
    let base = segment(patch, two_below);
    let large = lower
        .as_ref()
        .and_then(|s| s.property("leaves"))
        .is_some_and(|v| *v != "none");
    let leaves = if large { "large" } else { "small" };
    let thick = age(state) == 1 || base.is_some();
    // The float is drawn even for the final, always-terminal segment.
    let done = (height >= MIN && random.next_float() < 0.25) || height == MAX - 1;
    if spread(patch, pos, stalk(thick.into(), leaves, done.into()))?
        && large
        && let (Some(lower), Some(base)) = (lower, base)
    {
        write(patch, below, lower.with_property("leaves", "small"))?;
        write(patch, two_below, base.with_property("leaves", "none"))?;
    }
    Ok(())
}

pub(super) fn random_tick(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let above = offset(pos, 1);
    if !ticks(state)
        || random.next_float() >= 1.0 / 3.0
        || !crops::air(patch, above)
        || patch.brightness(above)? < 9
    {
        return Ok(());
    }
    let height = if *state.name() == SAPLING {
        1
    } else {
        count(patch, pos, -1) + 1
    };
    if height < MAX {
        grow(patch, pos, state, height, random)?;
    }
    Ok(())
}

fn meal_tip(patch: &Patch<'_>, pos: Pos, height: i32) -> Option<BlockState> {
    if height >= MAX || pos[1] >= 319 || !crops::air(patch, offset(pos, 1)) {
        return None;
    }
    // Level.getBlockState sees captured writes, unlike the chunk reads
    // for the two lower leaves in grow().
    let state = patch
        .pending_bamboo
        .iter()
        .find(|(p, _)| *p == pos)
        .map(|(_, s)| s.clone())
        .or_else(|| patch.block(pos))?;
    (*state.name() == STALK && ticks(&state)).then_some(state)
}

pub(super) fn bonemeal(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    if *state.name() == SAPLING {
        if pos[1] >= 319 || !crops::air(patch, offset(pos, 1)) {
            return Ok(false);
        }
        grow(patch, pos, state, 1, random)?;
        return Ok(true);
    }
    if *state.name() != STALK {
        return Ok(false);
    }
    let above = count(patch, pos, 1);
    let height = above + 1 + count(patch, pos, -1);
    let top = [pos[0], pos[1] + above, pos[2]];
    // Validate the actual top even when the player clicked a lower stalk.
    let Some(tip) = meal_tip(patch, top, height) else {
        return Ok(false);
    };
    let twice = random.next_bounded(2) != 0;
    grow(patch, top, &tip, height, random)?;
    let next = offset(top, 1);
    if twice && let Some(tip) = meal_tip(patch, next, height + 1) {
        grow(patch, next, &tip, height + 1, random)?;
    }
    // A valid use still consumes one meal if the spread itself was vetoed.
    Ok(true)
}
