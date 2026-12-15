//! ChainBlock inherits the clicked-face axis from RotatedPillarBlock.
//! WeatheringCopperChainBlock keeps the same placement rules.
use super::BlockState;

pub(super) fn supports(item: &str) -> bool {
    matches!(
        item,
        "minecraft:iron_chain"
            | "minecraft:copper_chain"
            | "minecraft:exposed_copper_chain"
            | "minecraft:weathered_copper_chain"
            | "minecraft:oxidized_copper_chain"
            | "minecraft:waxed_copper_chain"
            | "minecraft:waxed_exposed_copper_chain"
            | "minecraft:waxed_weathered_copper_chain"
            | "minecraft:waxed_oxidized_copper_chain"
    )
}

/// The shaped placement path resolves the replaced fluid and checks both
/// the BlockItem mapping and the resulting state against the live registry.
pub(super) fn placement(item: &str, face: usize, wet: bool) -> BlockState {
    BlockState::new(item)
        .with_property("axis", ["y", "z", "x"][face / 2])
        .with_property("waterlogged", if wet { "true" } else { "false" })
}
