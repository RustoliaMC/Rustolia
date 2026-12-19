// SPDX-License-Identifier: GPL-3.0-only
use crate::{HostBridge, Result, Uuid, pdc::NamespacedKey, region::WorldRegionizer};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub world: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}
impl Location {
    pub fn chunk(self) -> (i32, i32) {
        (
            (self.x.floor() as i32).div_euclid(16),
            (self.z.floor() as i32).div_euclid(16),
        )
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}
impl Vector3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
#[derive(Clone, Debug)]
pub struct BlockState {
    pub pos: BlockPos,
    pub material: NamespacedKey,
    pub properties: Vec<(String, String)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    Clear,
    Rain,
    Thunder,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub x: f64,
    pub z: f64,
    pub diameter: f64,
}
#[derive(Clone, Debug)]
pub struct WorldInfo {
    pub name: String,
    pub id: Uuid,
    pub dimension: NamespacedKey,
    pub seed: i64,
    pub time: u64,
    pub climate: Weather,
    pub boundary: Border,
    pub rules: Vec<(String, String)>,
    pub level: Difficulty,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleOptions {
    pub offset: Vector3,
    pub speed: f32,
    pub color: Option<u32>,
    pub scale: Option<f32>,
    pub block: Option<NamespacedKey>,
    pub item: Option<NamespacedKey>,
}

/// A world ID does not grant ownership. Query blocks from the region scheduler.
pub struct World<'a> {
    pub id: Uuid,
    host: &'a dyn crate::HostBridge,
}

impl crate::PluginContext {
    pub fn world(&self, id: Uuid) -> World<'_> {
        World {
            id,
            host: self.0.as_ref(),
        }
    }
}

impl World<'_> {
    pub fn regionizer(&self) -> WorldRegionizer<'_> {
        WorldRegionizer {
            host: self.host,
            world: self.id,
        }
    }

    pub fn chunk(&self, x: i32, z: i32) -> Chunk<'_> {
        Chunk {
            world: self.id,
            x,
            z,
            host: self.host,
        }
    }

    pub fn block(&self, pos: BlockPos) -> Block<'_> {
        Block {
            world: self.id,
            pos,
            host: self.host,
        }
    }

    pub fn is_chunk_loaded(&self, cx: i32, cz: i32) -> Result<bool> {
        self.host.is_chunk_loaded(self.id, cx, cz)
    }

    pub fn is_chunk_generated(&self, cx: i32, cz: i32) -> Result<bool> {
        self.host.is_chunk_generated(self.id, cx, cz)
    }

    pub fn is_slime_chunk(&self, cx: i32, cz: i32) -> Result<bool> {
        Ok(is_slime_chunk(self.info()?.seed, cx, cz))
    }

    pub fn chunk_count(&self) -> Result<usize> {
        self.host.chunk_count(self.id)
    }

    pub fn entity_count(&self) -> Result<usize> {
        self.host.entity_count(self.id)
    }

    /// Request a world save through the host.
    pub fn save(&self) -> Result {
        self.host.save_world(self.id)
    }

    pub fn info(&self) -> crate::Result<WorldInfo> {
        self.host.world_info(self.id)
    }

    pub fn get_block(&self, pos: BlockPos) -> crate::Result<BlockState> {
        self.host.get_block(self.id, pos)
    }

    /// Change a resident block from its owning region.
    pub fn set_block(&self, state: BlockState, physics: bool) -> crate::Result {
        self.host.set_block(self.id, state, physics)
    }

    /// Returns the number of blocks changed.
    pub fn set_blocks(&self, states: &[BlockState], physics: bool) -> crate::Result<u32> {
        self.host.set_blocks(self.id, states, physics)
    }

    pub fn highest_block_y(&self, x: i32, z: i32) -> crate::Result<i32> {
        self.host.get_highest_block_y(self.id, x, z)
    }

    pub fn spawn_entity(&self, pos: Vector3, kind: &NamespacedKey) -> crate::Result<Uuid> {
        self.host.spawn_entity(self.id, pos, kind)
    }

    pub fn drop_item(
        &self,
        pos: Vector3,
        stack: &crate::inventory::ItemStack,
    ) -> crate::Result<Uuid> {
        self.host.drop_item(self.id, pos, stack)
    }

    pub fn play_sound(
        &self,
        pos: Vector3,
        sound: &NamespacedKey,
        volume: f32,
        pitch: f32,
    ) -> crate::Result {
        self.host
            .play_world_sound(self.id, pos, sound, volume, pitch)
    }

    pub fn spawn_particle_styled(
        &self,
        pos: Vector3,
        kind: &NamespacedKey,
        count: u32,
        options: &ParticleOptions,
    ) -> crate::Result {
        self.host
            .spawn_particle_styled(self.id, pos, kind, count, options)
    }

    pub fn spawn_particle(&self, pos: Vector3, kind: &NamespacedKey, count: u32) -> crate::Result {
        self.host.spawn_particle(self.id, pos, kind, count)
    }
}

