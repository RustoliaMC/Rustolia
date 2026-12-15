//! HangingMossBlock tips change with their lower neighbor. Unsupported
//! segments wait one block tick before breaking and checking the next one.
use super::*;
pub(in crate::play::world::farming) const ID: &str = "minecraft:pale_hanging_moss";
pub(super) const SPORE: &str = "minecraft:spore_blossom";

pub(super) fn supported(patch: &Patch<'_>, pos: Pos, id: &str) -> Option<bool> {
    let above = offset(pos, 1);
    if !patch.sim.dimension.build_range().contains(&above[1]) {
        return Some(false);
    }
    let top = patch.block(above)?;
    if id == ID {
        return Some(*top.name() == ID || multiface::attach(patch, above, 1)?);
    }
    let support = patch.registry.chunk_metadata(&top)?;
    let here = patch.block(pos)?;
    let water = patch
        .registry
        .chunk_metadata(&here)
        .and_then(|m| patch.registry.fluid_state(m.fluid_state))
        .is_some_and(|s| {
            matches!(
                s.name.as_str(),
                "minecraft:water" | "minecraft:flowing_water"
            )
        });
    Some(
        !water
            && support.center_support_faces & 1 != 0
            && !top.name().to_string_lossy().ends_with("_fence_gate"),
    )
}

pub(super) fn state(tip: bool) -> BlockState {
    BlockState::new(ID).with_property("tip", tip.to_string())
}

pub(super) fn bonemeal(patch: &mut Patch<'_>, mut tip: Pos) -> io::Result<bool> {
    loop {
        let below = offset(tip, 0);
        let Some(old) = patch.block(below) else {
            return Ok(false);
        };
        if *old.name() != ID {
            return Ok(patch.registry.is_air(&old) && patch.set(below, state(true))?);
        }
        tip = below;
    }
}

pub(in crate::play::world::farming) fn update(
    patch: &mut Patch<'_>,
    pos: Pos,
    old: &BlockState,
) -> io::Result<()> {
    if supported(patch, pos, ID) == Some(false) {
        patch.batch.plant_ticks.push((pos, ID, 1));
    }
    let tip = !patch.block(offset(pos, 0)).is_some_and(|s| *s.name() == ID);
    if tip != old.property("tip").is_none_or(|v| *v == "true") {
        patch.set(pos, state(tip))?;
    }
    Ok(())
}
