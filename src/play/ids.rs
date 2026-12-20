use crate::chunk::BlockState;
use crate::chunk_wire::ChunkIds;
use crate::nbt::Tag;
use crate::registry::{BlockMetadata, RegistrySnapshot};

fn bits(len: usize) -> u8 {
    (usize::BITS - len.saturating_sub(1).leading_zeros()) as u8
}

impl RegistrySnapshot {
    pub fn chunk_metadata(&self, state: &BlockState) -> Option<&BlockMetadata> {
        self.block_metadata(self.block_id(state)?)
    }
}

impl ChunkIds for RegistrySnapshot {
    fn item_registry(&self) -> Option<&RegistrySnapshot> {
        Some(self)
    }
    fn block_id(&self, state: &BlockState) -> Option<u32> {
        state.runtime_id(self.block_table_id(), || {
            let name = state.name().to_string_lossy();
            let id = if let Some(properties) = state.properties() {
                let strings: Vec<_> = properties
                    .iter()
                    .filter_map(|(key, value)| match value {
                        Tag::String(value) => {
                            Some((key.to_string_lossy(), value.to_string_lossy()))
                        }
                        _ => None,
                    })
                    .collect();
                let pairs: Vec<_> = strings
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                self.resolve_block_state_id(&name, &pairs)
            } else {
                self.default_block_state(&name)
            };
            id.or_else(|| self.default_block_state("minecraft:air"))
        })
    }

    fn block_entity_id(&self, name: &str) -> Option<u32> {
        self.id("minecraft:block_entity_type", name)
    }

    fn is_air(&self, state: &BlockState) -> bool {
        self.chunk_metadata(state).is_some_and(|m| m.is_air)
    }
    fn has_fluid(&self, state: &BlockState) -> bool {
        self.chunk_metadata(state).is_some_and(|m| m.has_fluid)
    }
    fn blocks_motion(&self, state: &BlockState) -> bool {
        self.chunk_metadata(state).is_some_and(|m| m.blocks_motion)
    }
    fn blocks_motion_no_leaves(&self, state: &BlockState) -> bool {
        self.chunk_metadata(state)
            .is_some_and(|m| m.blocks_motion_no_leaves)
    }
    fn biome_id(&self, name: &str) -> Option<u32> {
        self.id("minecraft:worldgen/biome", name)
            .or_else(|| self.id("minecraft:worldgen/biome", "minecraft:plains"))
    }
    fn block_bits(&self) -> u8 {
        bits(self.block_states().len())
    }
    fn biome_bits(&self) -> u8 {
        bits(
            self.entries("minecraft:worldgen/biome")
                .map_or(0, <[_]>::len),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::terrain_registry;

    #[test]
    fn palette_ids_follow_the_registry_and_state_edits() {
        let a = terrain_registry(&["minecraft:stone", "minecraft:dirt"]);
        let b = terrain_registry(&["minecraft:dirt", "minecraft:stone"]);
        let stone = BlockState::new("minecraft:stone");
        assert_eq!(a.block_id(&stone), Some(1));
        assert_eq!(b.block_id(&stone), Some(2));
        assert_eq!(
            a.block_id(&stone.clone().with_name("minecraft:dirt")),
            Some(2)
        );
        assert_eq!(
            stone
                .with_property("test", "true")
                .runtime_id(a.block_table_id(), || Some(9)),
            Some(9)
        );
    }

    #[test]
    fn chunk_ids_use_registry_defaults_for_unrecognized_names_and_properties() {
        let registry = terrain_registry(&["minecraft:stone"]);
        let stone = BlockState::new("minecraft:stone").with_property("legacy", "true");
        assert_eq!(
            registry.block_id(&stone),
            registry.default_block_state("minecraft:stone")
        );
        assert_eq!(
            registry.block_id(&BlockState::new("mod:unknown")),
            registry.default_block_state("minecraft:air")
        );
        assert_eq!(
            registry.biome_id("mod:unknown"),
            registry.biome_id("minecraft:plains")
        );
        assert_eq!(
            registry.block_state_id("minecraft:stone", &[("legacy", "true")]),
            None
        );
    }
}
