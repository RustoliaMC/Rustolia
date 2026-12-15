//! Block entity, portal, and game-master block contracts.
//!
//! Blocks, block entities, trial spawners, vaults, and growers use non-null
//! references by default. Operations with nullable Java results use `Option`.

pub use crate::block_state::enums::{StructureMode, TestBlockMode, TrialSpawnerState};
use crate::core_math::core::FrontAndTop;
use crate::phys::shapes::VoxelShape;
use crate::random::RandomSource;

use super::geometry::{HorizontalDirectionalBlock, RenderShape, column};
use super::transform::{Mirror, Rotation};
use super::{Axis, BlockPos, Direction};

pub trait BlockEntityTicker<W, S, E> {
    fn tick(&mut self, world: &mut W, pos: BlockPos, state: &S, entity: &mut E);

    fn and_then<T: BlockEntityTicker<W, S, E>>(
        mut self,
        mut after: T,
    ) -> impl BlockEntityTicker<W, S, E>
    where
        Self: Sized,
    {
        move |world: &mut W, pos, state: &S, entity: &mut E| {
            self.tick(world, pos, state, entity);
            after.tick(world, pos, state, entity);
        }
    }
}

impl<W, S, E, F> BlockEntityTicker<W, S, E> for F
where
    F: FnMut(&mut W, BlockPos, &S, &mut E),
{
    fn tick(&mut self, world: &mut W, pos: BlockPos, state: &S, entity: &mut E) {
        self(world, pos, state, entity);
    }
}

pub trait TickingBlockEntity {
    type TileEntity;
    fn tick(&mut self);
    fn is_removed(&self) -> bool;
    fn pos(&self) -> BlockPos;
    fn type_name(&self) -> &str;
    fn tile_entity(&self) -> &Self::TileEntity;
}

/// Entity creation and tick dispatch supplied by the owning world.
pub trait BlockEntityWorld<S> {
    type Entity;
    type Listener;

    fn create_block_entity(
        &mut self,
        kind: BlockEntityKind,
        pos: BlockPos,
        state: &S,
        banner_color: Option<super::collections::DyeColor>,
    ) -> Option<Self::Entity>;
    fn entity_kind(&self, entity: &Self::Entity) -> BlockEntityKind;
    fn is_client_side(&self) -> bool;
    fn is_server_level(&self) -> bool;
    fn listener_from_entity<'a>(&self, entity: &'a Self::Entity) -> Option<&'a Self::Listener>;
    fn tick_block_entity(
        &mut self,
        side: TickSide,
        pos: BlockPos,
        state: &S,
        entity: &mut Self::Entity,
    );
}

pub trait EntityBlock {
    fn entity_kind(&self) -> BlockEntityKind;

    fn banner_color(&self) -> Option<super::collections::DyeColor> {
        None
    }

    fn new_block_entity<W, S>(&self, world: &mut W, pos: BlockPos, state: &S) -> Option<W::Entity>
    where
        W: BlockEntityWorld<S>,
    {
        world.create_block_entity(self.entity_kind(), pos, state, self.banner_color())
    }

    fn ticker_side(
        &self,
        _actual: BlockEntityKind,
        _client_side: bool,
        _server_level: bool,
    ) -> Option<TickSide> {
        None
    }

    fn tick<W, S>(&self, world: &mut W, pos: BlockPos, state: &S, entity: &mut W::Entity) -> bool
    where
        W: BlockEntityWorld<S>,
    {
        let Some(side) = self.ticker_side(
            world.entity_kind(entity),
            world.is_client_side(),
            world.is_server_level(),
        ) else {
            return false;
        };
        world.tick_block_entity(side, pos, state, entity);
        true
    }

    fn listener<'a, W, S>(&self, world: &W, entity: &'a W::Entity) -> Option<&'a W::Listener>
    where
        W: BlockEntityWorld<S>,
    {
        world.listener_from_entity(entity)
    }
}

pub trait BlockEntityBehavior {
    type Menu;

    fn trigger_event(&mut self, _id: i32, _parameter: i32) -> bool {
        false
    }
    fn menu_provider(&self) -> Option<&Self::Menu> {
        None
    }
}

pub struct BaseEntityBlock;
impl BaseEntityBlock {
    pub fn trigger_event<E: BlockEntityBehavior>(
        world: &mut impl EntityLookup<E>,
        pos: BlockPos,
        id: i32,
        parameter: i32,
    ) -> bool {
        world.trigger_base_event(pos, id, parameter);
        world
            .entity_mut(pos)
            .is_some_and(|entity| entity.trigger_event(id, parameter))
    }

    pub fn menu_provider<E: BlockEntityBehavior>(entity: Option<&E>) -> Option<&E::Menu> {
        entity.and_then(BlockEntityBehavior::menu_provider)
    }

