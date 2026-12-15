//! Plant survival, growth, particles, and natural block transitions.

use crate::phys::shapes::{Shapes, VoxelShape};
use crate::random::RandomSource;

use super::geometry::{
    HorizontalDirectionalBlock, RotatedPillarBlock, column, cuboid, orient_north,
};
use super::transform::{Mirror, Rotation};
use super::{Axis, BlockPos, Direction, HORIZONTAL, level_event, relative};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BonemealSource {
    Interaction,
    Mob,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BonemealType {
    NeighborSpreader,
    #[default]
    Grower,
}

impl BonemealType {
    pub fn particle_pos(self, pos: BlockPos) -> Option<BlockPos> {
        match self {
            Self::NeighborSpreader => relative(pos, Direction::Up),
            Self::Grower => Some(pos),
        }
    }
}

pub trait BonemealableBlock<W> {
    fn is_valid_target(&self, world: &W, pos: BlockPos, source: BonemealSource) -> bool;
    fn is_successful(
        &self,
        world: &W,
        pos: BlockPos,
        source: BonemealSource,
        random: &mut impl RandomSource,
    ) -> bool;
    fn perform(
        &self,
        world: &mut W,
        pos: BlockPos,
        source: BonemealSource,
        random: &mut impl RandomSource,
    );
    fn bonemeal_type(&self) -> BonemealType {
        BonemealType::Grower
    }
}

pub fn spreadable_neighbor(
    pos: BlockPos,
    directions: impl IntoIterator<Item = Direction>,
    mut empty: impl FnMut(BlockPos) -> bool,
    mut survives: impl FnMut(BlockPos) -> bool,
) -> Option<BlockPos> {
    directions
        .into_iter()
        .filter_map(|d| relative(pos, d))
        .find(|&at| empty(at) && survives(at))
}

pub fn has_spreadable_neighbor(
    pos: BlockPos,
    empty: impl FnMut(BlockPos) -> bool,
    survives: impl FnMut(BlockPos) -> bool,
) -> bool {
    spreadable_neighbor(pos, HORIZONTAL, empty, survives).is_some()
}

pub fn find_spreadable_neighbor(
    pos: BlockPos,
    empty: impl FnMut(BlockPos) -> bool,
    survives: impl FnMut(BlockPos) -> bool,
    random: &mut impl RandomSource,
) -> Option<BlockPos> {
    let mut directions = HORIZONTAL;
    for size in (2..=4).rev() {
        directions.swap(size as usize - 1, random.next_bounded(size) as usize);
    }
    spreadable_neighbor(pos, directions, empty, survives)
}

pub trait FeatureBonemealWorld {
    fn is_air(&self, pos: BlockPos) -> bool;
    fn place_registered_feature(&mut self, id: &str, pos: BlockPos, random: &mut impl RandomSource);
}

pub struct BonemealableFeaturePlacerBlock<'a> {
    pub feature: &'a str,
}

impl<W: FeatureBonemealWorld> BonemealableBlock<W> for BonemealableFeaturePlacerBlock<'_> {
    fn is_valid_target(&self, world: &W, pos: BlockPos, _: BonemealSource) -> bool {
        relative(pos, Direction::Up).is_some_and(|at| world.is_air(at))
    }
    fn is_successful(
        &self,
        _: &W,
        _: BlockPos,
        _: BonemealSource,
        _: &mut impl RandomSource,
    ) -> bool {
        true
    }
    fn perform(
        &self,
        world: &mut W,
        pos: BlockPos,
        _: BonemealSource,
        random: &mut impl RandomSource,
    ) {
        if let Some(above) = relative(pos, Direction::Up) {
            world.place_registered_feature(self.feature, above, random);
        }
    }
    fn bonemeal_type(&self) -> BonemealType {
        BonemealType::NeighborSpreader
    }
}

pub struct VegetationBlock;
impl VegetationBlock {
    pub fn can_survive(pos: BlockPos, supports_vegetation: impl FnOnce(BlockPos) -> bool) -> bool {
        relative(pos, Direction::Down).is_some_and(supports_vegetation)
    }
    pub fn survives_update(survives: bool, physics_event: Option<impl FnOnce() -> bool>) -> bool {
        survives || physics_event.is_some_and(|permit| !permit())
    }
    pub const fn propagates_skylight(fluid_empty: bool) -> bool {
        fluid_empty
    }

