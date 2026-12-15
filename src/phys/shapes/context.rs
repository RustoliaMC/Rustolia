use super::{Shapes, VoxelShape};
use crate::phys::{Axis, BlockPos, Direction, Vec3};

const ABOVE_EPSILON: f64 = 1.0e-5f32 as f64;
const AIR_ITEM: u32 = 0;

/// Fluid state ID and the type family used by Fluid.isSame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollisionFluid {
    pub state_id: u32,
    pub family_id: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RailShape {
    NorthSouth,
    EastWest,
    AscendingEast,
    AscendingWest,
    AscendingNorth,
    AscendingSouth,
    SouthEast,
    SouthWest,
    NorthWest,
    NorthEast,
}

impl RailShape {
    fn ascent(self) -> Option<Direction> {
        match self {
            Self::AscendingEast => Some(Direction::East),
            Self::AscendingWest => Some(Direction::West),
            Self::AscendingNorth => Some(Direction::North),
            Self::AscendingSouth => Some(Direction::South),
            _ => None,
        }
    }
}

/// World data needed by the experimental minecart collision context.
/// A rail tag can also be present on a block without a base rail shape.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RailBlock {
    pub tagged_as_rail: bool,
    pub shape: Option<RailShape>,
}

pub trait CollisionEntity {
    fn position(&self) -> Vec3;
    fn is_descending(&self) -> bool;
    /// The effective item ID, with the empty stack mapped to air.
    fn main_hand_item(&self) -> u32 {
        AIR_ITEM
    }
    fn can_stand_on_fluid(&self, _fluid: CollisionFluid) -> bool {
        false
    }
    fn is_minecart(&self) -> bool {
        false
    }
    fn uses_experimental_minecart_movement(&self) -> bool {
        false
    }
    fn rail_block_at(&self, _pos: BlockPos) -> RailBlock {
        RailBlock::default()
    }
}

#[derive(Clone, Copy)]
pub enum CollisionContext<'a> {
    Entity(EntityCollisionContext<'a>),
    Position(PositionCollisionContext),
    Minecart(MinecartCollisionContext<'a>),
}

impl<'a> CollisionContext<'a> {
    pub fn empty() -> Self {
        EntityCollisionContext::empty(false).into()
    }
    pub fn empty_with_fluid_collisions() -> Self {
        EntityCollisionContext::empty(true).into()
    }

    pub fn of(entity: &'a dyn CollisionEntity) -> Self {
        if entity.is_minecart() && entity.uses_experimental_minecart_movement() {
            MinecartCollisionContext::new(entity, false).into()
        } else {
            Self::of_with_fluid_collisions(entity, false)
        }
    }

    pub fn of_with_fluid_collisions(
        entity: &'a dyn CollisionEntity,
        always_collide_with_fluid: bool,
    ) -> Self {
        EntityCollisionContext::new(entity, always_collide_with_fluid, false).into()
    }

    pub fn position_context(y: f64) -> Self {
        PositionCollisionContext::new(y).into()
    }

    pub fn placement_context(player: Option<&'a dyn CollisionEntity>) -> Self {
        Self::with_position(
            player,
            player.map_or(-f64::MAX, |player| player.position().y),
        )
    }

    pub fn with_position(entity: Option<&'a dyn CollisionEntity>, position: f64) -> Self {
        EntityCollisionContext::from_snapshot(
            entity.is_some_and(CollisionEntity::is_descending),
            true,
            entity.map_or(-f64::MAX, |_| position),
            entity.map_or(AIR_ITEM, CollisionEntity::main_hand_item),
            false,
            entity,
        )
        .into()
    }

    fn entity_context(&self) -> Option<&EntityCollisionContext<'a>> {
        match self {
            Self::Entity(context) => Some(context),
            Self::Position(_) => None,
            Self::Minecart(context) => Some(&context.entity),
        }
    }

    pub fn entity(&self) -> Option<&'a dyn CollisionEntity> {
        self.entity_context()
            .and_then(EntityCollisionContext::entity)
    }

    pub fn is_descending(&self) -> bool {
        self.entity_context().is_some_and(|ctx| ctx.descending)
    }

    pub fn is_above(&self, shape: &VoxelShape, pos: BlockPos, default: bool) -> bool {
        match self {
            Self::Position(context) => context.is_above(shape, pos),
            Self::Entity(context) => context.is_above(shape, pos, default),
            Self::Minecart(context) => context.entity.is_above(shape, pos, default),
        }
    }

    pub fn is_holding_item(&self, item: u32) -> bool {
        self.entity_context()
            .is_some_and(|ctx| ctx.held_item == item)
    }

    pub fn always_collide_with_fluid(&self) -> bool {
        self.entity_context()
            .is_some_and(|ctx| ctx.always_collide_with_fluid)
    }

    pub fn can_stand_on_fluid(&self, above: CollisionFluid, fluid: CollisionFluid) -> bool {
        self.entity()
            .is_some_and(|entity| entity.can_stand_on_fluid(fluid))
            && above.family_id != fluid.family_id
    }

    /// Evaluate the state's collision-shape callback with this context.
    /// Minecarts suppress the callback for the blocks they pass through.
    pub fn get_collision_shape(
        &self,
        pos: BlockPos,
        shape: impl FnOnce(BlockPos, &Self) -> VoxelShape,
    ) -> VoxelShape {
        if let Self::Minecart(context) = self {
            if context.ignores(pos) {
                return Shapes::empty();
            }
        }
        shape(pos, self)
    }

    pub fn is_placement(&self) -> bool {
        self.entity_context().is_some_and(|ctx| ctx.placement)
    }
}

