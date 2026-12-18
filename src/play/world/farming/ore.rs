//! RedStoneOreBlock. Mining or using a dark ore lights it, and a random tick
//! lets it cool again.
use super::*;

pub(in crate::play) fn is_ore(name: &str) -> bool {
    matches!(
        name,
        "minecraft:redstone_ore" | "minecraft:deepslate_redstone_ore"
    )
}

pub(super) fn lit(state: &BlockState) -> bool {
    (*state.name() == "minecraft:redstone_ore"
        || *state.name() == "minecraft:deepslate_redstone_ore")
        && state.property("lit").is_some_and(|value| *value == "true")
}

/// The lit variant of a dark ore, or `None` for any other block.
pub(in crate::play) fn lighten(state: &BlockState) -> Option<BlockState> {
    (is_ore(&state.name().to_string_lossy()) && !lit(state))
        .then(|| state.clone().with_property("lit", "true"))
}

pub(super) fn random_tick(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if lit(state) {
        patch.set(pos, state.clone().with_property("lit", "false"))?;
    }
    Ok(())
}
