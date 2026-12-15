//! CraftBlock, CraftBlockState, CraftBlockEntityState, CraftBlockStates,
//! CapturedBlockState, CraftBlockType, CraftBlockData, CraftBiome,
//! CraftBlockSupport, CraftPatternType and CraftBlockSoundGroup.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use super::{BlockPos, Uuid, container, loot, sign, spawner, tiles};

pub type WorldId = u64;
pub type EntityGeneration = u64;
pub type Compound = BTreeMap<String, Tag>;

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    Bytes(Vec<i8>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
    List(Vec<Tag>),
    Compound(Compound),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemStack {
    pub item: String,
    pub count: u32,
    pub components: Compound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Direction {
    pub const fn step(self) -> BlockPos {
        match self {
            Self::Down => [0, -1, 0],
            Self::Up => [0, 1, 0],
            Self::North => [0, 0, -1],
            Self::South => [0, 0, 1],
            Self::West => [-1, 0, 0],
            Self::East => [1, 0, 0],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftBlockData {
    pub material: String,
    pub properties: BTreeMap<String, String>,
}

impl CraftBlockData {
    pub fn new(material: impl Into<String>) -> Self {
        Self {
            material: material.into(),
            properties: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftBlockType {
    pub default_data: CraftBlockData,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CraftBiome(pub String);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CraftPatternType(pub String);

impl CraftBiome {
    pub fn registry_key(&self) -> Option<&str> {
        (self.0 != "minecraft:custom").then_some(self.0.as_str())
    }
}

impl CraftPatternType {
    pub fn identifier(&self) -> &str {
        match self.0.as_str() {
            "minecraft:base" => "b",
            "minecraft:square_bottom_left" => "bl",
            "minecraft:square_bottom_right" => "br",
            "minecraft:square_top_left" => "tl",
            "minecraft:square_top_right" => "tr",
            "minecraft:stripe_bottom" => "bs",
            "minecraft:stripe_top" => "ts",
            "minecraft:stripe_left" => "ls",
            "minecraft:stripe_right" => "rs",
            "minecraft:stripe_center" => "cs",
            "minecraft:stripe_middle" => "ms",
            "minecraft:stripe_downright" => "drs",
            "minecraft:stripe_downleft" => "dls",
            "minecraft:small_stripes" => "ss",
            "minecraft:cross" => "cr",
            "minecraft:straight_cross" => "sc",
            "minecraft:triangle_bottom" => "bt",
            "minecraft:triangle_top" => "tt",
            "minecraft:triangles_bottom" => "bts",
            "minecraft:triangles_top" => "tts",
            "minecraft:diagonal_left" => "ld",
            "minecraft:diagonal_up_right" => "rd",
            "minecraft:diagonal_up_left" => "lud",
            "minecraft:diagonal_right" => "rud",
            "minecraft:circle" => "mc",
            "minecraft:rhombus" => "mr",
            "minecraft:half_vertical" => "vh",
            "minecraft:half_horizontal" => "hh",
            "minecraft:half_vertical_right" => "vhr",
            "minecraft:half_horizontal_bottom" => "hhb",
            "minecraft:border" => "bo",
            "minecraft:curly_border" => "cbo",
            "minecraft:creeper" => "cre",
            "minecraft:gradient" => "gra",
            "minecraft:gradient_up" => "gru",
            "minecraft:bricks" => "bri",
            "minecraft:skull" => "sku",
            "minecraft:flower" => "flo",
            "minecraft:mojang" => "moj",
            "minecraft:globe" => "glb",
            "minecraft:piglin" => "pig",
            "minecraft:flow" => "flw",
            "minecraft:guster" => "gus",
            key => key,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftBlockSupport {
    Full,
    Center,
    Rigid,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftBlockSoundGroup {
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: String,
    pub step_sound: String,
    pub place_sound: String,
    pub hit_sound: String,
    pub fall_sound: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateFlags(pub u32);

impl UpdateFlags {
    pub const NEIGHBORS: u32 = 1;
    pub const CLIENTS: u32 = 2;
    pub const KNOWN_SHAPE: u32 = 16;
    pub const SUPPRESS_DROPS: u32 = 32;
    pub const SKIP_ON_PLACE: u32 = 512;
    pub const SKIP_BLOCK_ENTITY_SIDE_EFFECTS: u32 = 256;
    pub const SKIP_POI: u32 = 4096;
    pub const ALL: Self = Self(Self::CLIENTS | Self::NEIGHBORS);

    pub const fn for_update(physics: bool) -> Self {
        if physics {
            Self::ALL
        } else {
            Self(Self::CLIENTS | Self::KNOWN_SHAPE | Self::SKIP_ON_PLACE)
        }
    }

    pub const fn for_revert(skip_poi: bool) -> Self {
        let extra = if skip_poi { Self::SKIP_POI } else { 0 };
        Self(
            Self::CLIENTS
                | Self::KNOWN_SHAPE
                | Self::SUPPRESS_DROPS
                | Self::SKIP_ON_PLACE
                | Self::SKIP_BLOCK_ENTITY_SIDE_EFFECTS
                | extra,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CraftBlock {
    pub world: WorldId,
    pub position: BlockPos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockError {
    Unplaced,
    Unavailable,
    WrongEntity,
    WorldGeneration,
}

/// The implementation holds the exclusive world or region access for the
/// duration of a mutation. `set_block` performs native placement and installs
/// or removes the native tile as needed before returning.
pub trait BlockWorld {
    fn block(&self, at: CraftBlock) -> Option<&CraftBlockData>;
    fn set_block(&mut self, at: CraftBlock, block: CraftBlockData, flags: UpdateFlags) -> bool;
    fn block_entity(&self, at: CraftBlock) -> Option<&LiveBlockEntity>;
    fn block_entity_mut(&mut self, at: CraftBlock) -> Option<&mut LiveBlockEntity>;
    fn block_entity_changed(&mut self, at: CraftBlock);
    fn signal_lectern_page_change(&mut self, _at: CraftBlock, _state: &CraftBlockData) {}
    fn refresh_jukebox_record(&mut self, _at: CraftBlock) {}
    fn is_world_generation(&self, at: CraftBlock) -> bool;
    fn tile_entity_snapshot_creation(&self) -> bool {
        true
    }
}

/// World queries whose answers depend on the host's registries and simulation.
pub trait BlockQueries: BlockWorld {
    fn biome(&self, at: CraftBlock) -> Option<CraftBiome>;
    fn set_biome(&mut self, at: CraftBlock, biome: CraftBiome) -> bool;
    fn light(&self, at: CraftBlock) -> Option<[u8; 3]>;
    fn signal(&self, at: CraftBlock, face: Option<Direction>) -> u8;
    fn supports(&self, at: CraftBlock, face: Direction, support: CraftBlockSupport) -> bool;
    fn sound_group(&self, at: CraftBlock) -> Option<CraftBlockSoundGroup>;
    fn drops(
        &self,
        at: CraftBlock,
        state: &CraftBlockData,
        tool: Option<&ItemStack>,
        breaker: Option<Uuid>,
    ) -> Vec<ItemStack>;
    fn break_naturally(
        &mut self,
        at: CraftBlock,
        tool: Option<&ItemStack>,
        effects: bool,
        experience: bool,
    ) -> bool;
    fn apply_bone_meal(&mut self, at: CraftBlock, face: Direction) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PistonReaction {
    Normal,
    Destroy,
    Block,
    Ignore,
    PushOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockCharacteristics {
    pub translation_key: String,
    pub item_type: Option<String>,
    pub instrument: String,
    pub map_color: u32,
    pub air: bool,
    pub liquid: bool,
    pub buildable: bool,
    pub flammable: bool,
    pub burnable: bool,
    pub replaceable: bool,
    pub solid: bool,
    pub collidable: bool,
    pub occluding: bool,
    pub gravity: bool,
    pub interactable: bool,
    pub hardness: f32,
    pub blast_resistance: f32,
    pub slipperiness: f32,
    pub piston_reaction: PistonReaction,
}

pub trait BlockRegistry {
    type ParseError;
    fn characteristics(&self, data: &CraftBlockData) -> Option<BlockCharacteristics>;
    fn states(&self, block_type: &CraftBlockType) -> Vec<CraftBlockData>;
    fn parse_data(
        &self,
        block_type: &CraftBlockType,
        properties: &str,
    ) -> Result<CraftBlockData, Self::ParseError>;
    fn by_legacy_data(&self, material: &str, raw_data: u8) -> Option<CraftBlockData>;
    fn legacy_data(&self, data: &CraftBlockData) -> Option<u8>;
    fn enabled(&self, world: WorldId, block_type: &CraftBlockType) -> bool;
}

impl CraftBlockType {
    pub fn create_block_data(&self) -> CraftBlockData {
        self.default_data.clone()
    }

    pub fn create_block_data_with(&self, edit: impl FnOnce(&mut CraftBlockData)) -> CraftBlockData {
        let mut data = self.create_block_data();
        edit(&mut data);
        data
    }

    pub fn parse<R: BlockRegistry>(
        &self,
        registry: &R,
        properties: Option<&str>,
    ) -> Result<CraftBlockData, R::ParseError> {
        match properties {
            Some(properties) => registry.parse_data(self, properties),
            None => Ok(self.create_block_data()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidCollision {
    Never,
    SourceOnly,
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockRayHit {
    pub point: [f64; 3],
    pub face: Direction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockTick {
    Block,
    Fluid,
    Random,
}

pub trait BlockSimulation: BlockQueries {
    fn computed_biome(&self, at: CraftBlock) -> Option<CraftBiome>;
    fn climate(&self, at: CraftBlock) -> Option<[f64; 2]>;
    fn is_suffocating(&self, at: CraftBlock) -> bool;
    fn is_valid_tool(&self, at: CraftBlock, tool: &ItemStack) -> bool;
    fn is_preferred_tool(&self, at: CraftBlock, tool: &ItemStack) -> bool;
    fn break_speed(&self, at: CraftBlock, player: Uuid) -> f32;
    fn collision_shape(&self, at: CraftBlock) -> Vec<BoundingBox>;
    fn selection_bounds(&self, at: CraftBlock) -> Option<BoundingBox>;
    fn ray_trace(
        &self,
        at: CraftBlock,
        start: [f64; 3],
        direction: [f64; 3],
        max_distance: f64,
        fluid: FluidCollision,
    ) -> Option<BlockRayHit>;
    fn can_place(&self, at: CraftBlock, block: &CraftBlockData) -> bool;
    fn tick(&mut self, at: CraftBlock, tick: BlockTick);
}

pub trait BlockMetadata {
    fn metadata(&self, at: CraftBlock, key: &str) -> Vec<(String, Tag)>;
    fn set_metadata(&mut self, at: CraftBlock, key: &str, plugin: &str, value: Tag);
    fn remove_metadata(&mut self, at: CraftBlock, key: &str, plugin: &str);
}

impl CraftBlock {
    pub fn at(world: WorldId, position: BlockPos) -> Self {
        Self { world, position }
    }

    pub fn state(self, world: &impl BlockWorld) -> Result<CraftBlockStates, BlockError> {
        CraftBlockStates::capture(world, self)
    }

    pub fn state_with_snapshot(
        self,
        world: &impl BlockWorld,
        use_snapshot: bool,
    ) -> Result<CraftBlockStates, BlockError> {
        CraftBlockStates::capture_with(world, self, use_snapshot)
    }

    pub fn face(self, adjacent: Self) -> Option<Direction> {
        [
            Direction::Down,
            Direction::Up,
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ]
        .into_iter()
        .find(|&face| self.relative(face, 1) == Some(adjacent))
    }

    pub fn offset(self, [dx, dy, dz]: BlockPos) -> Option<Self> {
        let [x, y, z] = self.position;
        Some(Self {
            position: [x.checked_add(dx)?, y.checked_add(dy)?, z.checked_add(dz)?],
            ..self
        })
    }

    pub fn set_type(
        self,
        world: &mut impl BlockWorld,
        block: &CraftBlockType,
        physics: bool,
    ) -> bool {
        self.set_data(world, block.create_block_data(), physics)
    }

    pub fn is_passable(self, world: &impl BlockSimulation) -> bool {
        world.collision_shape(self).is_empty()
    }

    pub fn drops(
        self,
        world: &impl BlockQueries,
        tool: Option<&ItemStack>,
        breaker: Option<Uuid>,
    ) -> Vec<ItemStack> {
        self.data(world)
            .map_or_else(Vec::new, |state| world.drops(self, state, tool, breaker))
    }

    pub fn chunk(self) -> [i32; 2] {
        [self.position[0] >> 4, self.position[2] >> 4]
    }

    pub fn relative(self, face: Direction, distance: i32) -> Option<Self> {
        let [dx, dy, dz] = face.step();
        self.offset([
            dx.checked_mul(distance)?,
            dy.checked_mul(distance)?,
            dz.checked_mul(distance)?,
        ])
    }

    pub fn data(self, world: &impl BlockWorld) -> Option<&CraftBlockData> {
        world.block(self)
    }

    pub fn set_data(
        self,
        world: &mut impl BlockWorld,
        data: CraftBlockData,
        physics: bool,
    ) -> bool {
        world.set_block(self, data, UpdateFlags::for_update(physics))
    }

    pub fn capture(self, world: &impl BlockWorld) -> Result<CraftBlockState, BlockError> {
        let block = world.block(self).ok_or(BlockError::Unavailable)?.clone();
        Ok(CraftBlockState {
            world: Some(self.world),
            position: self.position,
            block,
            captured_flags: UpdateFlags::ALL,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftBlockState {
    world: Option<WorldId>,
    position: BlockPos,
    pub block: CraftBlockData,
    pub captured_flags: UpdateFlags,
}

impl CraftBlockState {
    pub fn unplaced(position: BlockPos, block: CraftBlockData) -> Self {
        Self {
            world: None,
            position,
            block,
            captured_flags: UpdateFlags(0),
        }
    }

    pub fn position(&self) -> BlockPos {
        self.position
    }
    pub fn is_placed(&self) -> bool {
        self.world.is_some()
    }

    pub fn handle(&self) -> Option<CraftBlock> {
        Some(CraftBlock {
            world: self.world?,
            position: self.position,
        })
    }

    pub fn set_type(&mut self, block_type: &CraftBlockType) {
        if self.block.material != block_type.default_data.material {
            self.block = block_type.default_data.clone();
        }
    }

    pub fn copy_at(&self, location: Option<CraftBlock>) -> Self {
        let mut copy = self.clone();
        copy.world = location.map(|at| at.world);
        if let Some(at) = location {
            copy.position = at.position;
        }
        copy
    }

    pub fn update(&self, world: &mut impl BlockWorld, force: bool, apply_physics: bool) -> bool {
        let Some(at) = self.handle() else { return true };
        let Some(live) = world.block(at) else {
            return false;
        };
        if !force && live.material != self.block.material {
            return false;
        }
        // CraftBlockState reports an accepted update even if setBlock returned
        // false for an unchanged block.
        world.set_block(
            at,
            self.block.clone(),
            UpdateFlags::for_update(apply_physics),
        );
        true
    }

    pub fn drops(
        &self,
        world: &impl BlockQueries,
        tool: Option<&ItemStack>,
        breaker: Option<Uuid>,
    ) -> Result<Vec<ItemStack>, BlockError> {
        let handle = self.handle().ok_or(BlockError::Unplaced)?;
        Ok(world.drops(handle, &self.block, tool, breaker))
    }

    pub fn place(&self, world: &mut impl BlockWorld, flags: UpdateFlags) -> bool {
        self.handle()
            .is_some_and(|at| world.set_block(at, self.block.clone(), flags))
    }

    pub fn revert_place(&self, world: &mut impl BlockWorld, skip_poi: bool) -> bool {
        self.place(world, UpdateFlags::for_revert(skip_poi))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedBlockState {
    pub state: CraftBlockState,
    pub tree_block: bool,
}

impl CapturedBlockState {
    pub fn tree(
        world: &impl BlockWorld,
        at: CraftBlock,
        flags: UpdateFlags,
    ) -> Result<Self, BlockError> {
        let mut state = at.capture(world)?;
        state.captured_flags = flags;
        Ok(Self {
            state,
            tree_block: true,
        })
    }

    fn add_bees(&self, world: &mut impl BlockWorld, mut random_below: impl FnMut(u32) -> u32) {
        if !self.tree_block || self.state.block.material != "minecraft:bee_nest" {
            return;
        }
        if let Some(tile) = self
            .state
            .handle()
            .and_then(|at| world.block_entity_mut(at))
            && let BlockEntityData::Beehive(hive) = &mut tile.snapshot.data
        {
            for _ in 0..(2 + random_below(2).min(1)) {
                let ticks = random_below(599).min(598) as i32;
                hive.add_occupant(tiles::BeeOccupant {
                    data: Compound::new(),
                    ticks_in_hive: ticks,
                });
            }
        }
    }

    pub fn update(
        &self,
        world: &mut impl BlockWorld,
        force: bool,
        physics: bool,
        random_below: impl FnMut(u32) -> u32,
    ) -> bool {
        let accepted = self.state.update(world, force, physics);
        if accepted {
            self.add_bees(world, random_below);
        }
        accepted
    }

    pub fn place(
        &self,
        world: &mut impl BlockWorld,
        flags: UpdateFlags,
        random_below: impl FnMut(u32) -> u32,
    ) -> bool {
        let placed = self.state.place(world, flags);
        self.add_bees(world, random_below);
        placed
    }
}

macro_rules! block_entities {
    ($($kind:ident: $payload:ty),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum BlockEntityKind { $($kind),* }

        #[derive(Clone, Debug, PartialEq)]
        pub enum BlockEntityData { $($kind($payload)),* }

        impl BlockEntityData {
            pub fn kind(&self) -> BlockEntityKind {
                match self { $(Self::$kind(_) => BlockEntityKind::$kind),* }
            }
        }

        $(impl TileProjection for $payload {
            fn project(entity: &BlockEntityData) -> Option<&Self> {
                if let BlockEntityData::$kind(data) = entity { Some(data) } else { None }
            }

            fn project_mut(entity: &mut BlockEntityData) -> Option<&mut Self> {
                if let BlockEntityData::$kind(data) = entity { Some(data) } else { None }
            }

            fn into_entity(self) -> BlockEntityData { BlockEntityData::$kind(self) }
        })*
    };
}

pub trait TileProjection: Clone {
    fn project(entity: &BlockEntityData) -> Option<&Self>;
    fn project_mut(entity: &mut BlockEntityData) -> Option<&mut Self>;
    fn into_entity(self) -> BlockEntityData;
}

block_entities! {
    Banner: tiles::Banner,
    Beacon: tiles::Beacon,
    Beehive: tiles::Beehive,
    Bell: tiles::Bell,
    BlastFurnace: container::BlastFurnace,
    BrewingStand: container::BrewingStand,
    BrushableBlock: container::BrushableBlock,
    CalibratedSculkSensor: tiles::CalibratedSculkSensor,
    Campfire: container::Campfire,
    Chest: container::Chest,
    ChiseledBookshelf: container::ChiseledBookshelf,
    CommandBlock: tiles::CommandBlock,
    Comparator: tiles::Comparator,
    Conduit: tiles::Conduit,
    CopperGolemStatue: tiles::CopperGolemStatue,
    Crafter: container::Crafter,
    CreakingHeart: tiles::CreakingHeart,
    CreatureSpawner: spawner::CreatureSpawner,
    DaylightDetector: tiles::DaylightDetector,
    DecoratedPot: container::DecoratedPot,
    Dispenser: container::Dispenser,
    Dropper: container::Dropper,
    EnchantingTable: tiles::EnchantingTable,
    EndGateway: tiles::EndGateway,
    EndPortal: tiles::EndPortal,
    Furnace: container::Furnace,
    HangingSign: sign::HangingSign,
    Hopper: container::Hopper,
    Jigsaw: tiles::Jigsaw,
    Jukebox: container::Jukebox,
    Lectern: container::Lectern,
    MovingPiston: tiles::MovingPiston,
    PotentSulfur: tiles::PotentSulfur,
    SculkCatalyst: tiles::SculkCatalyst,
    SculkSensor: tiles::SculkSensor,
    SculkShrieker: tiles::SculkShrieker,
    Shelf: container::Shelf,
    ShulkerBox: container::ShulkerBox,
    Sign: sign::Sign,
    Skull: tiles::Skull,
    Smoker: container::Smoker,
    StructureBlock: tiles::StructureBlock,
    TestBlock: tiles::TestBlock,
    TestInstanceBlock: tiles::TestInstanceBlock,
    TrialSpawner: spawner::TrialSpawner,
    Vault: spawner::Vault,
    Barrel: container::Barrel,
    EnderChest: container::EnderChest,
    Other: tiles::OtherTile,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TileSnapshot {
    pub data: BlockEntityData,
    pub persistent_data: Compound,
    pub components: Compound,
    /// Additional serialized tile fields owned by the host codec.
    pub extra: Compound,
}

impl TileSnapshot {
    pub fn new(data: impl TileProjection) -> Self {
        Self {
            data: data.into_entity(),
            persistent_data: Compound::new(),
            components: Compound::new(),
            extra: Compound::new(),
        }
    }

    fn prepare_commit(&mut self) {
        if let Some(loot) = container::lootable_mut(&mut self.data)
            && loot.lootable.table.is_none()
        {
            loot.lootable.seed = 0;
        }
        match &mut self.data {
            BlockEntityData::Sign(sign) => sign.seal_lines(),
            BlockEntityData::HangingSign(sign) => sign.0.seal_lines(),
            _ => {}
        }
    }
}

/// Registry-aware serialization of the tile's native fields and components.
pub trait TileCodec {
    type Error;
    fn decode(
        &self,
        kind: BlockEntityKind,
        metadata: &Compound,
    ) -> Result<TileSnapshot, Self::Error>;
    fn full_metadata(&self, position: BlockPos, tile: &TileSnapshot) -> Compound;
    fn custom_nbt(&self, tile: &TileSnapshot) -> Compound;
    fn update_nbt(&self, tile: &TileSnapshot) -> Compound;
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockEntityUpdatePacket {
    pub position: BlockPos,
    pub kind: BlockEntityKind,
    pub nbt: Compound,
}

#[derive(Debug)]
pub enum TileLoadError<E> {
    Block(BlockError),
    Codec(E),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveBlockEntity {
    /// A new value is assigned when a tile is removed and recreated.
    pub generation: EntityGeneration,
    pub snapshot: TileSnapshot,
}

#[derive(Clone, Debug)]
pub struct BlockEntityState {
    pub state: CraftBlockState,
    kind: BlockEntityKind,
    storage: TileStorage,
}

#[derive(Clone, Debug)]
enum TileStorage {
    Snapshot(Box<TileSnapshot>),
    Live(EntityGeneration),
}

impl BlockEntityState {
    pub fn is_snapshot(&self) -> bool {
        matches!(self.storage, TileStorage::Snapshot(_))
    }

    pub fn kind(&self) -> BlockEntityKind {
        self.kind
    }

    fn current<'a>(&'a self, world: &'a impl BlockWorld) -> Result<&'a TileSnapshot, BlockError> {
        match &self.storage {
            TileStorage::Snapshot(data) => Ok(data),
            TileStorage::Live(generation) => {
                let at = self.state.handle().ok_or(BlockError::Unplaced)?;
                let tile = world.block_entity(at).ok_or(BlockError::Unavailable)?;
                if tile.generation != *generation || tile.snapshot.data.kind() != self.kind {
                    return Err(BlockError::WrongEntity);
                }
                Ok(&tile.snapshot)
            }
        }
    }

    fn edit<R>(
        &mut self,
        world: &mut impl BlockWorld,
        edit: impl FnOnce(&mut TileSnapshot) -> R,
    ) -> Result<R, BlockError> {
        match &mut self.storage {
            TileStorage::Snapshot(data) => Ok(edit(data)),
            TileStorage::Live(generation) => {
                let at = self.state.handle().ok_or(BlockError::Unplaced)?;
                let tile = world.block_entity_mut(at).ok_or(BlockError::Unavailable)?;
                if tile.generation != *generation || tile.snapshot.data.kind() != self.kind {
                    return Err(BlockError::WrongEntity);
                }
                Ok(edit(&mut tile.snapshot))
            }
        }
    }

    pub fn copy_at(
        &self,
        world: &impl BlockWorld,
        location: Option<CraftBlock>,
    ) -> Result<Self, BlockError> {
        let mut snapshot = self.current(world)?.clone();
        snapshot.prepare_commit();
        Ok(Self {
            state: self.state.copy_at(location),
            kind: self.kind,
            storage: TileStorage::Snapshot(Box::new(snapshot)),
        })
    }

    fn apply(&self, world: &mut impl BlockWorld) {
        let Some(at) = self.state.handle() else {
            return;
        };
        let Some(tile) = world.block_entity_mut(at) else {
            return;
        };
        if tile.snapshot.data.kind() != self.kind {
            return;
        }
        match &self.storage {
            TileStorage::Snapshot(snapshot) => {
                let mut snapshot = (**snapshot).clone();
                snapshot.prepare_commit();
                tile.snapshot = snapshot;
            }
            TileStorage::Live(generation) if tile.generation != *generation => return,
            TileStorage::Live(_) => {}
        }
        let structure_mode = match &tile.snapshot.data {
            BlockEntityData::StructureBlock(data) => Some(data.mode.block_property()),
            _ => None,
        };
        if let Some(mode) = structure_mode
            && let Some(block) = world
                .block(at)
                .filter(|block| block.material == "minecraft:structure_block")
            && block
                .properties
                .get("mode")
                .is_none_or(|value| value != mode)
        {
            let mut state = block.clone();
            state.properties.insert("mode".into(), mode.into());
            world.set_block(at, state, UpdateFlags(UpdateFlags::CLIENTS));
        }
        world.block_entity_changed(at);
    }

    pub fn update(&self, world: &mut impl BlockWorld, force: bool, physics: bool) -> bool {
        if !self.state.update(world, force, physics) {
            return false;
        }
        self.apply(world);
        if let Some(at) = self.state.handle() {
            match self.kind {
                BlockEntityKind::Lectern
                    if self.state.block.material == "minecraft:lectern"
                        && !world.is_world_generation(at) =>
                {
                    world.signal_lectern_page_change(at, &self.state.block)
                }
                BlockEntityKind::Jukebox if self.state.block.material == "minecraft:jukebox" => {
                    world.set_block(at, self.state.block.clone(), UpdateFlags::ALL);
                    if world
                        .block_entity(at)
                        .is_some_and(|tile| tile.snapshot.data.kind() == self.kind)
                    {
                        world.refresh_jukebox_record(at);
                    }
                }
                _ => {}
            }
        }
        true
    }

    pub fn place(&self, world: &mut impl BlockWorld, flags: UpdateFlags) -> bool {
        let placed = self.state.place(world, flags);
        self.apply(world);
        placed
    }

    pub fn tile<'a>(&'a self, world: &'a impl BlockWorld) -> Result<&'a TileSnapshot, BlockError> {
        self.current(world)
    }

    pub fn load_data<C: TileCodec>(
        &mut self,
        world: &mut impl BlockWorld,
        codec: &C,
        metadata: &Compound,
    ) -> Result<(), TileLoadError<C::Error>> {
        let loaded = codec
            .decode(self.kind, metadata)
            .map_err(TileLoadError::Codec)?;
        if loaded.data.kind() != self.kind {
            return Err(TileLoadError::Block(BlockError::WrongEntity));
        }
        self.edit(world, |tile| *tile = loaded)
            .map_err(TileLoadError::Block)
    }

    pub fn snapshot_nbt(
        &self,
        world: &impl BlockWorld,
        codec: &impl TileCodec,
    ) -> Result<Compound, BlockError> {
        let mut data = self.current(world)?.clone();
        data.prepare_commit();
        Ok(codec.full_metadata(self.state.position, &data))
    }

    pub fn snapshot_custom_nbt(
        &self,
        world: &impl BlockWorld,
        codec: &impl TileCodec,
    ) -> Result<Compound, BlockError> {
        let mut data = self.current(world)?.clone();
        data.prepare_commit();
        Ok(codec.custom_nbt(&data))
    }

    pub fn update_packet(
        &self,
        world: &impl BlockWorld,
        codec: &impl TileCodec,
        position: BlockPos,
    ) -> Result<BlockEntityUpdatePacket, BlockError> {
        let mut data = self.current(world)?.clone();
        data.prepare_commit();
        Ok(BlockEntityUpdatePacket {
            position,
            kind: self.kind,
            nbt: codec.update_nbt(&data),
        })
    }

    pub fn apply_component_patch(
        &mut self,
        world: &mut impl BlockWorld,
        components: Compound,
        patch: BTreeMap<String, Option<Tag>>,
    ) -> Result<(), BlockError> {
        self.edit_components(world, |current| {
            current.extend(components);
            for (key, value) in patch {
                if let Some(value) = value {
                    current.insert(key, value);
                } else {
                    current.remove(&key);
                }
            }
        })
    }

    pub fn edit_persistent_data<R>(
        &mut self,
        world: &mut impl BlockWorld,
        edit: impl FnOnce(&mut Compound) -> R,
    ) -> Result<R, BlockError> {
        self.edit(world, |tile| edit(&mut tile.persistent_data))
    }

    pub fn edit_components<R>(
        &mut self,
        world: &mut impl BlockWorld,
        edit: impl FnOnce(&mut Compound) -> R,
    ) -> Result<R, BlockError> {
        self.edit(world, |tile| edit(&mut tile.components))
    }

    pub fn typed<T: TileProjection>(
        self,
        world: &impl BlockWorld,
    ) -> Result<CraftBlockEntityState<T>, BlockError> {
        T::project(&self.current(world)?.data).ok_or(BlockError::WrongEntity)?;
        Ok(CraftBlockEntityState {
            inner: self,
            payload: PhantomData,
        })
    }
}

#[derive(Clone, Debug)]
pub struct CraftBlockEntityState<T> {
    inner: BlockEntityState,
    payload: PhantomData<T>,
}

impl<T: TileProjection> CraftBlockEntityState<T> {
    pub fn unplaced(position: BlockPos, block: CraftBlockData, data: T) -> Self {
        let data = TileSnapshot::new(data);
        Self {
            inner: BlockEntityState {
                state: CraftBlockState::unplaced(position, block),
                kind: data.data.kind(),
                storage: TileStorage::Snapshot(Box::new(data)),
            },
            payload: PhantomData,
        }
    }

    pub fn state(&self) -> &CraftBlockState {
        &self.inner.state
    }
    pub fn state_mut(&mut self) -> &mut CraftBlockState {
        &mut self.inner.state
    }
    pub fn entity_state(&self) -> &BlockEntityState {
        &self.inner
    }
    pub fn entity_state_mut(&mut self) -> &mut BlockEntityState {
        &mut self.inner
    }

    pub fn data<'a>(&'a self, world: &'a impl BlockWorld) -> Result<&'a T, BlockError> {
        T::project(&self.inner.current(world)?.data).ok_or(BlockError::WrongEntity)
    }

    pub fn edit<R>(
        &mut self,
        world: &mut impl BlockWorld,
        edit: impl FnOnce(&mut T) -> R,
    ) -> Result<R, BlockError> {
        self.inner
            .edit(world, |tile| T::project_mut(&mut tile.data).map(edit))?
            .ok_or(BlockError::WrongEntity)
    }

    pub fn copy_at(
        &self,
        world: &impl BlockWorld,
        at: Option<CraftBlock>,
    ) -> Result<Self, BlockError> {
        Ok(Self {
            inner: self.inner.copy_at(world, at)?,
            payload: PhantomData,
        })
    }

    pub fn update(&self, world: &mut impl BlockWorld, force: bool, apply_physics: bool) -> bool {
        self.inner.update(world, force, apply_physics)
    }

    pub fn place(&self, world: &mut impl BlockWorld, flags: UpdateFlags) -> bool {
        self.inner.place(world, flags)
    }
}

#[derive(Clone, Debug)]
pub enum CraftBlockStates {
    Block(CraftBlockState),
    Entity(BlockEntityState),
}

impl CraftBlockStates {
    pub fn capture(world: &impl BlockWorld, at: CraftBlock) -> Result<Self, BlockError> {
        Self::capture_with(world, at, world.tile_entity_snapshot_creation())
    }

    pub fn capture_with(
        world: &impl BlockWorld,
        at: CraftBlock,
        use_snapshot: bool,
    ) -> Result<Self, BlockError> {
        let state = at.capture(world)?;
        let Some(tile) = world.block_entity(at) else {
            return Ok(Self::Block(state));
        };
        let storage = if use_snapshot {
            TileStorage::Snapshot(Box::new(tile.snapshot.clone()))
        } else {
            TileStorage::Live(tile.generation)
        };
        Ok(Self::Entity(BlockEntityState {
            state,
            kind: tile.snapshot.data.kind(),
            storage,
        }))
    }

    pub fn typed<T: TileProjection>(
        self,
        world: &impl BlockWorld,
    ) -> Result<CraftBlockEntityState<T>, BlockError> {
        match self {
            Self::Entity(state) => state.typed(world),
            Self::Block(_) => Err(BlockError::WrongEntity),
        }
    }
}

impl loot::PaperLootableBlockInventory {
    pub fn data(self, world: &impl BlockWorld) -> Option<&loot::PaperLootableInventory> {
        let tile = world.block_entity(self.0.0)?;
        container::lootable(&tile.snapshot.data)
    }

    pub fn data_mut(
        self,
        world: &mut impl BlockWorld,
    ) -> Option<&mut loot::PaperLootableInventory> {
        let tile = world.block_entity_mut(self.0.0)?;
        container::lootable_mut(&mut tile.snapshot.data)
    }
}
