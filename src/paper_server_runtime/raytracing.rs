use super::{entity::EntityHandle, util::BlockPos};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluidCollisionMode {
    Never,
    SourceOnly,
    Always,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockCollisionMode {
    Outline,
    Collider,
    Visual,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RayTraceTarget {
    Block,
    Entity,
}

pub struct PositionedRayTraceConfigurationBuilder<W, E, B> {
    pub start: Option<(W, [f64; 3])>,
    pub direction: Option<[f64; 3]>,
    pub max_distance: Option<f64>,
    pub fluid_collision: FluidCollisionMode,
    pub block_collision: BlockCollisionMode,
    pub ray_size: f64,
    pub entity_filter: Option<E>,
    pub block_filter: Option<B>,
    pub targets: BTreeSet<RayTraceTarget>,
}

impl<W, E, B> Default for PositionedRayTraceConfigurationBuilder<W, E, B> {
    fn default() -> Self {
        Self {
            start: None,
            direction: None,
            max_distance: None,
            fluid_collision: FluidCollisionMode::Never,
            block_collision: BlockCollisionMode::Outline,
            ray_size: 0.0,
            entity_filter: None,
            block_filter: None,
            targets: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidDistance;

impl<W, E, B> PositionedRayTraceConfigurationBuilder<W, E, B> {
    pub fn max_distance(&mut self, distance: f64) -> Result<&mut Self, InvalidDistance> {
        if distance.is_nan() || distance < 0.0 {
            return Err(InvalidDistance);
        }
        self.max_distance = Some(distance);
        Ok(self)
    }
    pub fn ray_size(&mut self, size: f64) -> Result<&mut Self, InvalidDistance> {
        if size.is_nan() || size < 0.0 {
            return Err(InvalidDistance);
        }
        self.ray_size = size;
        Ok(self)
    }
    pub fn ignore_passable_blocks(&mut self, ignore: bool) -> &mut Self {
        self.block_collision = if ignore {
            BlockCollisionMode::Collider
        } else {
            BlockCollisionMode::Outline
        };
        self
    }
    pub fn targets(
        &mut self,
        first: RayTraceTarget,
        others: impl IntoIterator<Item = RayTraceTarget>,
    ) -> &mut Self {
        self.targets = std::iter::once(first).chain(others).collect();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PaperRayTraceResult {
    Block {
        hit: [f64; 3],
        block: BlockPos,
        normal: [i8; 3],
    },
    Entity {
        hit: [f64; 3],
        entity: EntityHandle,
    },
}

pub trait RayTraceHost<W, E, B> {
    fn trace(
        &self,
        request: &PositionedRayTraceConfigurationBuilder<W, E, B>,
    ) -> Option<PaperRayTraceResult>;
}