#[derive(Clone, Copy)]
pub struct EntityCollisionContext<'a> {
    descending: bool,
    placement: bool,
    entity_bottom: f64,
    held_item: u32,
    always_collide_with_fluid: bool,
    entity: Option<&'a dyn CollisionEntity>,
    use_default_above: bool,
}

impl<'a> EntityCollisionContext<'a> {
    pub fn new(
        entity: &'a dyn CollisionEntity,
        always_collide_with_fluid: bool,
        placement: bool,
    ) -> Self {
        Self::from_snapshot(
            entity.is_descending(),
            placement,
            entity.position().y,
            entity.main_hand_item(),
            always_collide_with_fluid,
            Some(entity),
        )
    }

    pub const fn from_snapshot(
        descending: bool,
        placement: bool,
        entity_bottom: f64,
        held_item: u32,
        always_collide_with_fluid: bool,
        entity: Option<&'a dyn CollisionEntity>,
    ) -> Self {
        Self {
            descending,
            placement,
            entity_bottom,
            held_item,
            always_collide_with_fluid,
            entity,
            use_default_above: false,
        }
    }

    fn empty(always_collide_with_fluid: bool) -> Self {
        Self {
            use_default_above: true,
            ..Self::from_snapshot(
                false,
                false,
                -f64::MAX,
                AIR_ITEM,
                always_collide_with_fluid,
                None,
            )
        }
    }

    pub fn entity(&self) -> Option<&'a dyn CollisionEntity> {
        self.entity
    }

    pub fn is_above(&self, shape: &VoxelShape, pos: BlockPos, default: bool) -> bool {
        if self.use_default_above {
            default
        } else {
            is_above(self.entity_bottom, shape, pos)
        }
    }
}

impl<'a> From<EntityCollisionContext<'a>> for CollisionContext<'a> {
    fn from(context: EntityCollisionContext<'a>) -> Self {
        Self::Entity(context)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PositionCollisionContext {
    y: f64,
}

impl PositionCollisionContext {
    pub const fn new(y: f64) -> Self {
        Self { y }
    }
    pub fn is_above(self, shape: &VoxelShape, pos: BlockPos) -> bool {
        is_above(self.y, shape, pos)
    }
}

impl From<PositionCollisionContext> for CollisionContext<'_> {
    fn from(context: PositionCollisionContext) -> Self {
        Self::Position(context)
    }
}

#[derive(Clone, Copy)]
pub struct MinecartCollisionContext<'a> {
    entity: EntityCollisionContext<'a>,
    ignore_below: Option<BlockPos>,
    ignore_slope: Option<BlockPos>,
}

impl<'a> MinecartCollisionContext<'a> {
    pub fn new(entity: &'a dyn CollisionEntity, always_collide_with_fluid: bool) -> Self {
        let entity_context = EntityCollisionContext::new(entity, always_collide_with_fluid, false);
        let position = entity.position();
        let mut rail = position.to_array().map(|v| v.floor() as i32);
        let below_y = if entity.uses_experimental_minecart_movement() {
            (position.y - 0.1 - ABOVE_EPSILON).floor() as i32
        } else {
            rail[1].wrapping_sub(1)
        };
        if entity
            .rail_block_at([rail[0], below_y, rail[2]])
            .tagged_as_rail
        {
            rail[1] = below_y;
        }
        let state = entity.rail_block_at(rail);
        let shape = state.shape.filter(|_| state.tagged_as_rail);
        Self {
            entity: entity_context,
            ignore_below: shape.map(|_| offset(rail, Direction::Down)),
            ignore_slope: shape
                .and_then(RailShape::ascent)
                .map(|direction| offset(rail, direction)),
        }
    }

    pub fn ignores(&self, pos: BlockPos) -> bool {
        self.ignore_below == Some(pos) || self.ignore_slope == Some(pos)
    }
}

impl<'a> From<MinecartCollisionContext<'a>> for CollisionContext<'a> {
    fn from(context: MinecartCollisionContext<'a>) -> Self {
        Self::Minecart(context)
    }
}

fn is_above(y: f64, shape: &VoxelShape, pos: BlockPos) -> bool {
    y > f64::from(pos[1]) + shape.max(Axis::Y) - ABOVE_EPSILON
}

fn offset(pos: BlockPos, direction: Direction) -> BlockPos {
    let delta = direction.step();
    std::array::from_fn(|i| pos[i].wrapping_add(delta[i]))
}
