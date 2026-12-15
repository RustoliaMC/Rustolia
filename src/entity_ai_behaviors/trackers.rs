use super::world::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockPosTracker {
    block: BlockPos,
    position: Vec3,
}
impl From<BlockPos> for BlockPosTracker {
    fn from(block: BlockPos) -> Self {
        Self {
            block,
            position: block.center(),
        }
    }
}
impl From<Vec3> for BlockPosTracker {
    fn from(position: Vec3) -> Self {
        Self {
            block: position.block(),
            position,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityTracker {
    pub entity: EntityId,
    pub track_eye: bool,
    pub target_eye: bool,
}
impl EntityTracker {
    pub const fn new(entity: EntityId, track_eye: bool) -> Self {
        Self {
            entity,
            track_eye,
            target_eye: false,
        }
    }
    pub const fn with_target_eye(entity: EntityId, track_eye: bool, target_eye: bool) -> Self {
        Self {
            entity,
            track_eye,
            target_eye,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionTracker {
    Block(BlockPosTracker),
    Entity(EntityTracker),
}
impl PositionTracker {
    pub fn current_position(self, world: &dyn World) -> Option<Vec3> {
        match self {
            Self::Block(b) => Some(b.position),
            Self::Entity(t) => world
                .entity(t.entity)
                .map(|e| if t.track_eye { e.eye() } else { e.position }),
        }
    }
    pub fn current_block_position(self, world: &dyn World) -> Option<BlockPos> {
        match self {
            Self::Block(b) => Some(b.block),
            Self::Entity(t) => world.entity(t.entity).map(|e| {
                if t.target_eye {
                    e.eye().block()
                } else {
                    e.block()
                }
            }),
        }
    }
    pub fn is_visible_by(self, c: &Context<'_>) -> bool {
        match self {
            Self::Block(_) => true,
            Self::Entity(t) => c
                .world
                .entity(t.entity)
                .is_some_and(|e| !e.living || (e.alive && c.visible(t.entity))),
        }
    }
    pub fn entity(self) -> Option<EntityId> {
        match self {
            Self::Entity(t) => Some(t.entity),
            Self::Block(_) => None,
        }
    }
}
impl From<BlockPos> for PositionTracker {
    fn from(value: BlockPos) -> Self {
        Self::Block(value.into())
    }
}
impl From<Vec3> for PositionTracker {
    fn from(value: Vec3) -> Self {
        Self::Block(value.into())
    }
}
impl From<EntityTracker> for PositionTracker {
    fn from(value: EntityTracker) -> Self {
        Self::Entity(value)
    }
}
/// Conversion rules for the Java WalkTarget constructor overloads.
pub trait IntoWalkTracker {
    fn into_walk_tracker(self) -> PositionTracker;
}
impl IntoWalkTracker for Vec3 {
    fn into_walk_tracker(self) -> PositionTracker {
        self.block().into()
    }
}
impl IntoWalkTracker for BlockPos {
    fn into_walk_tracker(self) -> PositionTracker {
        self.into()
    }
}
impl IntoWalkTracker for EntityTracker {
    fn into_walk_tracker(self) -> PositionTracker {
        self.into()
    }
}
impl IntoWalkTracker for PositionTracker {
    fn into_walk_tracker(self) -> PositionTracker {
        self
    }
}
impl IntoWalkTracker for EntityId {
    fn into_walk_tracker(self) -> PositionTracker {
        EntityTracker::new(self, false).into()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkTarget {
    pub target: PositionTracker,
    pub speed: f32,
    pub close_enough: i32,
}
impl WalkTarget {
    pub fn new(target: impl IntoWalkTracker, speed: f32, close_enough: i32) -> Self {
        Self {
            target: target.into_walk_tracker(),
            speed,
            close_enough,
        }
    }
}
