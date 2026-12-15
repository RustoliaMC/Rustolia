use super::Location;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluidCollisionMode {
    Never,
    SourceOnly,
    Always,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockCollisionMode {
    Collider,
    Outline,
    Visual,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RayTraceTarget {
    Entity,
    Block,
}

type Filter<T> = Box<dyn Fn(&T) -> bool + Send + Sync + 'static>;

pub struct PositionedRayTraceConfigurationBuilder<W, E, B> {
    pub start: Option<Location<W>>,
    pub direction: Option<[f64; 3]>,
    max_distance: Option<f64>,
    pub fluid_collision_mode: FluidCollisionMode,
    pub block_collision_mode: BlockCollisionMode,
    ray_size: f64,
    pub entity_filter: Option<Filter<E>>,
    pub block_filter: Option<Filter<B>>,
    pub targets: BTreeSet<RayTraceTarget>,
}

impl<W, E, B> Default for PositionedRayTraceConfigurationBuilder<W, E, B> {
    fn default() -> Self {
        Self {
            start: None,
            direction: None,
            max_distance: None,
            fluid_collision_mode: FluidCollisionMode::Never,
            block_collision_mode: BlockCollisionMode::Outline,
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
    pub fn start(&mut self, start: Location<W>) -> &mut Self {
        self.start = Some(start);
        self
    }
    pub fn direction(&mut self, direction: [f64; 3]) -> &mut Self {
        self.direction = Some(direction);
        self
    }
    pub fn max_distance(&mut self, distance: f64) -> Result<&mut Self, InvalidDistance> {
        if distance.is_nan() || distance < 0.0 {
            return Err(InvalidDistance);
        }
        self.max_distance = Some(distance);
        Ok(self)
    }
    pub fn configured_distance(&self) -> Option<f64> {
        self.max_distance
    }
    pub fn fluid_collision_mode(&mut self, mode: FluidCollisionMode) -> &mut Self {
        self.fluid_collision_mode = mode;
        self
    }
    pub fn block_collision_mode(&mut self, mode: BlockCollisionMode) -> &mut Self {
        self.block_collision_mode = mode;
        self
    }
    pub fn ignore_passable_blocks(&mut self, ignore: bool) -> &mut Self {
        self.block_collision_mode(if ignore {
            BlockCollisionMode::Collider
        } else {
            BlockCollisionMode::Outline
        })
    }
    pub fn ray_size(&mut self, size: f64) -> Result<&mut Self, InvalidDistance> {
        if size.is_nan() || size < 0.0 {
            return Err(InvalidDistance);
        }
        self.ray_size = size;
        Ok(self)
    }
    pub fn configured_ray_size(&self) -> f64 {
        self.ray_size
    }
    pub fn entity_filter(
        &mut self,
        predicate: impl Fn(&E) -> bool + Send + Sync + 'static,
    ) -> &mut Self {
        self.entity_filter = Some(Box::new(predicate));
        self
    }
    pub fn block_filter(
        &mut self,
        predicate: impl Fn(&B) -> bool + Send + Sync + 'static,
    ) -> &mut Self {
        self.block_filter = Some(Box::new(predicate));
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
