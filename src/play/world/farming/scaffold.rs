//! ScaffoldingBlock. Stability counts outward from a sturdy top face, and a
//! scaffold with no path left to the ground first slumps, then falls.
use super::*;
use crate::redstone::offset;

pub(in crate::play) const ID: &str = "minecraft:scaffolding";
const MAX: u8 = 7;

pub(super) fn is_scaffold(state: &BlockState) -> bool {
    *state.name() == ID
}

fn stored(state: &BlockState) -> u8 {
    state
        .property("distance")
        .and_then(|value| value.to_string_lossy().parse().ok())
        .unwrap_or(MAX)
}

/// ScaffoldingBlock.getDistance.
pub(in crate::play) fn distance(
    registry: &RegistrySnapshot,
    pos: Pos,
    block: impl Fn(Pos) -> Option<BlockState>,
) -> u8 {
    let mut best = MAX;
    if let Some(below) = block(offset(pos, 0)) {
        if is_scaffold(&below) {
            best = stored(&below);
        } else if registry
            .chunk_metadata(&below)
            .is_some_and(|meta| meta.sturdy_faces & (1 << 1) != 0)
        {
            return 0;
        }
    }
    for side in 2..6 {
        if let Some(next) = block(offset(pos, side))
            && is_scaffold(&next)
        {
            best = best.min(stored(&next).saturating_add(1));
            if best == 1 {
                break;
            }
        }
    }
    best
}

/// ScaffoldingBlock.isBottom.
pub(in crate::play) fn bottom(
    distance: u8,
    block: impl Fn(Pos) -> Option<BlockState>,
    pos: Pos,
) -> bool {
    distance > 0 && !block(offset(pos, 0)).is_some_and(|below| is_scaffold(&below))
}

pub(in crate::play) fn state(distance: u8, bottom: bool, wet: bool) -> BlockState {
    BlockState::new(ID)
        .with_property("bottom", if bottom { "true" } else { "false" })
        .with_property("distance", distance.to_string())
        .with_property("waterlogged", if wet { "true" } else { "false" })
}

pub(super) fn tick(patch: &mut Patch<'_>, pos: Pos, current: &BlockState) -> io::Result<()> {
    let registry = patch.registry;
    let next_distance = distance(registry, pos, |at| patch.block(at));
    let wet = current
        .property("waterlogged")
        .is_some_and(|value| *value == "true");
    let next = state(
        next_distance,
        bottom(next_distance, |at| patch.block(at), pos),
        wet,
    );
    if next_distance < MAX {
        if &next != current {
            patch.set(pos, next)?;
        }
        return Ok(());
    }
    if stored(current) == MAX {
        return fall(patch, pos, next);
    }
    // A scaffold that just lost its last support is destroyed with drops.
    patch.break_block(pos, current)
}

fn fall(patch: &mut Patch<'_>, pos: Pos, state: BlockState) -> io::Result<()> {
    let key = cell(pos);
    let range = patch.sim.dimension.build_range();
    if patch.writing.contains(&key)
        || !range.contains(&pos[1])
        || !patch.terrain[&key].bed_space(pos)
    {
        return Ok(());
    }
    let air = BlockState::new("minecraft:air");
    let falling = patch.sim.falling(pos, state.clone(), 0.)?;
    if falling.approved(patch.sim, &patch.terrain[&key], pos, &state, &air)
        && patch.set(pos, air)?
    {
        patch.batch.falling.push(falling);
    }
    Ok(())
}
