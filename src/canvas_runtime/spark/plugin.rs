//! Chunk metadata shared by the Folia Spark providers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkRegionCenter {
    pub id: i64,
    pub center_block_x: i32,
    pub center_block_z: i32,
}

impl ChunkRegionCenter {
    pub const UNKNOWN: Self = Self {
        id: -1,
        center_block_x: 0,
        center_block_z: 0,
    };

    pub fn from_chunk(id: i64, x: i32, z: i32) -> Self {
        Self {
            id,
            center_block_x: x.wrapping_mul(16).wrapping_add(8),
            center_block_z: z.wrapping_mul(16).wrapping_add(8),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbstractFoliaChunkInfo {
    pub x: i32,
    pub z: i32,
    folia_region_id: i64,
}

impl AbstractFoliaChunkInfo {
    pub fn new(x: i32, z: i32, center: ChunkRegionCenter) -> Self {
        Self {
            x,
            z,
            folia_region_id: center.id,
        }
    }

    pub fn folia_region_id(self) -> i64 {
        self.folia_region_id
    }
}