/// Test a chunk with vanilla's Java integer promotion and legacy RNG.
pub fn is_slime_chunk(seed: i64, cx: i32, cz: i32) -> bool {
    let seed = seed
        .wrapping_add(i64::from(cx.wrapping_mul(cx).wrapping_mul(4_987_142)))
        .wrapping_add(i64::from(cx.wrapping_mul(5_947_611)))
        .wrapping_add(i64::from(cz.wrapping_mul(cz)) * 4_392_871)
        .wrapping_add(i64::from(cz.wrapping_mul(389_711)))
        ^ 987_234_911;
    const MULTIPLIER: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;
    let mut rng = (seed as u64 ^ MULTIPLIER) & MASK;
    loop {
        rng = rng.wrapping_mul(MULTIPLIER).wrapping_add(11) & MASK;
        let bits = (rng >> 17) as i32;
        let value = bits % 10;
        if bits.wrapping_sub(value).wrapping_add(9) >= 0 {
            return value == 0;
        }
    }
}

pub struct Chunk<'a> {
    pub world: Uuid,
    pub x: i32,
    pub z: i32,
    host: &'a dyn HostBridge,
}

impl Chunk<'_> {
    pub fn is_loaded(&self) -> Result<bool> {
        self.host.is_chunk_loaded(self.world, self.x, self.z)
    }

    pub fn is_generated(&self) -> Result<bool> {
        self.host.is_chunk_generated(self.world, self.x, self.z)
    }

    pub fn is_slime_chunk(&self) -> Result<bool> {
        Ok(is_slime_chunk(
            self.host.world_info(self.world)?.seed,
            self.x,
            self.z,
        ))
    }

    pub fn region(&self) -> Result<Option<crate::region::RegionTickSnapshot>> {
        self.host.region_at(self.world, self.x, self.z)
    }

    pub fn block(&self, x: u8, y: i32, z: u8) -> Result<Block<'_>> {
        fn coordinate(chunk: i32, local: u8) -> Result<i32> {
            if local >= 16 {
                return Err("chunk-local coordinates must be below 16".into());
            }
            chunk
                .checked_mul(16)
                .and_then(|base| base.checked_add(i32::from(local)))
                .ok_or_else(|| "block coordinate overflow".into())
        }
        Ok(Block {
            world: self.world,
            pos: BlockPos {
                x: coordinate(self.x, x)?,
                y,
                z: coordinate(self.z, z)?,
            },
            host: self.host,
        })
    }
}

pub struct Block<'a> {
    pub world: Uuid,
    pub pos: BlockPos,
    host: &'a dyn HostBridge,
}

impl Block<'_> {
    pub fn state(&self) -> Result<BlockState> {
        self.host.get_block(self.world, self.pos)
    }

    pub fn set_state(&self, mut state: BlockState, physics: bool) -> Result {
        state.pos = self.pos;
        self.host.set_block(self.world, state, physics)
    }
}

#[cfg(test)]
mod tests {
    use super::is_slime_chunk;

    #[test]
    fn slime_chunks_match_java_integer_arithmetic() {
        assert!(is_slime_chunk(42, 12, 12));
        for (seed, x, z) in [
            (0, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (42, 123, -487),
            (123_456_789, -1024, 2048),
            (i64::MAX, i32::MAX, i32::MIN),
            (i64::MIN, i32::MIN, i32::MAX),
        ] {
            assert!(!is_slime_chunk(seed, x, z), "{seed} ({x}, {z})");
        }
    }
}
