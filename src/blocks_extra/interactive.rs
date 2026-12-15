//! Redstone, waterlogged blocks, and interactive fixtures.

pub use crate::block_state::enums::{ChestType, CopperGolemPose};
use crate::phys::shapes::{Shapes, VoxelShape};
use crate::random::RandomSource;
use crate::value_providers::int::IntProvider;

use super::collections::{CopperFamily, CopperVariant, WeatherState};
use super::contracts::{BlockEntityKind, Interaction};
use super::geometry::{
    HorizontalDirectionalBlock, RenderShape, RodBlock, RotatedPillarBlock, column, cuboid,
    orient_north,
};
use super::transform::{Mirror, Rotation};
use super::{Axis, BlockPos, Direction, level_event, offset, relative};

pub struct PoweredBlock;
impl PoweredBlock {
    pub const IS_SIGNAL_SOURCE: bool = true;
    pub const OWN_SIGNAL: u8 = 15;
}

pub struct DropExperienceBlock {
    pub experience: IntProvider,
}
impl DropExperienceBlock {
    pub fn experience(
        &self,
        drop_experience: bool,
        random: &mut impl RandomSource,
        enchantments: impl FnOnce(i32) -> i32,
    ) -> i32 {
        if drop_experience {
            enchantments(self.experience.sample(random)).max(0)
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RedStoneOreBlock {
    pub lit: bool,
}
impl RedStoneOreBlock {
    pub fn interact(self, server_side: bool, permit_change: impl FnOnce() -> bool) -> Self {
        Self {
            lit: self.lit || server_side && permit_change(),
        }
    }
    pub fn step_on(
        self,
        stepping_carefully: bool,
        permit_physical: impl FnOnce() -> bool,
        permit_change: impl FnOnce() -> bool,
    ) -> (Self, bool) {
        if stepping_carefully || !permit_physical() {
            return (self, false);
        }
        (self.interact(true, permit_change), true)
    }
    pub fn use_item(
        self,
        server_side: bool,
        placing_block: bool,
        permit_change: impl FnOnce() -> bool,
    ) -> (Self, Interaction) {
        (
            self.interact(server_side, permit_change),
            if placing_block {
                Interaction::Pass
            } else {
                Interaction::Success
            },
        )
    }
    pub fn random_tick(self, permit_fade: impl FnOnce() -> bool) -> Self {
        Self {
            lit: self.lit && !permit_fade(),
        }
    }
    pub fn dust(
        pos: BlockPos,
        mut solid_render: impl FnMut(BlockPos) -> bool,
        random: &mut impl RandomSource,
    ) -> Vec<[f64; 3]> {
        let mut particles = Vec::new();
        for side in Direction::ALL {
            let Some(at) = relative(pos, side) else {
                continue;
            };
            if solid_render(at) {
                continue;
            }
            let step = side.step();
            particles.push(std::array::from_fn(|i| {
                let off = if step[i] == 0 {
                    f64::from(random.next_float())
                } else {
                    0.5 + 0.5625 * f64::from(step[i])
                };
                f64::from(pos[i]) + off
            }));
        }
        particles
    }
    pub fn experience(
        drop_experience: bool,
        random: &mut impl RandomSource,
        enchantments: impl FnOnce(i32) -> i32,
    ) -> i32 {
        if drop_experience {
            enchantments(1 + random.next_bounded(5)).max(0)
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightningRodBlock {
    pub facing: Direction,
    pub waterlogged: bool,
    pub powered: bool,
}

impl Default for LightningRodBlock {
    fn default() -> Self {
        Self::placement(Direction::Up, false)
    }
}

pub trait LightningRodWorld {
    fn allow_redstone(&mut self, pos: BlockPos, powering: bool) -> bool;
    fn set_and_update(&mut self, pos: BlockPos, state: LightningRodBlock);
    fn update_neighbors(&mut self, pos: BlockPos, front: Direction);
    fn schedule_tick(&mut self, pos: BlockPos, delay: u32);
    fn level_event(&mut self, id: i32, pos: BlockPos, data: i32);
}

impl LightningRodBlock {
    pub const ACTIVATION_TICKS: u32 = 8;
    pub const RANGE: i32 = 128;
    pub const SPARK_CYCLE: i32 = 200;
    pub const fn placement(face: Direction, waterlogged: bool) -> Self {
        Self {
            facing: face,
            waterlogged,
            powered: false,
        }
    }
    pub fn shape(self) -> VoxelShape {
        RodBlock(self.facing).shape()
    }
    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self {
            facing: rotation.rotate(self.facing),
            ..self
        }
    }
    pub const fn mirror(self, mirror: Mirror) -> Self {
        Self {
            facing: mirror.mirror(self.facing),
            ..self
        }
    }
    pub const fn own_signal(self) -> u8 {
        if self.powered { 15 } else { 0 }
    }
    pub fn direct_signal(self, side: Direction) -> u8 {
        if side == self.facing {
            self.own_signal()
        } else {
            0
        }
    }
    fn update_neighbors(self, world: &mut impl LightningRodWorld, pos: BlockPos) {
        let front = self.facing.opposite();
        if let Some(at) = relative(pos, front) {
            world.update_neighbors(at, front);
        }
    }
    pub fn strike(self, world: &mut impl LightningRodWorld, pos: BlockPos) -> bool {
        if !self.powered && !world.allow_redstone(pos, true) {
            return false;
        }
        world.set_and_update(
            pos,
            Self {
                powered: true,
                ..self
            },
        );
        self.update_neighbors(world, pos);
        world.schedule_tick(pos, Self::ACTIVATION_TICKS);
        world.level_event(
            level_event::PARTICLES_ELECTRIC_SPARK,
            pos,
            self.facing.axis().index() as i32,
        );
        true
    }
    pub fn tick(self, world: &mut impl LightningRodWorld, pos: BlockPos) -> bool {
        if self.powered && !world.allow_redstone(pos, false) {
            return false;
        }
        world.set_and_update(
            pos,
            Self {
                powered: false,
                ..self
            },
        );
        self.update_neighbors(world, pos);
        true
    }
    pub fn after_removal(self, world: &mut impl LightningRodWorld, pos: BlockPos) {
        if self.powered {
            self.update_neighbors(world, pos);
        }
    }
    pub fn on_place(
        self,
        world: &mut impl LightningRodWorld,
        pos: BlockPos,
        same_block: bool,
        has_tick: bool,
    ) {
        if !same_block && self.powered && !has_tick {
            world.schedule_tick(pos, Self::ACTIVATION_TICKS);
        }
    }
    pub fn sparks(
        self,
        thundering: bool,
        y: i32,
        surface_height: i32,
        game_time: i64,
        random: &mut impl RandomSource,
    ) -> Option<Axis> {
        (thundering
            && i64::from(random.next_bounded(Self::SPARK_CYCLE))
                <= game_time % i64::from(Self::SPARK_CYCLE)
            && surface_height.checked_sub(1) == Some(y))
        .then_some(self.facing.axis())
    }
}

fn weathering_tick(
    state: WeatherState,
    pos: BlockPos,
    random: &mut impl RandomSource,
    mut at: impl FnMut(BlockPos) -> Option<CopperVariant>,
) -> Option<WeatherState> {
    if random.next_float() >= 0.056_888_89 {
        return None;
    }
    let mut same = 0;
    let mut older = 0;
    for x in -4_i32..=4 {
        for y in -(4 - x.abs())..=4 - x.abs() {
            let radius = 4 - x.abs() - y.abs();
            for z in -radius..=radius {
                if [x, y, z] == [0; 3] {
                    continue;
                }
                let Some(neighbor) = offset(pos, [x, y, z])
                    .and_then(&mut at)
                    .filter(|copper| !copper.waxed)
                else {
                    continue;
                };
                match neighbor.weather.cmp(&state) {
                    std::cmp::Ordering::Less => return None,
                    std::cmp::Ordering::Equal => same += 1,
                    std::cmp::Ordering::Greater => older += 1,
                }
            }
        }
    }
    let ratio = (older + 1) as f32 / (older + same + 1) as f32;
    let modifier = if state == WeatherState::Unaffected {
        0.75
    } else {
        1.0
    };
    if random.next_float() < ratio * ratio * modifier {
        state.next()
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WeatheringLightningRodBlock {
    pub rod: LightningRodBlock,
    pub weather: WeatherState,
}
impl WeatheringLightningRodBlock {
    pub const fn is_randomly_ticking(self) -> bool {
        self.weather.next().is_some()
    }
    pub fn random_tick(
        self,
        pos: BlockPos,
        random: &mut impl RandomSource,
        at: impl FnMut(BlockPos) -> Option<CopperVariant>,
        form_event: impl FnOnce(Self) -> bool,
    ) -> Option<Self> {
        let weather = weathering_tick(self.weather, pos, random, at)?;
        let state = Self { weather, ..self };
        form_event(state).then_some(state)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightBlock {
    level: u8,
    pub waterlogged: bool,
}
impl Default for LightBlock {
    fn default() -> Self {
        Self {
            level: Self::MAX_LEVEL,
            waterlogged: false,
        }
    }
}
impl LightBlock {
    pub const MAX_LEVEL: u8 = 15;
    pub const RENDER_SHAPE: RenderShape = RenderShape::Invisible;
    pub const SHADE_BRIGHTNESS: f32 = 1.0;
    pub const fn new(level: u8, waterlogged: bool) -> Option<Self> {
        if level <= Self::MAX_LEVEL {
            Some(Self { level, waterlogged })
        } else {
            None
        }
    }
    pub const fn emission(self) -> u8 {
        self.level
    }
    pub const fn clone_level(self) -> u8 {
        self.level
    }
    pub const fn propagates_skylight(self) -> bool {
        !self.waterlogged
    }
    pub fn shape(holding_light: bool) -> VoxelShape {
        if holding_light {
            Shapes::block()
        } else {
            Shapes::empty()
        }
    }
    pub const fn item_allows_default(
        holding_light: bool,
        server_level: bool,
        may_interact: bool,
        may_use_item: bool,
    ) -> bool {
        holding_light && (!server_level || may_interact) && may_use_item
    }
    pub const fn use_item(
        holding_light: bool,
        server_level: bool,
        may_interact: bool,
        may_use_item: bool,
    ) -> Interaction {
        if Self::item_allows_default(holding_light, server_level, may_interact, may_use_item) {
            Interaction::TryWithEmptyHand
        } else {
            Interaction::Pass
        }
    }

    pub const fn use_without_item(
        self,
        client_side: bool,
        game_master: bool,
    ) -> (Self, Interaction) {
        if !client_side && game_master {
            (
                Self {
                    level: (self.level + 1) % (Self::MAX_LEVEL + 1),
                    ..self
                },
                Interaction::SuccessServer,
            )
        } else {
            (self, Interaction::Consume)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LanternBlock {
    pub hanging: bool,
    pub waterlogged: bool,
}
impl LanternBlock {
    pub const fn support_direction(self) -> Direction {
        if self.hanging {
            Direction::Up
        } else {
            Direction::Down
        }
    }
    pub fn can_survive(
        self,
        pos: BlockPos,
        support_center: impl FnOnce(BlockPos, Direction) -> bool,
    ) -> bool {
        let support = self.support_direction();
        relative(pos, support).is_some_and(|at| support_center(at, support.opposite()))
    }
    pub fn placement(
        pos: BlockPos,
        waterlogged: bool,
        nearest: impl IntoIterator<Item = Direction>,
        mut support_center: impl FnMut(BlockPos, Direction) -> bool,
    ) -> Option<Self> {
        nearest
            .into_iter()
            .filter(|d| d.axis() == Axis::Y)
            .find_map(|direction| {
                let state = Self {
                    hanging: direction == Direction::Up,
                    waterlogged,
                };
                state.can_survive(pos, &mut support_center).then_some(state)
            })
    }
    pub fn survives_update(
        self,
        pos: BlockPos,
        from: Direction,
        support_center: impl FnOnce(BlockPos, Direction) -> bool,
    ) -> bool {
        from != self.support_direction() || self.can_survive(pos, support_center)
    }
    pub fn shape(self) -> VoxelShape {
        let standing = Shapes::or(&column(4.0, 4.0, 7.0, 9.0), &column(6.0, 6.0, 0.0, 7.0));
        if self.hanging {
            standing.translated([0.0, 0.0625, 0.0]).optimize()
        } else {
            standing
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChainBlock {
    pub axis: RotatedPillarBlock,
    pub waterlogged: bool,
}
impl ChainBlock {
    pub const fn placement(face: Direction, waterlogged: bool) -> Self {
        Self {
            axis: RotatedPillarBlock::placement(face),
            waterlogged,
        }
    }
    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self {
            axis: self.axis.rotate(rotation),
            ..self
        }
    }
    pub fn shape(self) -> VoxelShape {
        orient_north(
            &column(3.0, 16.0, 6.5, 9.5),
            Direction::from_axis(self.axis.0, true),
        )
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WeatheringCopperChainBlock {
    pub chain: ChainBlock,
    pub weather: WeatherState,
}
impl WeatheringCopperChainBlock {
    pub const fn is_randomly_ticking(self) -> bool {
        self.weather.next().is_some()
    }
    pub fn random_tick(
        self,
        pos: BlockPos,
        random: &mut impl RandomSource,
        at: impl FnMut(BlockPos) -> Option<CopperVariant>,
        form_event: impl FnOnce(Self) -> bool,
    ) -> Option<Self> {
        let weather = weathering_tick(self.weather, pos, random, at)?;
        let state = Self { weather, ..self };
        form_event(state).then_some(state)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EndRodBlock(pub RodBlock);
impl Default for EndRodBlock {
    fn default() -> Self {
        Self(RodBlock(Direction::Up))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovingParticle {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
}
impl EndRodBlock {
    pub fn placement(
        pos: BlockPos,
        face: Direction,
        end_rod_at: impl FnOnce(BlockPos) -> Option<Self>,
    ) -> Self {
        let reverse = relative(pos, face.opposite())
            .and_then(end_rod_at)
            .is_some_and(|rod| rod.0.0 == face);
        Self(RodBlock(if reverse { face.opposite() } else { face }))
    }
    pub fn particle(self, pos: BlockPos, random: &mut impl RandomSource) -> Option<MovingParticle> {
        let center = pos.map(|at| f64::from(at) + 0.55 - f64::from(random.next_float() * 0.1));
        let r = f64::from(0.4 - (random.next_float() + random.next_float()) * 0.4);
        if random.next_bounded(5) != 0 {
            return None;
        }
        let step = self.0.0.step();
        Some(MovingParticle {
            position: std::array::from_fn(|i| center[i] + f64::from(step[i]) * r),
            velocity: std::array::from_fn(|_| random.next_gaussian() * 0.005),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeavyCoreBlock {
    pub waterlogged: bool,
}
impl HeavyCoreBlock {
    pub fn shape() -> VoxelShape {
        column(8.0, 8.0, 0.0, 8.0)
    }
}

pub struct CraftingTableBlock;
impl CraftingTableBlock {
    pub const TITLE: &'static str = "container.crafting";
    pub const STAT: &'static str = "minecraft:interact_with_crafting_table";
    pub fn use_without_item(
        pos: BlockPos,
        client_side: bool,
        open_menu: impl FnOnce(BlockPos, &'static str) -> bool,
        award_stat: impl FnOnce(&'static str),
    ) -> Interaction {
        if !client_side && open_menu(pos, Self::TITLE) {
            award_stat(Self::STAT);
        }
        Interaction::Success
    }
}

pub struct TrappedChestBlock;
impl TrappedChestBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::TrappedChest;
    pub const STAT: &'static str = "minecraft:trigger_trapped_chest";
    pub const fn own_signal(open_count: i32) -> u8 {
        if open_count < 0 {
            0
        } else if open_count > 15 {
            15
        } else {
            open_count as u8
        }
    }
    pub const fn direct_signal(open_count: i32, direction: Direction) -> u8 {
        if matches!(direction, Direction::Up) {
            Self::own_signal(open_count)
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CopperChestBlock {
    pub weather: WeatherState,
    pub waxed: bool,
    pub facing: HorizontalDirectionalBlock,
    pub chest_type: ChestType,
    pub waterlogged: bool,
}
impl CopperChestBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::Chest;
    pub fn hinge_sound(weather: WeatherState, open: bool) -> &'static str {
        match (weather, open) {
            (WeatherState::Oxidized, true) => "minecraft:block.copper_chest_oxidized.open",
            (WeatherState::Oxidized, false) => "minecraft:block.copper_chest_oxidized.close",
            (WeatherState::Weathered, true) => "minecraft:block.copper_chest_weathered.open",
            (WeatherState::Weathered, false) => "minecraft:block.copper_chest_weathered.close",
            (_, true) => "minecraft:block.copper_chest.open",
            (_, false) => "minecraft:block.copper_chest.close",
        }
    }
    pub const fn variant(self) -> CopperVariant {
        CopperVariant {
            family: CopperFamily::Chest,
            weather: self.weather,
            waxed: self.waxed,
        }
    }
    pub const fn keeps_block_entity(old_is_copper_chest: bool) -> bool {
        old_is_copper_chest
    }
    pub const fn can_connect_to(copper_chests_tag: bool, has_chest_type: bool) -> bool {
        copper_chests_tag && has_chest_type
    }
    pub const fn connected_direction(self) -> Direction {
        match self.chest_type {
            ChestType::Left => Rotation::Clockwise90.rotate(self.facing.facing()),
            _ => Rotation::Counterclockwise90.rotate(self.facing.facing()),
        }
    }
    fn candidate(
        pos: BlockPos,
        side: Direction,
        at: &mut impl FnMut(BlockPos) -> Option<Self>,
    ) -> Option<HorizontalDirectionalBlock> {
        relative(pos, side)
            .and_then(at)
            .filter(|chest| chest.chest_type == ChestType::Single)
            .map(|chest| chest.facing)
    }
    fn chest_type_for(
        pos: BlockPos,
        facing: HorizontalDirectionalBlock,
        at: &mut impl FnMut(BlockPos) -> Option<Self>,
    ) -> ChestType {
        if Self::candidate(pos, Rotation::Clockwise90.rotate(facing.facing()), at) == Some(facing) {
            ChestType::Left
        } else if Self::candidate(
            pos,
            Rotation::Counterclockwise90.rotate(facing.facing()),
            at,
        ) == Some(facing)
        {
            ChestType::Right
        } else {
            ChestType::Single
        }
    }
    pub fn placement(
        self,
        pos: BlockPos,
        player: HorizontalDirectionalBlock,
        clicked: Direction,
        secondary_use: bool,
        waterlogged: bool,
        mut at: impl FnMut(BlockPos) -> Option<Self>,
    ) -> Self {
        let mut state = Self {
            facing: player.rotate(Rotation::Clockwise180),
            chest_type: ChestType::Single,
            waterlogged,
            ..self
        };
        if secondary_use {
            if clicked.axis() != Axis::Y
                && let Some(other) = Self::candidate(pos, clicked.opposite(), &mut at)
                    .filter(|other| other.facing().axis() != clicked.axis())
            {
                state.facing = other;
                state.chest_type =
                    if Rotation::Counterclockwise90.rotate(other.facing()) == clicked.opposite() {
                        ChestType::Right
                    } else {
                        ChestType::Left
                    };
            }
        } else {
            state.chest_type = Self::chest_type_for(pos, state.facing, &mut at);
        }
        state.merge_oxidation(relative(pos, state.connected_direction()).and_then(at))
    }
    pub fn from_copper_block(
        id: &str,
        pos: BlockPos,
        facing: HorizontalDirectionalBlock,
        mut at: impl FnMut(BlockPos) -> Option<Self>,
    ) -> Self {
        let variant =
            CopperVariant::from_id(id).filter(|copper| copper.family == CopperFamily::Block);
        let state = Self {
            weather: variant.map_or(WeatherState::Unaffected, |copper| copper.weather),
            waxed: variant.is_some_and(|copper| copper.waxed),
            facing,
            chest_type: Self::chest_type_for(pos, facing, &mut at),
            waterlogged: false,
        };
        state.merge_oxidation(relative(pos, state.connected_direction()).and_then(at))
    }
    pub fn merge_oxidation(self, partner: Option<Self>) -> Self {
        if self.chest_type == ChestType::Single {
            return self;
        }
        let Some(partner) = partner else {
            return self;
        };
        Self {
            weather: self.weather.min(partner.weather),
            waxed: self.waxed && partner.waxed,
            ..self
        }
    }
    pub fn update_neighbor(mut self, from: Direction, neighbor: Option<Self>) -> Self {
        if let Some(neighbor) = neighbor.filter(|_| from.axis() != Axis::Y) {
            if self.chest_type == ChestType::Single
                && self.facing == neighbor.facing
                && neighbor.connected_direction() == from.opposite()
            {
                self.chest_type = match neighbor.chest_type {
                    ChestType::Left => ChestType::Right,
                    ChestType::Right => ChestType::Left,
                    ChestType::Single => ChestType::Single,
                };
            }
            if self.chest_type != ChestType::Single && self.connected_direction() == from {
                self.weather = neighbor.weather;
                self.waxed = neighbor.waxed;
            }
        } else if self.connected_direction() == from {
            self.chest_type = ChestType::Single;
        }
        self
    }
    pub fn shape(self) -> VoxelShape {
        if self.chest_type == ChestType::Single {
            return column(14.0, 14.0, 0.0, 14.0);
        }
        orient_north(
            &cuboid([1.0, 0.0, 0.0], [15.0, 14.0, 15.0]),
            self.connected_direction(),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CopperGolemStatueBlock {
    pub weather: WeatherState,
    pub facing: HorizontalDirectionalBlock,
    pub pose: CopperGolemPose,
    pub waterlogged: bool,
}
pub trait CopperGolemStatueWorld {
    fn allow_pose_change(&mut self, pos: BlockPos, state: CopperGolemStatueBlock) -> bool;
    fn play_statue_sound(&mut self, pos: BlockPos);
    fn set_and_update(&mut self, pos: BlockPos, state: CopperGolemStatueBlock);
    fn emit_block_change(&mut self, pos: BlockPos);
    fn notify_analog_consumers(&mut self, pos: BlockPos);
}

impl CopperGolemStatueBlock {
    pub const ENTITY_KIND: BlockEntityKind = BlockEntityKind::CopperGolemStatue;
    pub const fn placement(
        weather: WeatherState,
        player: HorizontalDirectionalBlock,
        waterlogged: bool,
    ) -> Self {
        Self {
            weather,
            facing: player.rotate(Rotation::Clockwise180),
            pose: CopperGolemPose::Standing,
            waterlogged,
        }
    }
    pub const fn rotate(self, rotation: Rotation) -> Self {
        Self {
            facing: self.facing.rotate(rotation),
            ..self
        }
    }
    pub const fn mirror(self, mirror: Mirror) -> Self {
        Self {
            facing: self.facing.mirror(mirror),
            ..self
        }
    }
    pub fn shape() -> VoxelShape {
        column(10.0, 10.0, 0.0, 14.0)
    }
    pub const fn analog_signal(self) -> u8 {
        self.pose as u8 + 1
    }
    pub const fn keeps_block_entity(old_is_statue: bool) -> bool {
        old_is_statue
    }
    pub const fn water_pathfindable(self) -> bool {
        self.waterlogged
    }
    pub fn interact(
        self,
        world: &mut impl CopperGolemStatueWorld,
        pos: BlockPos,
        axe: bool,
    ) -> Interaction {
        let (state, result) = self.use_item(axe, |state| world.allow_pose_change(pos, state));
        if result == Interaction::Success {
            world.play_statue_sound(pos);
            world.set_and_update(pos, state);
            world.emit_block_change(pos);
        }
        result
    }

    pub fn after_removal(world: &mut impl CopperGolemStatueWorld, pos: BlockPos) {
        world.notify_analog_consumers(pos);
    }

    pub fn clone_item<T>(
        self,
        entity_item: Option<impl FnOnce(CopperGolemPose) -> T>,
        fallback: impl FnOnce() -> T,
    ) -> T {
        match entity_item {
            Some(clone) => clone(self.pose),
            None => fallback(),
        }
    }

    pub fn use_item(
        self,
        axe: bool,
        permit_change: impl FnOnce(Self) -> bool,
    ) -> (Self, Interaction) {
        use CopperGolemPose::*;
        if axe {
            return (self, Interaction::Pass);
        }
        let pose = match self.pose {
            Standing => Sitting,
            Sitting => Running,
            Running => Star,
            Star => Standing,
        };
        let next = Self { pose, ..self };
        if permit_change(next) {
            (next, Interaction::Success)
        } else {
            (self, Interaction::Pass)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightning_rod_dispatches_changes_to_attachment_and_schedules_reset() {
        #[derive(Default)]
        struct World(Vec<(BlockPos, u32)>);
        impl LightningRodWorld for World {
            fn allow_redstone(&mut self, pos: BlockPos, power: bool) -> bool {
                self.0.push((pos, u32::from(power)));
                true
            }
            fn set_and_update(&mut self, pos: BlockPos, state: LightningRodBlock) {
                self.0.push((pos, 10 + u32::from(state.powered)));
            }
            fn update_neighbors(&mut self, pos: BlockPos, front: Direction) {
                assert_eq!(front, Direction::West);
                self.0.push((pos, 20));
            }
            fn schedule_tick(&mut self, pos: BlockPos, delay: u32) {
                self.0.push((pos, 30 + delay));
            }
            fn level_event(&mut self, id: i32, pos: BlockPos, data: i32) {
                assert_eq!((id, data), (3002, 0));
                self.0.push((pos, 40));
            }
        }
        let mut world = World::default();
        let rod = LightningRodBlock::placement(Direction::East, true);
        assert!(rod.strike(&mut world, [0; 3]));
        assert_eq!(
            world.0,
            [
                ([0; 3], 1),
                ([0; 3], 11),
                ([-1, 0, 0], 20),
                ([0; 3], 38),
                ([0; 3], 40)
            ]
        );
        world.0.clear();
        let powered = LightningRodBlock {
            powered: true,
            ..rod
        };
        assert_eq!(powered.direct_signal(Direction::East), 15);
        assert_eq!(powered.direct_signal(Direction::West), 0);
        assert!(powered.tick(&mut world, [0; 3]));
        assert_eq!(world.0, [([0; 3], 0), ([0; 3], 10), ([-1, 0, 0], 20)]);
    }

    #[test]
    fn light_cycle_and_lantern_support() {
        let (light, result) = LightBlock::default().use_without_item(false, true);
        assert_eq!((light.emission(), result), (0, Interaction::SuccessServer));
        assert_eq!(
            light.use_without_item(false, false),
            (light, Interaction::Consume)
        );
        let lantern = LanternBlock::placement(
            [0; 3],
            true,
            [Direction::East, Direction::Down, Direction::Up],
            |p, d| p == [0, 1, 0] && d == Direction::Down,
        )
        .unwrap();
        assert!(lantern.hanging && lantern.waterlogged);
        assert_eq!(lantern.shape().min(Axis::Y), 0.0625);
    }

    #[test]
    fn copper_chest_joins_using_least_oxidized_and_removed_wax() {
        let north = HorizontalDirectionalBlock::NORTH;
        let partner = CopperChestBlock {
            weather: WeatherState::Weathered,
            waxed: true,
            facing: north,
            chest_type: ChestType::Single,
            waterlogged: false,
        };
        let chest =
            CopperChestBlock::from_copper_block("minecraft:exposed_copper", [0; 3], north, |at| {
                (at == [1, 0, 0]).then_some(partner)
            });
        assert_eq!(chest.chest_type, ChestType::Left);
        assert_eq!(chest.variant().id(), "minecraft:exposed_copper_chest");
        let joined = partner.update_neighbor(Direction::West, Some(chest));
        assert_eq!(joined.chest_type, ChestType::Right);
        assert_eq!(joined.variant(), chest.variant());
    }

    #[test]
    fn statue_poses_drive_analog_signal() {
        let mut statue = CopperGolemStatueBlock::placement(
            WeatherState::Oxidized,
            HorizontalDirectionalBlock::NORTH,
            true,
        );
        for signal in 1..=4 {
            assert_eq!(statue.analog_signal(), signal);
            assert_eq!(statue.use_item(true, |_| true).1, Interaction::Pass);
            assert_eq!(statue.use_item(false, |_| false).0, statue);
            statue = statue.use_item(false, |_| true).0;
        }
        assert_eq!(statue.pose, CopperGolemPose::Standing);
    }
}
