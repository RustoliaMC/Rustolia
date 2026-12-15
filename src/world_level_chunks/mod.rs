#![forbid(unsafe_code)]
//! Chunk generation and storage, entity sections, and level serialization.

pub mod chunk;
pub mod entity;
pub mod storage;

/// Horizontal chunk coordinates.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub const fn packed(self) -> i64 {
        (((self.z as u64) << 32) | (self.x as u32 as u64)) as i64
    }

    pub const fn from_packed(key: i64) -> Self {
        Self {
            x: key as i32,
            z: (key >> 32) as i32,
        }
    }
}

#[cfg(test)]
mod tests;
