use super::canonical_id;
use crate::{
    phys::BlockPos, region::ChunkPos, registry::BlockState, worldgen_placement::GenerationHeight,
};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BelowZeroRetrogen {
    #[serde(deserialize_with = "nonempty_status")]
    target_status: String,
    #[serde(
        default,
        deserialize_with = "bedrock_mask",
        skip_serializing_if = "Vec::is_empty"
    )]
    missing_bedrock: Vec<i64>,
}

fn nonempty_status<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let id = canonical_id(d)?;
    match id.strip_prefix("minecraft:") {
        Some(
            "structure_starts"
            | "structure_references"
            | "biomes"
            | "terrain"
            | "features"
            | "initialize_light"
            | "light"
            | "spawn"
            | "full",
        ) => Ok(id),
        _ => Err(serde::de::Error::custom("expected a nonempty chunk status")),
    }
}

fn bedrock_mask<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<i64>, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    let mut words: Vec<i64> = serde_json::from_value(raw).unwrap_or_default();
    while words.last() == Some(&0) {
        words.pop();
    }
    Ok(words)
}

impl BelowZeroRetrogen {
    pub const UPGRADE_HEIGHT: GenerationHeight = GenerationHeight {
        min_y: -64,
        height: 64,
        sea_level: 0,
    };

    pub fn target_status(&self) -> &str {
        &self.target_status
    }

    pub fn has_bedrock_holes(&self) -> bool {
        !self.missing_bedrock.is_empty()
    }

    pub fn has_bedrock_hole(&self, x: i32, z: i32) -> bool {
        let bit = (((z & 15) << 4) | (x & 15)) as usize;
        self.missing_bedrock
            .get(bit / 64)
            .is_some_and(|word| word & (1 << (bit % 64)) != 0)
    }

    pub fn replace_old_bedrock(
        mut is_bedrock: impl FnMut(BlockPos) -> bool,
        mut set: impl FnMut(BlockPos, &'static str),
    ) {
        for z in 0..16 {
            for y in 0..=4 {
                for x in 0..16 {
                    let pos = [x, y, z];
                    if is_bedrock(pos) {
                        set(pos, "minecraft:deepslate");
                    }
                }
            }
        }
    }

    pub fn apply_bedrock_mask(
        &self,
        height: GenerationHeight,
        mut set: impl FnMut(BlockPos, &'static str),
    ) {
        for x in 0..16 {
            for z in 0..16 {
                if self.has_bedrock_hole(x, z) {
                    for y in height.min_y..height.min_y + height.height {
                        set([x, y, z], "minecraft:air");
                    }
                }
            }
        }
    }

    pub fn resolve_biome<'a>(
        upgrading: bool,
        [x, _, z]: BlockPos,
        noise_biome: &'a str,
        existing: impl FnOnce(BlockPos) -> &'a str,
    ) -> &'a str {
        match noise_biome {
            "minecraft:lush_caves" | "minecraft:dripstone_caves" | "minecraft:deep_dark" => {
                noise_biome
            }
            _ if upgrading => existing([x, 0, z]),
            _ => noise_biome,
        }
    }
}

/// The state's order is the block registry order followed by each block's state-definition order.
pub struct DebugLevelSource<'a> {
    states: &'a [BlockState],
    air: &'a BlockState,
    barrier: &'a BlockState,
    grid_width: usize,
    grid_height: usize,
}

impl<'a> DebugLevelSource<'a> {
    pub const MIN_Y: i32 = 0;
    pub const GEN_DEPTH: i32 = 384;
    pub const SEA_LEVEL: i32 = 63;
    pub const HEIGHT: i32 = 70;
    pub const BARRIER_HEIGHT: i32 = 60;
    pub const BIOME: &'static str = "minecraft:plains";

    pub fn new(states: &'a [BlockState], air: &'a BlockState, barrier: &'a BlockState) -> Self {
        let grid_width = (states.len() as f32).sqrt().ceil() as usize;
        let grid_height = if grid_width == 0 {
            0
        } else {
            (states.len() as f32 / grid_width as f32).ceil() as usize
        };
        Self {
            states,
            air,
            barrier,
            grid_width,
            grid_height,
        }
    }

    pub fn state_for(&self, x: i32, z: i32) -> &'a BlockState {
        if x <= 0 || z <= 0 || x % 2 == 0 || z % 2 == 0 {
            return self.air;
        }
        let (x, z) = (x as usize / 2, z as usize / 2);
        if x > self.grid_width || z > self.grid_height {
            return self.air;
        }
        self.states.get(x * self.grid_width + z).unwrap_or(self.air)
    }

    pub fn decorate(&self, chunk: ChunkPos, mut set: impl FnMut(BlockPos, &'a BlockState)) {
        for x in (chunk.x << 4)..=(chunk.x << 4 | 15) {
            for z in (chunk.z << 4)..=(chunk.z << 4 | 15) {
                set([x, Self::BARRIER_HEIGHT, z], self.barrier);
                set([x, Self::HEIGHT, z], self.state_for(x, z));
            }
        }
    }

    pub fn base_height(&self) -> i32 {
        0
    }

    pub fn base_column(&self) -> (i32, &[BlockState]) {
        (0, &[])
    }
}