    pub fn create_ticker_helper<K: Eq, T>(
        actual: &K,
        expected: &K,
        ticker: Option<T>,
    ) -> Option<T> {
        if actual == expected { ticker } else { None }
    }
}

pub trait EntityLookup<E> {
    fn trigger_base_event(&mut self, pos: BlockPos, id: i32, parameter: i32);
    fn entity_mut(&mut self, pos: BlockPos) -> Option<&mut E>;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BoundingBoxMode {
    #[default]
    None,
    Box,
    BoxAndInvisibleBlocks,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderableBox {
    pub local_pos: BlockPos,
    pub size: [i32; 3],
}

impl RenderableBox {
    pub fn from_corners(first: BlockPos, second: BlockPos) -> Option<Self> {
        let local_pos = std::array::from_fn(|i| first[i].min(second[i]));
        let [x, y, z] = std::array::from_fn(|i| first[i].max(second[i]).checked_sub(local_pos[i]));
        Some(Self {
            local_pos,
            size: [x?, y?, z?],
        })
    }
}

pub trait BoundingBoxRenderable {
    fn render_mode(&self) -> BoundingBoxMode;
    fn renderable_box(&self) -> RenderableBox;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PortalTransition {
    Confusion,
    #[default]
    None,
}

pub trait Portal<W, E> {
    type Destination;
    fn transition_time(&self, _world: &W, _entity: &E) -> i32 {
        0
    }
    fn destination(&self, world: &W, entity: &E, entry_pos: BlockPos) -> Option<Self::Destination>;
    fn portal_async(&self, source: &mut W, entity: &mut E, portal_pos: BlockPos) -> bool;
    fn local_transition(&self) -> PortalTransition {
        PortalTransition::None
    }
}

pub trait GameMasterBlock {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interaction {
    Pass,
    Success,
    SuccessServer,
    Consume,
    TryWithEmptyHand,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TickSide {
    Client,
    Server,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockEntityKind {
    MobSpawner,
    TrialSpawner,
    Test,
    TestInstance,
    Structure,
    Jigsaw,
    Chest,
    TrappedChest,
    CopperGolemStatue,
    Banner,
    Sign,
    Skull,
}

pub struct SpawnerBlock;
impl SpawnerBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::MobSpawner;

    pub fn ticker_for(kind: BlockEntityKind, client_side: bool) -> Option<TickSide> {
        BaseEntityBlock::create_ticker_helper(
            &kind,
            &Self::ENTITY_KIND,
            Some(if client_side {
                TickSide::Client
            } else {
                TickSide::Server
            }),
        )
    }

    pub fn experience(drop_experience: bool, random: &mut impl RandomSource) -> i32 {
        if drop_experience {
            15 + random.next_bounded(15) + random.next_bounded(15)
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrialSpawnerBlock {
    pub state: TrialSpawnerState,
    pub ominous: bool,
}

impl Default for TrialSpawnerBlock {
    fn default() -> Self {
        Self {
            state: TrialSpawnerState::Inactive,
            ominous: false,
        }
    }
}

impl TrialSpawnerBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::TrialSpawner;
    pub fn ticker_for(
        kind: BlockEntityKind,
        server_level: bool,
        ominous: Option<bool>,
    ) -> Option<(TickSide, bool)> {
        let side = if server_level {
            TickSide::Server
        } else {
            TickSide::Client
        };
        BaseEntityBlock::create_ticker_helper(
            &kind,
            &Self::ENTITY_KIND,
            Some((side, ominous.unwrap_or_default())),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JigsawBlock {
    pub orientation: FrontAndTop,
}
impl Default for JigsawBlock {
    fn default() -> Self {
        Self {
            orientation: FrontAndTop::NorthUp,
        }
    }
}
impl GameMasterBlock for JigsawBlock {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JigsawPort<'a> {
    pub block: JigsawBlock,
    pub rollable: bool,
    pub name: Option<&'a str>,
    pub target: &'a str,
}

impl JigsawBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::Jigsaw;
    pub fn placement(front: Direction, player_facing: HorizontalDirectionalBlock) -> Self {
        let top = match front.axis() {
            Axis::Y => player_facing.facing().opposite(),
            _ => Direction::Up,
        };
        Self {
            orientation: FrontAndTop::from_front_and_top(front, top)
                .expect("jigsaw placement orientation"),
        }
    }

    pub fn rotate(self, rotation: Rotation) -> Self {
        Self {
            orientation: rotation
                .rotation()
                .rotate_front_and_top(self.orientation)
                .expect("horizontal rotation preserves jigsaw orientation"),
        }
    }

    pub fn mirror(self, mirror: Mirror) -> Self {
        Self {
            orientation: mirror
                .rotation()
                .rotate_front_and_top(self.orientation)
                .expect("horizontal reflection preserves jigsaw orientation"),
        }
    }

    pub fn use_without_item(
        has_entity: bool,
        allowed: bool,
        open_screen: impl FnOnce(),
    ) -> Interaction {
        if !has_entity || !allowed {
            return Interaction::Pass;
        }
        open_screen();
        Interaction::Success
    }

    pub fn can_attach(source: JigsawPort<'_>, target: JigsawPort<'_>) -> bool {
        source.block.orientation.front() == target.block.orientation.front().opposite()
            && (source.rollable || source.block.orientation.top() == target.block.orientation.top())
            && target.name.is_none_or(|name| name == source.target)
    }
}

pub trait StructureBlockEntity {
    type Author;
    fn used_by(&mut self, authorized: bool, client_side: bool) -> bool;
    fn created_by(&mut self, author: &Self::Author);
    fn mode(&self) -> StructureMode;
    fn powered(&self) -> bool;
    fn set_powered(&mut self, powered: bool);
    fn save_structure(&mut self, writes_to_disk: bool);
    fn place_structure(&mut self);
    fn unload_structure(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureBlock {
    pub mode: StructureMode,
}
impl Default for StructureBlock {
    fn default() -> Self {
        Self {
            mode: StructureMode::Load,
        }
    }
}
impl GameMasterBlock for StructureBlock {}
impl StructureBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::Structure;
    pub fn use_without_item<E: StructureBlockEntity>(
        entity: Option<&mut E>,
        authorized: bool,
        client_side: bool,
    ) -> Interaction {
        if entity.is_some_and(|entity| entity.used_by(authorized, client_side)) {
            Interaction::Success
        } else {
            Interaction::Pass
        }
    }
    pub fn set_placed_by<E: StructureBlockEntity>(
        entity: Option<&mut E>,
        author: Option<&E::Author>,
        client_side: bool,
    ) {
        if !client_side && let (Some(entity), Some(author)) = (entity, author) {
            entity.created_by(author);
        }
    }
    pub fn neighbor_changed<E: StructureBlockEntity>(
        entity: Option<&mut E>,
        neighbor_power: bool,
        server_level: bool,
    ) {
        let Some(entity) = entity.filter(|_| server_level) else {
            return;
        };
        if entity.powered() == neighbor_power {
            return;
        }
        entity.set_powered(neighbor_power);
        if neighbor_power {
            match entity.mode() {
                StructureMode::Save => entity.save_structure(false),
                StructureMode::Load => entity.place_structure(),
                StructureMode::Corner => entity.unload_structure(),
                StructureMode::Data => {}
            }
        }
    }
}

pub struct StructureVoidBlock;
impl StructureVoidBlock {
    pub const RENDER_SHAPE: RenderShape = RenderShape::Invisible;
    pub const SHADE_BRIGHTNESS: f32 = 1.0;
    pub fn shape() -> VoxelShape {
        column(6.0, 6.0, 5.0, 11.0)
    }
}

pub trait TestBlockEntity {
    fn mode(&self) -> TestBlockMode;
    fn powered(&self) -> bool;
    fn set_powered(&mut self, powered: bool);
    fn trigger(&mut self);
    fn reset(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestBlock {
    pub mode: TestBlockMode,
}
impl GameMasterBlock for TestBlock {}

impl TestBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::Test;
    pub fn placement(item_mode: Option<TestBlockMode>) -> Self {
        Self {
            mode: item_mode.unwrap_or(TestBlockMode::Start),
        }
    }
    pub fn clone_mode(self) -> TestBlockMode {
        self.mode
    }
    pub fn use_without_item(
        has_entity: bool,
        allowed: bool,
        client_side: bool,
        open_screen: impl FnOnce(),
    ) -> Interaction {
        if !has_entity || !allowed {
            return Interaction::Pass;
        }
        if client_side {
            open_screen();
        }
        Interaction::Success
    }
    pub fn own_signal<E: TestBlockEntity>(self, entity: Option<&E>) -> u8 {
        if self.mode == TestBlockMode::Start && entity.is_some_and(TestBlockEntity::powered) {
            15
        } else {
            0
        }
    }
    pub fn tick<E: TestBlockEntity>(entity: Option<&mut E>) {
        if let Some(entity) = entity {
            entity.reset();
        }
    }
    pub fn neighbor_changed<E: TestBlockEntity>(
        entity: Option<&mut E>,
        neighbor_power: bool,
        server_level: bool,
    ) {
        let Some(entity) =
            entity.filter(|entity| server_level && entity.mode() != TestBlockMode::Start)
        else {
            return;
        };
        if entity.powered() == neighbor_power {
            return;
        }
        entity.set_powered(neighbor_power);
        if neighbor_power {
            entity.trigger();
        }
    }
}

pub struct TestInstanceBlock;
impl GameMasterBlock for TestInstanceBlock {}
impl TestInstanceBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::TestInstance;
    pub fn use_without_item(
        has_entity: bool,
        allowed: bool,
        client_side: bool,
        open_screen: impl FnOnce(),
    ) -> Interaction {
        TestBlock::use_without_item(has_entity, allowed, client_side, open_screen)
    }
}

impl EntityBlock for SpawnerBlock {
    fn entity_kind(&self) -> BlockEntityKind {
        Self::ENTITY_KIND
    }
    fn ticker_side(&self, actual: BlockEntityKind, client_side: bool, _: bool) -> Option<TickSide> {
        Self::ticker_for(actual, client_side)
    }
}

impl EntityBlock for TrialSpawnerBlock {
    fn entity_kind(&self) -> BlockEntityKind {
        Self::ENTITY_KIND
    }
    fn ticker_side(
        &self,
        actual: BlockEntityKind,
        _: bool,
        server_level: bool,
    ) -> Option<TickSide> {
        Self::ticker_for(actual, server_level, Some(self.ominous)).map(|(side, _)| side)
    }
}

macro_rules! entity_blocks {
    ($($block:ty => $kind:ident),+ $(,)?) => {$(
        impl EntityBlock for $block {
            fn entity_kind(&self) -> BlockEntityKind { BlockEntityKind::$kind }
        }
    )+};
}

entity_blocks!(
    JigsawBlock => Jigsaw,
    StructureBlock => Structure,
    TestBlock => Test,
    TestInstanceBlock => TestInstance,
    super::interactive::TrappedChestBlock => TrappedChest,
    super::interactive::CopperChestBlock => Chest,
    super::interactive::CopperGolemStatueBlock => CopperGolemStatue,
    super::decoration::SignBlock => Sign,
    super::decoration::PlayerHeadBlock => Skull,
    super::decoration::PlayerWallHeadBlock => Skull,
    super::decoration::WitherWallSkullBlock => Skull,
);

impl EntityBlock for super::decoration::PiglinWallSkullBlock {
    fn entity_kind(&self) -> BlockEntityKind {
        BlockEntityKind::Skull
    }
    fn ticker_side(&self, actual: BlockEntityKind, client_side: bool, _: bool) -> Option<TickSide> {
        BaseEntityBlock::create_ticker_helper(
            &actual,
            &BlockEntityKind::Skull,
            client_side.then_some(TickSide::Client),
        )
    }
}

impl EntityBlock for super::decoration::AbstractBannerBlock {
    fn entity_kind(&self) -> BlockEntityKind {
        BlockEntityKind::Banner
    }
    fn banner_color(&self) -> Option<super::collections::DyeColor> {
        Some(self.color())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticker_order_and_type_matching() {
        let mut world = 4;
        let mut entity = vec![];
        let mut combined = (|world: &mut i32, _, _: &i32, entity: &mut Vec<i32>| {
            entity.push(*world);
            *world += 1;
        })
        .and_then(|world: &mut i32, _, _: &i32, entity: &mut Vec<i32>| entity.push(*world));
        combined.tick(&mut world, [0; 3], &0, &mut entity);
        assert_eq!(entity, [4, 5]);
        assert_eq!(
            SpawnerBlock::ticker_for(BlockEntityKind::TrialSpawner, true),
            None
        );
        assert_eq!(
            TrialSpawnerBlock::ticker_for(BlockEntityKind::TrialSpawner, true, Some(true)),
            Some((TickSide::Server, true))
        );
    }

    #[test]
    fn checked_bounds_and_orientations() {
        assert_eq!(
            RenderableBox::from_corners([3, 5, 7], [1, 9, 5]),
            Some(RenderableBox {
                local_pos: [1, 5, 5],
                size: [2, 4, 2]
            })
        );
        assert!(RenderableBox::from_corners([i32::MIN, 0, 0], [i32::MAX, 0, 0]).is_none());
        let first = JigsawBlock::placement(Direction::Up, HorizontalDirectionalBlock::NORTH);
        let second = JigsawBlock::placement(Direction::Down, HorizontalDirectionalBlock::NORTH);
        let first = JigsawPort {
            block: first,
            rollable: false,
            name: None,
            target: "road",
        };
        let second = JigsawPort {
            block: second,
            rollable: false,
            name: Some("road"),
            target: "",
        };
        assert!(JigsawBlock::can_attach(first, second));
        let rotated = JigsawPort {
            block: second.block.rotate(Rotation::Clockwise90),
            ..second
        };
        assert!(!JigsawBlock::can_attach(first, rotated));
        assert!(JigsawBlock::can_attach(
            JigsawPort {
                rollable: true,
                ..first
            },
            rotated
        ));
    }
}