    pub const fn pathfindable(air_path: bool, has_collision: bool, inherited: bool) -> bool {
        air_path && !has_collision || inherited
    }
}

pub struct FlowerBlock<E> {
    pub suspicious_effects: Vec<(E, i32)>,
}
impl<E> FlowerBlock<E> {
    pub fn new(effect: E, seconds: f32) -> Self {
        Self {
            suspicious_effects: vec![(effect, (seconds * 20.0).floor() as i32)],
        }
    }
    pub fn shape(offset: [f64; 3]) -> VoxelShape {
        column(6.0, 6.0, 0.0, 10.0).translated(offset)
    }
    pub fn bee_interaction_effect(&self) -> Option<&E> {
        None
    }
}

pub struct CactusFlowerBlock;
impl CactusFlowerBlock {
    pub const fn may_place_on(override_tag: bool, sturdy_center_top: bool) -> bool {
        override_tag || sturdy_center_top
    }
    pub fn shape() -> VoxelShape {
        column(14.0, 14.0, 0.0, 12.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HangingMossBlock {
    pub tip: bool,
}
impl Default for HangingMossBlock {
    fn default() -> Self {
        Self { tip: true }
    }
}

pub trait HangingMossWorld {
    fn is_moss(&self, pos: BlockPos) -> bool;
    fn is_air(&self, pos: BlockPos) -> bool;
    fn inside_build_height(&self, pos: BlockPos) -> bool;
    fn supports_moss(&self, pos: BlockPos) -> bool;
    fn place_moss(&mut self, pos: BlockPos, moss: HangingMossBlock);
    fn destroy_moss_with_drops(&mut self, pos: BlockPos);
}
impl HangingMossBlock {
    pub fn shape(self) -> VoxelShape {
        column(14.0, 14.0, if self.tip { 2.0 } else { 0.0 }, 16.0)
    }
    pub fn can_survive(world: &impl HangingMossWorld, pos: BlockPos) -> bool {
        relative(pos, Direction::Up).is_some_and(|at| world.supports_moss(at) || world.is_moss(at))
    }
    pub fn neighbor_update(world: &impl HangingMossWorld, pos: BlockPos) -> (Self, Option<u32>) {
        let tick = (!Self::can_survive(world, pos)).then_some(1);
        let tip = !relative(pos, Direction::Down).is_some_and(|at| world.is_moss(at));
        (Self { tip }, tick)
    }
    pub fn scheduled_tick(world: &mut impl HangingMossWorld, pos: BlockPos) -> bool {
        if Self::can_survive(world, pos) {
            return false;
        }
        world.destroy_moss_with_drops(pos);
        true
    }

    pub fn get_tip(world: &impl HangingMossWorld, mut pos: BlockPos) -> BlockPos {
        while let Some(next) = relative(pos, Direction::Down).filter(|&at| world.is_moss(at)) {
            pos = next;
        }
        pos
    }
    pub fn idle_sound(
        pos: BlockPos,
        random: &mut impl RandomSource,
        pale_oak_log_or_leaves: impl FnOnce(BlockPos) -> bool,
    ) -> bool {
        random.next_bounded(500) == 0
            && relative(pos, Direction::Up).is_some_and(pale_oak_log_or_leaves)
    }
}
impl<W: HangingMossWorld> BonemealableBlock<W> for HangingMossBlock {
    fn is_valid_target(&self, world: &W, pos: BlockPos, _: BonemealSource) -> bool {
        relative(Self::get_tip(world, pos), Direction::Down)
            .is_some_and(|at| world.is_air(at) && world.inside_build_height(at))
    }
    fn is_successful(
        &self,
        _: &W,
        _: BlockPos,
        _: BonemealSource,
        _: &mut impl RandomSource,
    ) -> bool {
        true
    }
    fn perform(&self, world: &mut W, pos: BlockPos, _: BonemealSource, _: &mut impl RandomSource) {
        if let Some(at) =
            relative(Self::get_tip(world, pos), Direction::Down).filter(|&at| world.is_air(at))
        {
            world.place_moss(at, Self { tip: true });
        }
    }
}

pub trait PumpkinWorld {
    type Item;

    fn carve_loot(&mut self, pos: BlockPos) -> Vec<Self::Item>;
    fn allow_shear(&mut self, pos: BlockPos, drops: &mut Vec<Self::Item>) -> bool;
    fn spawn_carve_drop(&mut self, drop: PumpkinDrop<Self::Item>);
    fn play_carve_sound(&mut self, pos: BlockPos);
    fn set_carved_pumpkin(&mut self, pos: BlockPos, facing: HorizontalDirectionalBlock);
    fn damage_shears(&mut self, amount: u8);
    fn emit_shear_game_event(&mut self, pos: BlockPos);
    fn award_shears_used(&mut self);
}

pub struct PumpkinBlock;
#[derive(Clone, Debug, PartialEq)]
pub struct PumpkinDrop<T> {
    pub item: T,
    pub position: [f64; 3],
    pub velocity: [f64; 3],
}

impl PumpkinBlock {
    pub fn use_item<W: PumpkinWorld>(
        world: &mut W,
        pos: BlockPos,
        clicked: Direction,
        player: HorizontalDirectionalBlock,
        has_shears: bool,
        server_level: bool,
        random: &mut impl RandomSource,
    ) -> super::contracts::Interaction {
        use super::contracts::Interaction;
        if !has_shears {
            return Interaction::TryWithEmptyHand;
        }
        if !server_level {
            return Interaction::Success;
        }
        let facing = HorizontalDirectionalBlock::new(Self::carve_facing(clicked, player))
            .expect("carved pumpkins face horizontally");
        let loot = world.carve_loot(pos);
        let Some(drops) = Self::carve(
            pos,
            facing,
            loot,
            |drops| world.allow_shear(pos, drops),
            random,
        ) else {
            return Interaction::Pass;
        };
        for drop in drops {
            world.spawn_carve_drop(drop);
        }
        world.play_carve_sound(pos);
        world.set_carved_pumpkin(pos, facing);
        world.damage_shears(1);
        world.emit_shear_game_event(pos);
        world.award_shears_used();
        Interaction::Success
    }

    pub const fn carve_facing(clicked: Direction, player: HorizontalDirectionalBlock) -> Direction {
        match clicked.axis() {
            Axis::Y => player.facing().opposite(),
            _ => clicked,
        }
    }

    pub fn carve<T>(
        pos: BlockPos,
        facing: HorizontalDirectionalBlock,
        mut drops: Vec<T>,
        shear_event: impl FnOnce(&mut Vec<T>) -> bool,
        random: &mut impl RandomSource,
    ) -> Option<Vec<PumpkinDrop<T>>> {
        if !shear_event(&mut drops) {
            return None;
        }
        let [x, y, z] = pos.map(f64::from);
        let [dx, _, dz] = facing.facing().step().map(f64::from);
        Some(
            drops
                .into_iter()
                .map(|item| PumpkinDrop {
                    item,
                    position: [x + 0.5 + dx * 0.65, y + 0.1, z + 0.5 + dz * 0.65],
                    velocity: [
                        0.05 * dx + random.next_double() * 0.02,
                        0.05,
                        0.05 * dz + random.next_double() * 0.02,
                    ],
                })
                .collect(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallingParticlesLeavesBlock {
    pub chance: f32,
}
impl FallingParticlesLeavesBlock {
    pub fn particle_position(
        self,
        pos: BlockPos,
        random: &mut impl RandomSource,
        full_face_below: impl FnOnce(BlockPos) -> bool,
    ) -> Option<[f64; 3]> {
        let below = relative(pos, Direction::Down)?;
        if random.next_float() >= self.chance || full_face_below(below) {
            return None;
        }
        let [x, y, z] = pos.map(f64::from);
        Some([x + random.next_double(), y - 0.05, z + random.next_double()])
    }
}

pub struct TintedParticleLeavesBlock {
    pub falling: FallingParticlesLeavesBlock,
}
impl TintedParticleLeavesBlock {
    pub fn particle(
        &self,
        pos: BlockPos,
        random: &mut impl RandomSource,
        full_face_below: impl FnOnce(BlockPos) -> bool,
        tint: impl FnOnce(BlockPos) -> u32,
    ) -> Option<([f64; 3], u32)> {
        Some((
            self.falling
                .particle_position(pos, random, full_face_below)?,
            tint(pos),
        ))
    }
}

pub struct UntintedParticleLeavesBlock<P> {
    pub falling: FallingParticlesLeavesBlock,
    pub leaf_particle: P,
}
impl<P> UntintedParticleLeavesBlock<P> {
    pub fn particle(
        &self,
        pos: BlockPos,
        random: &mut impl RandomSource,
        full_face_below: impl FnOnce(BlockPos) -> bool,
    ) -> Option<([f64; 3], &P)> {
        Some((
            self.falling
                .particle_position(pos, random, full_face_below)?,
            &self.leaf_particle,
        ))
    }
}

pub struct AmethystBlock;
impl AmethystBlock {
    pub fn projectile_hit(client_side: bool, random: &mut impl RandomSource) -> Option<(f32, f32)> {
        (!client_side).then(|| (1.0, 0.5 + random.next_float() * 1.2))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AmethystStage {
    Small,
    Medium,
    Large,
    Cluster,
}
impl AmethystStage {
    pub const fn next(self) -> Option<Self> {
        match self {
            Self::Small => Some(Self::Medium),
            Self::Medium => Some(Self::Large),
            Self::Large => Some(Self::Cluster),
            Self::Cluster => None,
        }
    }

    pub const fn dimensions(self) -> (f64, f64) {
        match self {
            Self::Small => (3.0, 8.0),
            Self::Medium => (4.0, 8.0),
            Self::Large => (5.0, 10.0),
            Self::Cluster => (7.0, 10.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AmethystClusterBlock {
    pub stage: AmethystStage,
    pub facing: Direction,
    pub waterlogged: bool,
}
impl AmethystClusterBlock {
    pub const fn placement(stage: AmethystStage, face: Direction, source_water: bool) -> Self {
        Self {
            stage,
            facing: face,
            waterlogged: source_water,
        }
    }
    pub fn shape(self) -> VoxelShape {
        let (height, width) = self.stage.dimensions();
        let range = width / 2.0;
        orient_north(
            &cuboid(
                [8.0 - range, 8.0 - range, 16.0 - height],
                [8.0 + range, 8.0 + range, 16.0],
            ),
            self.facing,
        )
    }
    pub fn can_survive(
        self,
        pos: BlockPos,
        sturdy: impl FnOnce(BlockPos, Direction) -> bool,
    ) -> bool {
        relative(pos, self.facing.opposite()).is_some_and(|at| sturdy(at, self.facing))
    }
    pub fn survives_update(
        self,
        pos: BlockPos,
        from: Direction,
        sturdy: impl FnOnce(BlockPos, Direction) -> bool,
    ) -> bool {
        from != self.facing.opposite() || self.can_survive(pos, sturdy)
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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AmethystNeighbor {
    Air,
    FullWater,
    FullFlowingWater,
    Bud(AmethystClusterBlock),
    Other,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AmethystGrowth {
    Spread(AmethystClusterBlock),
    Grow(AmethystClusterBlock),
}
pub struct BuddingAmethystBlock;
impl BuddingAmethystBlock {
    pub const GROWTH_CHANCE: i32 = 5;
    pub const fn can_cluster_grow_at(neighbor: AmethystNeighbor) -> bool {
        matches!(
            neighbor,
            AmethystNeighbor::Air
                | AmethystNeighbor::FullWater
                | AmethystNeighbor::FullFlowingWater
        )
    }
    pub fn growth(direction: Direction, neighbor: AmethystNeighbor) -> Option<AmethystGrowth> {
        match neighbor {
            AmethystNeighbor::Air
            | AmethystNeighbor::FullWater
            | AmethystNeighbor::FullFlowingWater => {
                Some(AmethystGrowth::Spread(AmethystClusterBlock {
                    stage: AmethystStage::Small,
                    facing: direction,
                    waterlogged: neighbor == AmethystNeighbor::FullWater,
                }))
            }
            AmethystNeighbor::Bud(bud) if bud.facing == direction => {
                Some(AmethystGrowth::Grow(AmethystClusterBlock {
                    stage: bud.stage.next()?,
                    ..bud
                }))
            }
            _ => None,
        }
    }
    pub fn random_tick(
        pos: BlockPos,
        random: &mut impl RandomSource,
        at: impl FnOnce(BlockPos) -> AmethystNeighbor,
    ) -> Option<(BlockPos, AmethystGrowth)> {
        if random.next_bounded(Self::GROWTH_CHANCE) != 0 {
            return None;
        }
        let direction = Direction::ALL[random.next_bounded(6) as usize];
        let target = relative(pos, direction)?;
        Some((target, Self::growth(direction, at(target))?))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InfestedBlock {
    pub host: &'static str,
    pub infested: &'static str,
    pub pillar: bool,
}

impl InfestedBlock {
    pub const ALL: [Self; 7] = [
        Self {
            host: "minecraft:stone",
            infested: "minecraft:infested_stone",
            pillar: false,
        },
        Self {
            host: "minecraft:cobblestone",
            infested: "minecraft:infested_cobblestone",
            pillar: false,
        },
        Self {
            host: "minecraft:stone_bricks",
            infested: "minecraft:infested_stone_bricks",
            pillar: false,
        },
        Self {
            host: "minecraft:mossy_stone_bricks",
            infested: "minecraft:infested_mossy_stone_bricks",
            pillar: false,
        },
        Self {
            host: "minecraft:cracked_stone_bricks",
            infested: "minecraft:infested_cracked_stone_bricks",
            pillar: false,
        },
        Self {
            host: "minecraft:chiseled_stone_bricks",
            infested: "minecraft:infested_chiseled_stone_bricks",
            pillar: false,
        },
        Self {
            host: "minecraft:deepslate",
            infested: "minecraft:infested_deepslate",
            pillar: true,
        },
    ];
    pub const EXPLOSION_RESISTANCE: f32 = 0.75;
    pub fn from_host(host: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|block| block.host == host)
    }
    pub fn from_infested(infested: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|block| block.infested == infested)
    }
    pub fn destroy_time(host_time: f32) -> f32 {
        host_time / 2.0
    }
    pub const fn spawn_on_break(block_drops: bool, protected_tool: bool) -> bool {
        block_drops && !protected_tool
    }
    pub fn infestation_spawn_position([x, y, z]: BlockPos) -> [f64; 3] {
        [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]
    }
    pub fn copy_axis(self, axis: Option<Axis>) -> Option<Axis> {
        self.pillar.then(|| axis.unwrap_or(Axis::Y))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InfestedRotatedPillarBlock(pub RotatedPillarBlock);

pub struct MudBlock;
impl MudBlock {
    pub const SHADE_BRIGHTNESS: f32 = 0.2;
    pub fn collision_shape() -> VoxelShape {
        column(16.0, 16.0, 0.0, 14.0)
    }
    pub fn support_shape() -> VoxelShape {
        Shapes::block()
    }
    pub fn visual_shape() -> VoxelShape {
        Shapes::block()
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HayBlock(pub RotatedPillarBlock);
impl HayBlock {
    pub const FALL_DAMAGE_MULTIPLIER: f32 = 0.2;
}

pub struct CryingObsidianBlock;
impl CryingObsidianBlock {
    pub fn tear(
        pos: BlockPos,
        occludes: bool,
        sturdy: impl FnOnce(BlockPos, Direction) -> bool,
        random: &mut impl RandomSource,
    ) -> Option<[f64; 3]> {
        if random.next_bounded(5) != 0 {
            return None;
        }
        let side = Direction::ALL[random.next_bounded(6) as usize];
        if side == Direction::Up {
            return None;
        }
        let neighbor = relative(pos, side)?;
        if occludes && sturdy(neighbor, side.opposite()) {
            return None;
        }
        let step = side.step();
        Some(std::array::from_fn(|i| {
            let base = f64::from(pos[i]);
            let step = step[i];
            base + if step == 0 {
                random.next_double()
            } else {
                0.5 + f64::from(step) * 0.6
            }
        }))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SnifferEggBlock {
    #[default]
    Uncracked,
    Cracked,
    Ready,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SnifferHatchTimes {
    pub regular: Option<i32>,
    pub boosted: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnifferEggTick {
    Grow {
        egg: SnifferEggBlock,
        sound_pitch: f32,
    },
    Hatch {
        sound_pitch: f32,
        spawn_at: [f64; 3],
    },
    Retry,
}

pub trait SnifferEggWorld {
    type Sniffer;

    fn hatch_boost_block(&self, pos: BlockPos) -> bool;
    fn hatch_times(&self) -> SnifferHatchTimes;
    fn random(&mut self) -> &mut impl RandomSource;
    fn level_event(&mut self, id: i32, pos: BlockPos, data: i32);
    fn block_place_event(&mut self, pos: BlockPos, egg: SnifferEggBlock);
    fn schedule_egg_tick(&mut self, pos: BlockPos, delay: i32);
    /// Apply the grow event and install the new state when accepted.
    fn grow_egg(&mut self, pos: BlockPos, egg: SnifferEggBlock) -> bool;
    fn allow_hatch(&mut self, pos: BlockPos) -> bool;
    fn play_sound(&mut self, pos: BlockPos, sound: &'static str, volume: f32, pitch: f32);
    fn destroy_egg_without_drops(&mut self, pos: BlockPos);
    fn create_sniffer(&mut self) -> Option<Self::Sniffer>;
    fn add_baby_sniffer_from_egg(&mut self, sniffer: Self::Sniffer, center: [f64; 3], yaw: f32);
}

impl SnifferEggBlock {
    pub const MAX_HATCH: u8 = 2;
    pub const REGULAR_TICKS: i32 = 24_000;
    pub const BOOSTED_TICKS: i32 = 12_000;
    pub const RANDOM_OFFSET: i32 = 300;
    pub const fn hatch_level(self) -> u8 {
        self as u8
    }
    pub const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }

    pub fn shape() -> VoxelShape {
        column(14.0, 12.0, 0.0, 16.0)
    }

    pub fn hatch_delay(
        boosted: bool,
        config: SnifferHatchTimes,
        random: &mut impl RandomSource,
    ) -> i32 {
        let total = if boosted {
            config.boosted.unwrap_or(Self::BOOSTED_TICKS)
        } else {
            config.regular.unwrap_or(Self::REGULAR_TICKS)
        };
        total / 3 + random.next_bounded(Self::RANDOM_OFFSET)
    }

    pub const fn placement_event(boosted: bool, client_side: bool) -> Option<i32> {
        if boosted && !client_side {
            Some(level_event::PARTICLES_EGG_CRACK)
        } else {
            None
        }
    }

    pub fn tick(
        self,
        pos: BlockPos,
        permit: impl FnOnce(Option<Self>) -> bool,
        random: &mut impl RandomSource,
    ) -> SnifferEggTick {
        let next = match self {
            Self::Uncracked => Some(Self::Cracked),
            Self::Cracked => Some(Self::Ready),
            Self::Ready => None,
        };
        if !permit(next) {
            return SnifferEggTick::Retry;
        }
        let sound_pitch = 0.9 + random.next_float() * 0.2;
        match next {
            Some(egg) => SnifferEggTick::Grow { egg, sound_pitch },
            None => SnifferEggTick::Hatch {
                sound_pitch,
                spawn_at: pos.map(|v| f64::from(v) + 0.5),
            },
        }
    }

    pub fn on_place(self, pos: BlockPos, client_side: bool, world: &mut impl SnifferEggWorld) {
        let boosted = relative(pos, Direction::Down).is_some_and(|at| world.hatch_boost_block(at));
        if let Some(id) = Self::placement_event(boosted, client_side) {
            world.level_event(id, pos, 0);
        }
        let times = world.hatch_times();
        world.block_place_event(pos, self);
        let delay = Self::hatch_delay(boosted, times, world.random());
        world.schedule_egg_tick(pos, delay);
    }

    pub fn scheduled_tick(
        self,
        pos: BlockPos,
        world: &mut impl SnifferEggWorld,
        tick_random: &mut impl RandomSource,
    ) -> SnifferEggTick {
        let result = self.tick(
            pos,
            |next| match next {
                Some(egg) => {
                    if !world.grow_egg(pos, egg) {
                        return false;
                    }
                    egg.on_place(pos, false, world);
                    true
                }
                None => world.allow_hatch(pos),
            },
            tick_random,
        );
        match result {
            SnifferEggTick::Grow { sound_pitch, .. } => {
                world.play_sound(pos, "minecraft:block.sniffer_egg.crack", 0.7, sound_pitch)
            }
            SnifferEggTick::Hatch {
                sound_pitch,
                spawn_at,
            } => {
                world.play_sound(pos, "minecraft:block.sniffer_egg.hatch", 0.7, sound_pitch);
                world.destroy_egg_without_drops(pos);
                if let Some(sniffer) = world.create_sniffer() {
                    let yaw = Self::spawn_yaw(world.random());
                    world.add_baby_sniffer_from_egg(sniffer, spawn_at, yaw);
                }
            }
            SnifferEggTick::Retry => {
                let boosted =
                    relative(pos, Direction::Down).is_some_and(|at| world.hatch_boost_block(at));
                let times = world.hatch_times();
                let delay = Self::hatch_delay(boosted, times, world.random());
                world.schedule_egg_tick(pos, delay);
            }
        }
        result
    }

    pub fn spawn_yaw(random: &mut impl RandomSource) -> f32 {
        let angle = random.next_float() * 360.0;
        if angle >= 180.0 { angle - 360.0 } else { angle }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::LegacyRandomSource;
    use AmethystGrowth::*;
    use AmethystNeighbor::*;
    use AmethystStage::*;

    #[test]
    fn budding_amethyst_advances_only_matching_facing_and_preserves_water() {
        let side = Direction::East;
        let Some(Spread(mut bud)) = BuddingAmethystBlock::growth(side, FullWater) else {
            panic!("missing spread");
        };
        assert_eq!(bud.stage, Small);
        assert!(bud.waterlogged);
        for stage in [Medium, Large, Cluster] {
            assert_eq!(
                BuddingAmethystBlock::growth(Direction::West, Bud(bud)),
                None
            );
            let Some(Grow(next)) = BuddingAmethystBlock::growth(side, Bud(bud)) else {
                panic!("missing stage");
            };
            assert_eq!(next, AmethystClusterBlock { stage, ..bud });
            bud = next;
        }
        assert_eq!(BuddingAmethystBlock::growth(side, Bud(bud)), None);
        assert_eq!(Small.dimensions(), (3.0, 8.0));
        assert_eq!(
            BuddingAmethystBlock::growth(side, FullFlowingWater),
            Some(Spread(AmethystClusterBlock {
                stage: Small,
                facing: side,
                waterlogged: false,
            }))
        );
        assert!(BuddingAmethystBlock::can_cluster_grow_at(FullFlowingWater));
    }

    #[test]
    fn infestation_is_a_bijection_with_a_pillar_axis() {
        for family in InfestedBlock::ALL {
            assert_eq!(InfestedBlock::from_host(family.host), Some(family));
            assert_eq!(InfestedBlock::from_infested(family.infested), Some(family));
            assert_eq!(
                family.copy_axis(Some(Axis::X)),
                family.pillar.then_some(Axis::X)
            );
        }
        assert!(InfestedBlock::from_host("minecraft:dirt").is_none());
        assert!(!InfestedBlock::spawn_on_break(true, true));
    }

    #[test]
    fn sniffer_hatch_retries_and_schedules_each_successful_growth() {
        #[derive(Debug, PartialEq)]
        enum Effect {
            Level(i32),
            Place(u8),
            Schedule(i32),
            Grow(u8),
            AllowHatch,
            Sound(&'static str),
            Destroy,
            Create,
            Spawn,
        }
        struct World {
            random: LegacyRandomSource,
            effects: Vec<Effect>,
            permit: bool,
        }
        impl SnifferEggWorld for World {
            type Sniffer = ();
            fn hatch_boost_block(&self, pos: BlockPos) -> bool {
                pos == [0, -1, 0]
            }
            fn hatch_times(&self) -> SnifferHatchTimes {
                SnifferHatchTimes::default()
            }
            fn random(&mut self) -> &mut impl RandomSource {
                &mut self.random
            }
            fn level_event(&mut self, id: i32, _: BlockPos, _: i32) {
                self.effects.push(Effect::Level(id));
            }
            fn block_place_event(&mut self, _: BlockPos, egg: SnifferEggBlock) {
                self.effects.push(Effect::Place(egg.hatch_level()));
            }
            fn schedule_egg_tick(&mut self, _: BlockPos, delay: i32) {
                self.effects.push(Effect::Schedule(delay));
            }
            fn grow_egg(&mut self, _: BlockPos, egg: SnifferEggBlock) -> bool {
                self.effects.push(Effect::Grow(egg.hatch_level()));
                self.permit
            }
            fn allow_hatch(&mut self, _: BlockPos) -> bool {
                self.effects.push(Effect::AllowHatch);
                self.permit
            }
            fn play_sound(&mut self, _: BlockPos, sound: &'static str, _: f32, _: f32) {
                self.effects.push(Effect::Sound(sound));
            }
            fn destroy_egg_without_drops(&mut self, _: BlockPos) {
                self.effects.push(Effect::Destroy);
            }
            fn create_sniffer(&mut self) -> Option<()> {
                self.effects.push(Effect::Create);
                Some(())
            }
            fn add_baby_sniffer_from_egg(&mut self, _: (), center: [f64; 3], yaw: f32) {
                assert_eq!(center, [0.5; 3]);
                assert!((-180.0..180.0).contains(&yaw));
                self.effects.push(Effect::Spawn);
            }
        }
        let mut world = World {
            random: LegacyRandomSource::new(11),
            effects: vec![],
            permit: false,
        };
        let mut tick_random = LegacyRandomSource::new(14);
        let pos = [0; 3];
        SnifferEggBlock::Uncracked.on_place(pos, false, &mut world);
        assert!(matches!(
            world.effects.as_slice(),
            [
                Effect::Level(3009),
                Effect::Place(0),
                Effect::Schedule(4000..=4299)
            ]
        ));
        world.effects.clear();
        SnifferEggBlock::Uncracked.scheduled_tick(pos, &mut world, &mut tick_random);
        assert!(matches!(
            world.effects.as_slice(),
            [Effect::Grow(1), Effect::Schedule(4000..=4299)]
        ));
        world.permit = true;
        world.effects.clear();
        SnifferEggBlock::Cracked.scheduled_tick(pos, &mut world, &mut tick_random);
        assert!(matches!(
            world.effects.as_slice(),
            [
                Effect::Grow(2),
                Effect::Level(3009),
                Effect::Place(2),
                Effect::Schedule(4000..=4299),
                Effect::Sound("minecraft:block.sniffer_egg.crack")
            ]
        ));
        world.effects.clear();
        SnifferEggBlock::Ready.scheduled_tick(pos, &mut world, &mut tick_random);
        assert_eq!(
            world.effects,
            [
                Effect::AllowHatch,
                Effect::Sound("minecraft:block.sniffer_egg.hatch"),
                Effect::Destroy,
                Effect::Create,
                Effect::Spawn
            ]
        );
    }

    #[test]
    fn sniffer_egg_ticks_use_three_stages_and_moss_delay() {
        let mut random = LegacyRandomSource::new(62);
        let config = SnifferHatchTimes::default();
        let regular = SnifferEggBlock::hatch_delay(false, config, &mut random.clone());
        let fast = SnifferEggBlock::hatch_delay(true, config, &mut random);
        assert!((8000..8300).contains(&regular));
        assert_eq!(regular - fast, 4000);
        assert_eq!(SnifferEggBlock::placement_event(true, false), Some(3009));
        let egg = SnifferEggBlock::default();
        assert_eq!(
            egg.tick([0; 3], |_| false, &mut random),
            SnifferEggTick::Retry
        );
        let SnifferEggTick::Grow { egg, .. } = egg.tick([0; 3], |_| true, &mut random) else {
            panic!("first crack");
        };
        assert_eq!(egg.hatch_level(), 1);
        let SnifferEggTick::Grow { egg, .. } = egg.tick([0; 3], |_| true, &mut random) else {
            panic!("second crack");
        };
        assert_eq!(egg.hatch_level(), 2);
        assert!(matches!(
            egg.tick([0; 3], |next| next.is_none(), &mut random),
            SnifferEggTick::Hatch {
                spawn_at: [0.5, 0.5, 0.5],
                ..
            }
        ));
    }
}
