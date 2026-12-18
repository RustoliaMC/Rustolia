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
fn absorb_cell(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<bool> {
    if !water_fluid(patch, state) {
        return Ok(false);
    }
    let name = state.name().to_string_lossy();
    let air = BlockState::new("minecraft:air");
    match name.as_str() {
        "minecraft:water" => {
            if state.property("level").is_some_and(|level| *level != "0") {
                return Ok(false);
            }
            patch.set(pos, air)
        }
        "minecraft:bubble_column" => patch.set(pos, air),
        "minecraft:kelp"
        | "minecraft:kelp_plant"
        | "minecraft:seagrass"
        | "minecraft:tall_seagrass" => {
            patch.break_block_into(pos, state, air)?;
            Ok(true)
        }
        _ if waterlogged(state) => {
            patch.set(pos, state.clone().with_property("waterlogged", "false"))
        }
        _ => Ok(false),
    }
}

/// BlockPos.breadthFirstTraversal from the sponge, drained cells counted.
fn absorb(patch: &mut Patch<'_>, origin: Pos) -> io::Result<bool> {
    let mut queue = VecDeque::from([(origin, 0u8)]);
    let mut seen = HashSet::new();
    let mut count = 0;
    while let Some((pos, depth)) = queue.pop_front() {
        if !seen.insert(pos) {
            continue;
        }
        if pos != origin {
            let Some(state) = patch.block(pos) else {
                continue;
            };
            if !absorb_cell(patch, pos, &state)? {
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
    Ok(count > 1)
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
