// SPDX-License-Identifier: GPL-3.0-only
use crate::{Uuid, pdc::NamespacedKey};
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
