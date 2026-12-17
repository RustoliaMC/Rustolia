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
    pub fn get_block(&self, pos: BlockPos) -> crate::Result<BlockState> {
        self.host.get_block(self.id, pos)
    }

    /// Change a resident block from its owning region.
    pub fn set_block(&self, state: BlockState, physics: bool) -> crate::Result {
        self.host.set_block(self.id, state, physics)
    }
}
