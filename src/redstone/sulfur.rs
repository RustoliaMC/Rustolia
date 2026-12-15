//! PotentSulfurBlock.validBlockState. The two vanilla heat tags contain
//! only lava and magma block respectively.
use super::*;

pub(crate) const ID: &str = "minecraft:potent_sulfur";
pub(crate) const PROPERTY: &str = "potent_sulfur_state";

pub(crate) fn phase(state: &BlockState) -> &str {
    prop(state, PROPERTY)
}

pub(crate) fn set(registry: &RegistrySnapshot, state: &BlockState, value: &str) -> u32 {
    change(registry, state, PROPERTY, value)
}

impl Signals<'_> {
    pub(crate) fn sulfur_shape(&self, pos: Pos, state: &BlockState) -> Option<u32> {
        let above = self.registry.block_metadata((self.read)(offset(pos, 1))?)?;
        let next = if self.registry.fluid_state(above.fluid_state)?.name != "minecraft:water" {
            "dry"
        } else {
            let below = (self.read)(offset(pos, 0))?;
            match self.registry.block_state(below)?.name.as_str() {
                "minecraft:lava"
                    if self
                        .registry
                        .fluid_state(self.registry.block_metadata(below)?.fluid_state)?
                        .name
                        == "minecraft:lava" =>
                {
                    "continuous"
                }
                "minecraft:magma_block" if phase(state) == "erupting" => "erupting",
                "minecraft:magma_block" => "dormant",
                _ => "wet",
            }
        };
        Some(set(self.registry, state, next))
    }
}
