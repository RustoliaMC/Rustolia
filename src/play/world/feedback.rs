//! The block registry stores unmodified sound types. Canvas selects the
//! raw copper profile at startup, independently for each server.
use super::*;
use crate::registry::BlockSounds;

impl World {
    pub(in crate::play) fn block_sounds(
        &self,
        registry: &RegistrySnapshot,
        state: &BlockState,
    ) -> Option<BlockSounds> {
        if *state.name() == "minecraft:raw_copper_block" {
            let profile = if self
                .mobs
                .get()
                .is_some_and(|sim| sim.vanilla_fixes.mc223153)
            {
                "minecraft:copper_block"
            } else {
                "minecraft:stone"
            };
            return registry
                .block_metadata(registry.default_block_state(profile)?)?
                .sounds;
        }
        registry.chunk_metadata(state)?.sounds
    }
}
