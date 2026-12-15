#![forbid(unsafe_code)]

//! Standalone Moonrise and Paper/Folia runtime primitives for Canvas 26.3.
//!
//! Chunk generation, region-file I/O, world mutation, and plugin events enter
//! through host traits. The scheduler exposes explicit advancement and tick
//! queue operations so a host can run them from its own tick and worker loops.
//! This module can also be compiled directly with `rustc --edition 2024`.

pub mod activation;
pub mod block_data;
pub mod chunk;
pub mod chunk_tasks;
pub mod lighting;
pub mod nearby;
pub mod network;
pub mod paper;
pub mod redstone;
pub mod region;
pub mod runtime;

use std::sync::{Mutex, MutexGuard};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
    pub const fn from_block(x: i32, z: i32) -> Self {
        Self::new(x >> 4, z >> 4)
    }
    pub const fn key(self) -> u64 {
        (self.x as u32 as u64) | ((self.z as u32 as u64) << 32)
    }
    pub const fn from_key(key: u64) -> Self {
        Self::new(key as i32, (key >> 32) as i32)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
    pub const fn offset(self, x: i32, y: i32, z: i32) -> Self {
        Self::new(
            self.x.wrapping_add(x),
            self.y.wrapping_add(y),
            self.z.wrapping_add(z),
        )
    }
    pub const fn chunk(self) -> ChunkPos {
        ChunkPos::from_block(self.x, self.z)
    }
}
