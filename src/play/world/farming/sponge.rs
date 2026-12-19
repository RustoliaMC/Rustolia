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
/// Anything else, including a moving stream, blocks the search there.
fn replacement(patch: &Patch<'_>, state: &BlockState) -> Option<BlockState> {
    if !water_fluid(patch, state) {
        return None;
    }
    match state.name().to_string_lossy().as_str() {
        "minecraft:water" if state.property("level").is_some_and(|v| *v != "0") => None,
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
                if patch.writing.contains(&cell(pos))
                    || patch
                        .registry
                        .chunk_metadata(&state)
                        .is_none_or(|m| m.has_block_entity)
                {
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
    for (pos, id) in edited {
        if pos == origin
            || patch.writing.contains(&cell(pos))
            || patch
                .block(pos)
                .and_then(|s| patch.registry.chunk_metadata(&s))
                .is_none_or(|m| m.has_block_entity)
            || patch
                .registry
                .block_metadata(id)
                .is_none_or(|m| m.has_block_entity)
        {
            return Ok(false);
        }
        approved.push((pos, liquid::state(patch.registry, id)?));
    }
    let mut changed = false;
    for (pos, new) in approved {
        if let Some(old) = patch.block(pos)
            && old != new
        {
            changed |= apply_cell(patch, pos, &old, new)?;
        }
    }
    Ok(changed)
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
