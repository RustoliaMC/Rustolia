use std::collections::BTreeMap;

use super::blockscan::{
    BlockMatcher, BlockSection, BoxBlockMatcher, OrderedBlockMatcher, SectionReader,
};
use super::collision::shape_bounds;
use super::material::{Fluid, FluidState};
use super::{
    Aabb, BlockPos, ChunkPos, ClipBlock, CollisionContext, CollisionGetter, Difficulty, Direction,
    LevelHeightAccessor, LightLayer, StructureManager, Vec3, VoxelShape,
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BlockEventData<B> {
    pub pos: BlockPos,
    pub block: B,
    pub param_a: i32,
    pub param_b: i32,
}

pub trait ItemLike {
    type Item;
    fn as_item(&self) -> &Self::Item;
}

#[derive(Clone, Debug)]
pub struct NoiseColumn<S> {
    min_y: i32,
    blocks: Vec<S>,
    air: S,
}

impl<S> NoiseColumn<S> {
    pub fn new(min_y: i32, blocks: Vec<S>, air: S) -> Self {
        Self { min_y, blocks, air }
    }

    pub fn block(&self, y: i32) -> &S {
        usize::try_from(i64::from(y) - i64::from(self.min_y))
            .ok()
            .and_then(|index| self.blocks.get(index))
            .unwrap_or(&self.air)
    }

    pub fn set_block(&mut self, y: i32, state: S) -> Result<(), i32> {
        let index = usize::try_from(i64::from(y) - i64::from(self.min_y)).map_err(|_| y)?;
        *self.blocks.get_mut(index).ok_or(y)? = state;
        Ok(())
    }
}

pub trait BlockAndLightGetter: CollisionGetter + LevelHeightAccessor {
    type BlockEntity;

    fn brightness(&self, layer: LightLayer, pos: BlockPos) -> u8;

    fn block_entity(&self, _pos: BlockPos) -> Option<&Self::BlockEntity> {
        None
    }
    fn fluid_at(&self, pos: BlockPos) -> FluidState {
        self.fluid_state(&self.state(pos))
    }
    fn fluid_if_loaded(&self, pos: BlockPos) -> Option<FluidState> {
        self.loaded_state(pos).map(|s| self.fluid_state(&s))
    }

    fn raw_brightness(&self, pos: BlockPos, darkening: u8) -> u8 {
        self.brightness(LightLayer::Sky, pos)
            .saturating_sub(darkening)
            .max(self.brightness(LightLayer::Block, pos))
    }

    fn can_see_sky(&self, pos: BlockPos) -> bool {
        self.brightness(LightLayer::Sky, pos) >= 15
    }
    fn light_emission(&self, _pos: BlockPos) -> u8 {
        0
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyBlockGetter;

impl LevelHeightAccessor for EmptyBlockGetter {
    fn min_y(&self) -> i32 {
        0
    }
    fn height(&self) -> i32 {
        0
    }
}

impl CollisionGetter for EmptyBlockGetter {
    type State = &'static str;
    type Chunk = ();

    fn air_state(&self) -> Self::State {
        "minecraft:air"
    }

    fn chunk_for_collisions(&self, _pos: ChunkPos) -> Option<Self::Chunk> {
        Some(())
    }
    fn block_state(&self, (): Self::Chunk, _pos: BlockPos) -> Self::State {
        self.air_state()
    }
    fn block_key<'a>(&self, state: &'a Self::State) -> &'a str {
        state
    }

    fn block_shape(
        &self,
        _state: &Self::State,
        _pos: BlockPos,
        _mode: ClipBlock,
        _context: CollisionContext,
    ) -> VoxelShape {
        vec![]
    }
}

impl BlockAndLightGetter for EmptyBlockGetter {
    type BlockEntity = ();
    fn brightness(&self, _layer: LightLayer, _pos: BlockPos) -> u8 {
        0
    }
}

pub trait SignalGetter {
    fn direct_signal_at(&self, pos: BlockPos, direction: Direction) -> u8;
    fn weak_signal_at(&self, pos: BlockPos, direction: Direction) -> u8;
    fn is_redstone_conductor(&self, pos: BlockPos) -> bool;
    fn signal_kind(&self, pos: BlockPos) -> SignalKind;
    fn own_signal_at(&self, _pos: BlockPos) -> u8 {
        0
    }
    fn signals_disabled(&self) -> bool {
        false
    }

    fn direct_signal(&self, pos: BlockPos, direction: Direction) -> u8 {
        if self.signals_disabled() {
            0
        } else {
            self.direct_signal_at(pos, direction)
        }
    }

    fn direct_signal_to(&self, pos: BlockPos) -> u8 {
        let mut best = 0;
        for direction in Direction::ALL {
            best = best.max(self.direct_signal(direction.offset(pos), direction));
            if best >= 15 {
                break;
            }
        }
        best
    }

    fn control_input_signal(&self, pos: BlockPos, direction: Direction, only_diodes: bool) -> u8 {
        if self.signals_disabled() {
            return 0;
        }
        match self.signal_kind(pos) {
            SignalKind::Diode => self.direct_signal(pos, direction),
            _ if only_diodes => 0,
            SignalKind::Constant => 15,
            SignalKind::Wire(power) => power,
            SignalKind::Source => self.direct_signal(pos, direction),
            SignalKind::None => 0,
        }
    }

    fn signal(&self, pos: BlockPos, direction: Direction) -> u8 {
        if self.signals_disabled() {
            return 0;
        }
        let signal = self.weak_signal_at(pos, direction);
        if self.is_redstone_conductor(pos) {
            signal.max(self.direct_signal_to(pos))
        } else {
            signal
        }
    }

    fn has_signal(&self, pos: BlockPos, direction: Direction) -> bool {
        self.signal(pos, direction) > 0
    }

    fn has_neighbor_signal(&self, pos: BlockPos) -> bool {
        Direction::ALL
            .into_iter()
            .any(|direction| self.has_signal(direction.offset(pos), direction))
    }

    fn best_neighbor_signal(&self, pos: BlockPos) -> u8 {
        let mut best = 0;
        for direction in Direction::ALL {
            best = best.max(self.signal(direction.offset(pos), direction));
            if best >= 15 {
                return 15;
            }
        }
        best
    }

    fn best_own_or_neighbor_signal(&self, pos: BlockPos) -> u8 {
        if self.signals_disabled() {
            return 0;
        }
        let own = if self.signal_kind(pos) == SignalKind::None {
            0
        } else {
            self.own_signal_at(pos)
        };
        self.best_neighbor_signal(pos).max(own)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignalKind {
    None,
    Diode,
    Constant,
    Wire(u8),
    Source,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Heightmap {
    WorldSurfaceWorldGen,
    WorldSurface,
    OceanFloorWorldGen,
    OceanFloor,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

pub trait LevelSimulatedReader {
    type SimulatedState;
    fn is_state_at(
        &self,
        pos: BlockPos,
        predicate: impl FnOnce(&Self::SimulatedState) -> bool,
    ) -> bool;
    fn is_fluid_at(&self, pos: BlockPos, predicate: impl FnOnce(FluidState) -> bool) -> bool;
    fn heightmap_pos(&self, kind: Heightmap, pos: BlockPos) -> BlockPos;
}

pub trait LevelReader: BlockAndLightGetter {
    type Biome;
    type RegistryAccess;
    type EnvironmentAttributes;

    fn has_chunk(&self, pos: ChunkPos) -> bool;
    fn height_at(&self, kind: Heightmap, x: i32, z: i32) -> i32;
    fn sky_darken(&self) -> u8;
    fn sea_level(&self) -> i32;
    fn ambient_light(&self) -> f32;
    fn is_client_side(&self) -> bool;
    fn biome_at(&self, pos: BlockPos) -> Self::Biome;
    fn uncached_noise_biome(&self, quart: BlockPos) -> Self::Biome;
    fn registry_access(&self) -> &Self::RegistryAccess;
    fn environment_attributes(&self) -> &Self::EnvironmentAttributes;
    fn enabled_features(&self) -> &std::collections::BTreeSet<String>;

    fn chunk_noise_biome(&self, _chunk: ChunkPos, _quart: BlockPos) -> Option<Self::Biome> {
        None
    }

    fn noise_biome(&self, quart: BlockPos) -> Self::Biome {
        let chunk = ChunkPos::new(quart[0] >> 2, quart[2] >> 2);
        self.chunk_noise_biome(chunk, quart)
            .unwrap_or_else(|| self.uncached_noise_biome(quart))
    }

    fn owns_chunk(&self, _pos: ChunkPos) -> bool {
        true
    }
    fn light_dampening(&self, _state: &Self::State) -> u8 {
        0
    }
    fn is_liquid_block(&self, state: &Self::State) -> bool {
        matches!(self.block_key(state), "minecraft:water" | "minecraft:lava")
    }
    fn is_air(&self, state: &Self::State) -> bool {
        matches!(
            self.block_key(state),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }

    fn heightmap_position(&self, kind: Heightmap, [x, _, z]: BlockPos) -> BlockPos {
        [x, self.height_at(kind, x, z), z]
    }

    fn is_empty_block(&self, pos: BlockPos) -> bool {
        self.is_air(&self.state(pos))
    }
    fn is_water_at(&self, pos: BlockPos) -> bool {
        self.fluid_at(pos).fluid().is_water()
    }

    fn can_see_sky_from_below_water(&self, [x, y, z]: BlockPos) -> bool {
        let sea = self.sea_level();
        if y >= sea {
            return self.can_see_sky([x, y, z]);
        }
        self.can_see_sky([x, sea, z])
            && (y.saturating_add(1)..sea).rev().all(|scan| {
                let state = self.state([x, scan, z]);
                self.light_dampening(&state) == 0 || self.is_liquid_block(&state)
            })
    }

    fn max_local_raw_brightness(&self, [x, y, z]: BlockPos, darkening: u8) -> u8 {
        let limits = -30_000_000..30_000_000;
        if limits.contains(&x) && limits.contains(&z) {
            self.raw_brightness([x, y, z], darkening)
        } else {
            15
        }
    }

    fn effective_sky_brightness(&self, pos: BlockPos) -> u8 {
        self.brightness(LightLayer::Sky, pos)
            .saturating_sub(self.sky_darken())
    }

    fn light_level_dependent_magic_value(&self, pos: BlockPos) -> f32 {
        let v = f32::from(self.max_local_raw_brightness(pos, self.sky_darken())) / 15.0;
        let curved = v / (4.0 - 3.0 * v);
        curved + self.ambient_light() * (1.0 - curved)
    }

    fn pathfinding_cost_from_light_levels(&self, pos: BlockPos) -> f32 {
        self.light_level_dependent_magic_value(pos) - 0.5
    }

    fn has_chunk_at(&self, pos: BlockPos) -> bool {
        self.has_chunk(ChunkPos::containing(pos))
    }

    fn has_chunks_at(&self, from: BlockPos, to: BlockPos) -> bool {
        to[1] >= self.min_y() && from[1] <= self.max_y() && self.check_chunks(from, to, false)
    }

    fn has_and_owns_chunks_at(&self, from: BlockPos, to: BlockPos) -> bool {
        self.check_chunks(from, to, true)
    }

    fn check_chunks(&self, from: BlockPos, to: BlockPos, ownership: bool) -> bool {
        let from = ChunkPos::containing(from);
        let to = ChunkPos::containing(to);
        (from.x..=to.x).all(|x| {
            (from.z..=to.z).all(|z| {
                let pos = ChunkPos::new(x, z);
                self.has_chunk(pos) && (!ownership || self.owns_chunk(pos))
            })
        })
    }

    fn states_if_loaded(&self, bounds: Aabb) -> impl Iterator<Item = Self::State> {
        let low = bounds.min.map(|n| n.floor() as i32);
        let high = bounds.max.map(|n| n.floor() as i32);
        self.has_chunks_at(low, high)
            .then_some(low[2]..=high[2])
            .into_iter()
            .flatten()
            .flat_map(move |z| {
                (low[1]..=high[1])
                    .flat_map(move |y| (low[0]..=high[0]).map(move |x| self.state([x, y, z])))
            })
    }

    fn find_blocks_in(&self, from: BlockPos, to: BlockPos) -> BoxBlockMatcher<'_, Self>
    where
        Self: SectionReader,
    {
        BoxBlockMatcher::new(self, from, to)
    }

    fn find_blocks_ordered<I>(&self, positions: I) -> OrderedBlockMatcher<'_, Self, I>
    where
        Self: SectionReader,
        I: Clone + IntoIterator<Item = BlockPos>,
    {
        OrderedBlockMatcher::new(self, positions)
    }

    fn find_blocks_in_manhattan(
        &self,
        origin: BlockPos,
        range: i32,
    ) -> OrderedBlockMatcher<'_, Self, impl Clone + Iterator<Item = BlockPos>>
    where
        Self: SectionReader,
    {
        self.find_blocks_ordered(manhattan_ordered(origin, [range; 3], i64::from(range)))
    }

    fn find_blocks_in_box_by_manhattan_distance(
        &self,
        origin: BlockPos,
        horizontal: i32,
        vertical: i32,
    ) -> OrderedBlockMatcher<'_, Self, impl Clone + Iterator<Item = BlockPos>>
    where
        Self: SectionReader,
    {
        self.find_blocks_ordered(manhattan_ordered(
            origin,
            [horizontal, vertical, horizontal],
            i64::from(horizontal) * 2 + i64::from(vertical),
        ))
    }

    fn contains_any_liquid(&self, bounds: Aabb) -> bool
    where
        Self: SectionReader<Section: BlockSection<State = Self::State>>,
    {
        self.find_blocks_in(
            bounds.min.map(|n| n.floor() as i32),
            bounds.max.map(|n| n.floor() as i32),
        )
        .filter_state(|state| !self.fluid_state(state).is_empty())
        .any_matched()
    }
}

fn manhattan_ordered(
    origin: BlockPos,
    reach: BlockPos,
    depth: i64,
) -> impl Clone + Iterator<Item = BlockPos> {
    let [reach_x, reach_y, reach_z] = reach.map(i64::from);
    (0..=depth).flat_map(move |current| {
        let max_x = reach_x.min(current);
        (-max_x..=max_x).flat_map(move |x| {
            let left = current - x.abs();
            let max_y = reach_y.min(left);
            (-max_y..=max_y).flat_map(move |y| {
                let z = left - y.abs();
                let pos = |z: i64| {
                    let step = [x, y, z];
                    std::array::from_fn(|i| origin[i].wrapping_add(step[i] as i32))
                };
                [
                    (z <= reach_z).then(|| pos(z)),
                    (z != 0 && z <= reach_z).then(|| pos(-z)),
                ]
                .into_iter()
                .flatten()
            })
        })
    })
}

impl<W: LevelReader> LevelSimulatedReader for W {
    type SimulatedState = W::State;

    fn is_state_at(
        &self,
        pos: BlockPos,
        predicate: impl FnOnce(&Self::SimulatedState) -> bool,
    ) -> bool {
        predicate(&self.state(pos))
    }

    fn is_fluid_at(&self, pos: BlockPos, predicate: impl FnOnce(FluidState) -> bool) -> bool {
        predicate(self.fluid_at(pos))
    }

    fn heightmap_pos(&self, kind: Heightmap, pos: BlockPos) -> BlockPos {
        self.heightmap_position(kind, pos)
    }
}

pub trait LevelWriter {
    type WrittenState;
    type Entity;

    fn set_block(
        &mut self,
        pos: BlockPos,
        state: Self::WrittenState,
        flags: u32,
        limit: i32,
    ) -> bool;
    fn remove_block(&mut self, pos: BlockPos, moved_by_piston: bool) -> bool;
    fn destroy_block(
        &mut self,
        pos: BlockPos,
        drops: bool,
        breaker: Option<u64>,
        limit: i32,
    ) -> bool;
    fn add_fresh_entity(&mut self, _entity: Self::Entity, _reason: &str) -> bool {
        false
    }

    fn set_block_with_flags(
        &mut self,
        pos: BlockPos,
        state: Self::WrittenState,
        flags: u32,
    ) -> bool {
        self.set_block(pos, state, flags, 512)
    }

    fn set_block_and_update(&mut self, pos: BlockPos, state: Self::WrittenState) -> bool {
        self.set_block_with_flags(pos, state, 3)
    }

    fn destroy_block_with_drops(
        &mut self,
        pos: BlockPos,
        drops: bool,
        breaker: Option<u64>,
    ) -> bool {
        self.destroy_block(pos, drops, breaker, 512)
    }
}

pub trait LevelSimulatedRW:
    LevelSimulatedReader + LevelWriter<WrittenState = Self::SimulatedState>
{
}
impl<W: LevelSimulatedReader + LevelWriter<WrittenState = W::SimulatedState>> LevelSimulatedRW
    for W
{
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
#[repr(i8)]
pub enum TickPriority {
    ExtremelyHigh = -3,
    VeryHigh,
    High,
    #[default]
    Normal,
    Low,
    VeryLow,
    ExtremelyLow,
}

impl TickPriority {
    pub const fn by_value(value: i32) -> Self {
        match value {
            ..=-3 => Self::ExtremelyHigh,
            -2 => Self::VeryHigh,
            -1 => Self::High,
            0 => Self::Normal,
            1 => Self::Low,
            2 => Self::VeryLow,
            _ => Self::ExtremelyLow,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledTick<T> {
    pub pos: BlockPos,
    pub kind: T,
    pub trigger_tick: i64,
    pub priority: TickPriority,
    pub sub_tick_order: i64,
}

pub trait ScheduledTickAccess {
    type Block;

    fn redstone_game_time(&self) -> i64;
    fn next_sub_tick_count(&mut self) -> i64;
    fn submit_block_tick(&mut self, tick: ScheduledTick<Self::Block>);
    fn submit_fluid_tick(&mut self, tick: ScheduledTick<Fluid>);

    fn create_tick<T>(
        &mut self,
        pos: BlockPos,
        kind: T,
        delay: i32,
        priority: TickPriority,
    ) -> ScheduledTick<T> {
        ScheduledTick {
            pos,
            kind,
            trigger_tick: self.redstone_game_time().wrapping_add(i64::from(delay)),
            priority,
            sub_tick_order: self.next_sub_tick_count(),
        }
    }

    fn schedule_block_tick(
        &mut self,
        pos: BlockPos,
        kind: Self::Block,
        delay: i32,
        priority: TickPriority,
    ) {
        let tick = self.create_tick(pos, kind, delay, priority);
        self.submit_block_tick(tick);
    }

    fn schedule_fluid_tick(
        &mut self,
        pos: BlockPos,
        kind: Fluid,
        delay: i32,
        priority: TickPriority,
    ) {
        let tick = self.create_tick(pos, kind, delay, priority);
        self.submit_fluid_tick(tick);
    }
}

pub trait CommonLevelAccessor:
    LevelReader + EntityGetter + LevelSimulatedRW<SimulatedState = Self::State>
{
    fn block_entity_matching(
        &self,
        pos: BlockPos,
        matches: impl FnOnce(&Self::BlockEntity) -> bool,
    ) -> Option<&Self::BlockEntity> {
        self.block_entity(pos).filter(|entity| matches(entity))
    }
}

pub trait LevelAccessor: CommonLevelAccessor + ScheduledTickAccess {
    type Random;
    fn game_time(&self) -> i64;
    fn difficulty(&self) -> Difficulty;
    fn random(&mut self) -> &mut Self::Random;

    fn update_neighbors_at(&mut self, _pos: BlockPos, _source: Self::Block) {}
    fn neighbor_shape_changed(
        &mut self,
        direction: Direction,
        pos: BlockPos,
        neighbor: BlockPos,
        state: Self::State,
        flags: u32,
        remaining: i32,
    );
    fn play_sound(&mut self, sound: LevelSound<'_>);
    fn add_particle(&mut self, particle: &str, position: Vec3, velocity: Vec3);
    fn level_event(&mut self, source: Option<u64>, id: i32, pos: BlockPos, data: i32);
    fn game_event(
        &mut self,
        kind: &str,
        pos: Vec3,
        source: Option<u64>,
        state: Option<Self::State>,
    );
}

pub struct LevelSound<'a> {
    pub except: Option<u64>,
    pub pos: BlockPos,
    pub sound: &'a str,
    pub source: &'a str,
    pub volume: f32,
    pub pitch: f32,
}

pub trait ServerLevelAccessor: LevelAccessor {
    type ServerLevel;
    type DifficultyAt;

    fn server_level(&self) -> &Self::ServerLevel;
    fn structure_manager(&self) -> &StructureManager;
    fn current_difficulty_at(&self, pos: BlockPos) -> Self::DifficultyAt;

    fn add_fresh_entity_with_passengers(
        &mut self,
        entities: impl IntoIterator<Item = Self::Entity>,
        reason: &str,
    ) {
        for entity in entities {
            self.add_fresh_entity(entity, reason);
        }
    }
}

pub trait WorldGenLevel: ServerLevelAccessor {
    fn seed(&self) -> i64;
    fn ensure_can_write(&self, _pos: BlockPos) -> bool {
        true
    }
    fn set_currently_generating(&mut self, _description: Option<&dyn Fn() -> String>) {}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityView {
    pub id: u64,
    pub uuid: u128,
    pub pos: Vec3,
    pub bounds: Aabb,
    pub vehicle: Option<u64>,
    pub removed: bool,
    pub blocks_building: bool,
    pub spectator: bool,
    pub creative: bool,
    pub alive: bool,
    pub affects_spawning: bool,
    pub hard_colliding: bool,
    pub collidable: bool,
}

pub trait EntityGetter {
    fn entities(&self, except: Option<u64>, area: Aabb) -> Vec<&EntityView>;
    fn players(&self) -> &[EntityView];
    fn local_players(&self) -> &[EntityView] {
        self.players()
    }
    fn indexed_nearby_players(&self, _pos: BlockPos, _small_radius: bool) -> &[EntityView] {
        self.local_players()
    }

    fn hard_colliding_entities(&self, except: Option<u64>, area: Aabb) -> Vec<&EntityView> {
        self.entities(except, area)
            .into_iter()
            .filter(|entity| entity.hard_colliding)
            .collect()
    }

    fn can_collide_with(&self, _source: Option<&EntityView>, other: &EntityView) -> bool {
        other.collidable
    }

    fn is_entity_unobstructed(&self, source: Option<&EntityView>, shape: &[Aabb]) -> bool {
        let Some(bounds) = shape_bounds(shape) else {
            return true;
        };
        let area = if shape.len() == 1 {
            bounds.inflate([-1.0e-7; 3])
        } else {
            bounds
        };
        self.entities(source.map(|e| e.id), area)
            .into_iter()
            .all(|entity| {
                entity.removed
                    || !entity.blocks_building
                    || source.is_some_and(|e| {
                        e.vehicle.unwrap_or(e.id) == entity.vehicle.unwrap_or(entity.id)
                    })
                    || (shape.len() != 1 && !shape.iter().any(|s| s.intersects(entity.bounds)))
            })
    }

    fn entity_collision_shapes(&self, source: Option<&EntityView>, area: Aabb) -> Vec<VoxelShape> {
        let area = area.inflate([-1.0e-7; 3]);
        if area.is_empty() {
            return vec![];
        }
        let except = source.map(|e| e.id);
        let candidates = if source.is_some_and(|e| e.hard_colliding) {
            self.entities(except, area)
        } else {
            self.hard_colliding_entities(except, area)
        };
        candidates
            .into_iter()
            .filter(|other| !other.spectator && self.can_collide_with(source, other))
            .map(|entity| vec![entity.bounds])
            .collect()
    }

    fn nearest_player(
        &self,
        pos: Vec3,
        range: f64,
        predicate: impl Fn(&EntityView) -> bool,
    ) -> Option<&EntityView> {
        let mut best: Option<(&EntityView, f64)> = None;
        for player in self
            .local_players()
            .iter()
            .filter(|player| predicate(player))
        {
            let distance = player_distance_squared(player, pos);
            if (range < 0.0 || distance < range * range)
                && best.is_none_or(|(_, saved)| distance < saved)
            {
                best = Some((player, distance));
            }
        }
        best.map(|(player, _)| player)
    }

    fn nearest_player_for_spawning(
        &self,
        pos: Vec3,
        range: f64,
        exclude_creative: bool,
    ) -> Option<&EntityView> {
        self.nearest_player(pos, range, |p| {
            !p.spectator && (!exclude_creative || !p.creative) && p.affects_spawning
        })
    }

    fn has_nearby_alive_player(&self, pos: Vec3, range: f64, for_spawning: bool) -> bool {
        nearby_alive(self.local_players(), pos, range, for_spawning)
    }

    fn has_nearby_player_for_spawner(&self, pos: Vec3, range: f64) -> bool {
        let players = if range > 33.0 {
            self.local_players()
        } else {
            self.indexed_nearby_players(pos.map(|p| p.floor() as i32), range <= 16.0)
        };
        nearby_alive(players, pos, range, true)
    }

    fn has_nearby_player_for_zombie(&self, pos: BlockPos, range: f64) -> bool {
        nearby_alive(
            self.indexed_nearby_players(pos, true),
            pos.map(f64::from),
            range,
            true,
        )
    }

    fn player_by_uuid(&self, uuid: u128) -> Option<&EntityView> {
        self.local_players()
            .iter()
            .find(|player| player.uuid == uuid)
    }
    fn global_player_by_uuid(&self, uuid: u128) -> Option<&EntityView> {
        self.player_by_uuid(uuid)
    }
}

fn player_distance_squared(player: &EntityView, pos: Vec3) -> f64 {
    player
        .pos
        .into_iter()
        .zip(pos)
        .map(|(a, b)| (a - b) * (a - b))
        .sum()
}

fn nearby_alive(players: &[EntityView], pos: Vec3, range: f64, spawning: bool) -> bool {
    players.iter().any(|p| {
        !p.spectator
            && p.alive
            && (!spawning || p.affects_spawning)
            && (range < 0.0 || player_distance_squared(p, pos) < range * range)
    })
}

pub trait NavigationLevel: BlockAndLightGetter {
    fn y_space_empty(&self, chunk: Self::Chunk, from_y: i32, to_y: i32) -> bool;
}

pub struct PathNavigationRegion<'a, W: NavigationLevel> {
    level: &'a W,
    chunks: BTreeMap<ChunkPos, W::Chunk>,
    pub all_empty: bool,
}

impl<'a, W: NavigationLevel> PathNavigationRegion<'a, W> {
    pub fn new(level: &'a W, start: BlockPos, end: BlockPos) -> Self {
        let min = ChunkPos::containing(start);
        let max = ChunkPos::containing(end);
        let mut chunks = BTreeMap::new();
        let mut all_empty = true;
        for x in min.x..=max.x {
            for z in min.z..=max.z {
                let pos = ChunkPos::new(x, z);
                if let Some(chunk) = level.chunk_for_collisions(pos) {
                    all_empty = all_empty && level.y_space_empty(chunk, start[1], end[1]);
                    chunks.insert(pos, chunk);
                }
            }
        }
        Self {
            level,
            chunks,
            all_empty,
        }
    }
}

impl<W: NavigationLevel> LevelHeightAccessor for PathNavigationRegion<'_, W> {
    fn min_y(&self) -> i32 {
        self.level.min_y()
    }
    fn height(&self) -> i32 {
        self.level.height()
    }
}

impl<W: NavigationLevel> CollisionGetter for PathNavigationRegion<'_, W> {
    type State = W::State;
    type Chunk = Option<W::Chunk>;

    fn air_state(&self) -> Self::State {
        self.level.air_state()
    }
    fn state(&self, pos: BlockPos) -> Self::State {
        self.block_state(self.chunks.get(&ChunkPos::containing(pos)).copied(), pos)
    }

    fn chunk_for_collisions(&self, pos: ChunkPos) -> Option<Self::Chunk> {
        Some(self.chunks.get(&pos).copied())
    }
    fn block_state(&self, chunk: Self::Chunk, pos: BlockPos) -> Self::State {
        if self.is_outside_build_height(pos[1]) {
            return self.air_state();
        }
        chunk
            .map(|chunk| self.level.block_state(chunk, pos))
            .unwrap_or_else(|| self.air_state())
    }

    fn loaded_state(&self, pos: BlockPos) -> Option<Self::State> {
        let chunk = self.chunks.get(&ChunkPos::containing(pos)).copied()?;
        Some(self.level.block_state(chunk, pos))
    }

    fn block_shape(
        &self,
        state: &Self::State,
        pos: BlockPos,
        mode: ClipBlock,
        context: CollisionContext,
    ) -> VoxelShape {
        self.level.block_shape(state, pos, mode, context)
    }

    fn block_key<'b>(&self, state: &'b Self::State) -> &'b str {
        self.level.block_key(state)
    }
    fn has_large_collision_shape(&self, state: &Self::State) -> bool {
        self.level.has_large_collision_shape(state)
    }
    fn is_suffocating(&self, state: &Self::State, pos: BlockPos) -> bool {
        self.level.is_suffocating(state, pos)
    }
    fn fall_damage_resetting(&self, state: &Self::State) -> bool {
        self.level.fall_damage_resetting(state)
    }
    fn fluid_state(&self, state: &Self::State) -> FluidState {
        self.level.fluid_state(state)
    }
    fn world_border(&self) -> Option<Aabb> {
        self.level.world_border()
    }

    fn interaction_shape(&self, state: &Self::State, pos: BlockPos) -> VoxelShape {
        self.level.interaction_shape(state, pos)
    }
}

impl<W: NavigationLevel> BlockAndLightGetter for PathNavigationRegion<'_, W> {
    type BlockEntity = W::BlockEntity;
    fn block_entity(&self, pos: BlockPos) -> Option<&Self::BlockEntity> {
        self.chunks.get(&ChunkPos::containing(pos))?;
        self.level.block_entity(pos)
    }

    fn brightness(&self, layer: LightLayer, pos: BlockPos) -> u8 {
        self.level.brightness(layer, pos)
    }
}
