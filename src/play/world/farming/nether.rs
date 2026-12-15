//! NyliumBlock, NetherrackBlock and NetherFeatures.NYLIUM_BONEMEAL.
//! Use the captured player/dispenser patch so repeated placement attempts
//! see earlier successes without publishing them before approval.
use super::*;
use crate::random::RandomSource;

const RED: &str = "minecraft:crimson_nylium";
const BLUE: &str = "minecraft:warped_nylium";
const ROCK: &str = "minecraft:netherrack";
const CRIMSON_ROOTS: &str = "minecraft:crimson_roots";
const WARPED_ROOTS: &str = "minecraft:warped_roots";
const CRIMSON: &str = "minecraft:crimson_fungus";
const WARPED: &str = "minecraft:warped_fungus";
const SPROUTS: &str = "minecraft:nether_sprouts";

pub(super) fn vegetation(id: &str) -> bool {
    matches!(
        id,
        CRIMSON_ROOTS | WARPED_ROOTS | CRIMSON | WARPED | SPROUTS
    )
}

pub(super) fn supports(base: &str) -> bool {
    plant::supports_vegetation(base) || matches!(base, RED | BLUE | "minecraft:soul_soil")
}

pub(super) fn patch_target(state: &BlockState) -> bool {
    matches!(
        state.name().to_string_lossy().as_str(),
        RED | BLUE | ROCK | CRIMSON | WARPED
    )
}

pub(super) fn nylium(state: &BlockState) -> bool {
    *state.name() == RED || *state.name() == BLUE
}

pub(super) fn decay(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    let Some(cover) = patch.block(offset(pos, 1)) else {
        return Ok(());
    };
    let Some(target) = patch.registry.block_id(&cover) else {
        return Ok(());
    };
    let Some(meta) = patch.registry.block_metadata(target) else {
        return Ok(());
    };
    // Nylium itself has no sided light occlusion. Grass has a separate
    // snow/fluid exception which must not affect nether soil.
    if meta.opacity >= 15
        || (meta.can_occlude
            && meta.uses_shape_for_light_occlusion
            && patch
                .registry
                .block_id(state)
                .and_then(|from| patch.registry.light_blocked(from, target, 1))
                == Some(true))
    {
        let rock = BlockState::new(ROCK);
        if patch.allow_decay(pos, state, Some(rock.clone())) {
            patch.set(pos, rock)?;
        }
    }
    Ok(())
}

fn spread_soil(
    patch: &mut Patch<'_>,
    pos @ [x, y, z]: Pos,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    if patch.sim.dimension.build_range().contains(&(y + 1))
        && !patch
            .block([x, y + 1, z])
            .and_then(|above| patch.registry.chunk_metadata(&above))
            .is_some_and(|m| m.propagates_skylight_down)
    {
        return Ok(false);
    }
    let mut red = false;
    let mut blue = false;
    'search: for dz in -1..=1 {
        for dy in -1..=1 {
            if !patch.sim.dimension.build_range().contains(&(y + dy)) {
                continue;
            }
            for dx in -1..=1 {
                let Some(s) = patch.block([x + dx, y + dy, z + dz]) else {
                    return Ok(false);
                };
                red |= *s.name() == RED;
                blue |= *s.name() == BLUE;
                if red && blue {
                    break 'search;
                }
            }
        }
    }
    if !red && !blue {
        return Ok(false);
    }
    let warped = blue && (!red || random.next_boolean());
    patch.set(pos, BlockState::new(if warped { BLUE } else { RED }))
}

fn scatter(
    patch: &mut Patch<'_>,
    [x, y, z]: Pos,
    warped: bool,
    sprouts: bool,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    for _ in 0..9 {
        // OffsetPlacement.ofTriangle(2, 0) also samples the zero Y range.
        let at = [
            x + random.next_bounded(3) - random.next_bounded(3),
            y + random.next_bounded(1) - random.next_bounded(1),
            z + random.next_bounded(3) - random.next_bounded(3),
        ];
        if !patch
            .block(at)
            .is_some_and(|old| patch.registry.is_air(&old))
        {
            continue;
        }
        let id = if sprouts {
            SPROUTS
        } else if warped {
            match random.next_bounded(100) {
                0..=84 => WARPED_ROOTS,
                85 => CRIMSON_ROOTS,
                86..=98 => WARPED,
                _ => CRIMSON,
            }
        } else {
            match random.next_bounded(99) {
                0..=86 => CRIMSON_ROOTS,
                87..=97 => CRIMSON,
                _ => WARPED,
            }
        };
        if patch
            .block(offset(at, 0))
            .is_some_and(|s| supports(&s.name().to_string_lossy()))
        {
            patch.set(at, BlockState::new(id))?;
        }
    }
    Ok(())
}

pub(super) fn bonemeal(
    patch: &mut Patch<'_>,
    pos: Pos,
    state: &BlockState,
    random: &mut impl RandomSource,
) -> io::Result<bool> {
    if *state.name() == CRIMSON || *state.name() == WARPED {
        return saplings::fertilize_fungus(patch, pos, *state.name() == CRIMSON, random);
    }
    if *state.name() == ROCK {
        return spread_soil(patch, pos, random);
    }
    let above = offset(pos, 1);
    if !patch.sim.dimension.build_range().contains(&above[1])
        || !patch
            .block(above)
            .is_some_and(|s| patch.registry.is_air(&s))
    {
        return Ok(false);
    }
    let warped = *state.name() == BLUE;
    scatter(patch, above, warped, false, random)?;
    if warped {
        scatter(patch, above, true, true, random)?;
        if random.next_bounded(8) == 0 {
            vines::twisting_patch(patch, above, random)?;
        }
    }
    Ok(true)
}
