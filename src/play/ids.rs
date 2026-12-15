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
        let name = state.name().to_string_lossy();
        let Some(properties) = state.properties() else {
            return self.default_block_state(&name);
        };
        let mut strings = Vec::with_capacity(properties.len());
        for (key, value) in properties.iter() {
            let Tag::String(value) = value else {
                return None;
            };
            strings.push((key.to_string_lossy(), value.to_string_lossy()));
        }
        let pairs = strings
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect::<Vec<_>>();
        self.block_state_id(&name, &pairs)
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
