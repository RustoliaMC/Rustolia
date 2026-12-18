//! CraftBukkit decoration, utility, sculk and technical block entities.

use super::{
    BlockPos, Uuid,
    block::{
        BlockEntityKind, BlockError, BlockWorld, Compound, CraftBlock, CraftBlockData,
        CraftBlockEntityState, CraftPatternType, Direction, WorldId,
    },
    container::ContainerLock,
    profile::CraftPlayerProfile,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DyeColor {
    #[default]
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerPattern {
    pub pattern: CraftPatternType,
    pub color: DyeColor,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Banner {
    pub base_color: DyeColor,
    pub patterns: Vec<BannerPattern>,
    pub custom_name: Option<String>,
}
pub type CraftBanner = CraftBlockEntityState<Banner>;

impl Banner {
    pub fn pattern(&self, index: usize) -> Option<&BannerPattern> {
        self.patterns.get(index)
    }

    pub fn replace_pattern(
        &mut self,
        index: usize,
        pattern: BannerPattern,
    ) -> Option<BannerPattern> {
        self.patterns
            .get_mut(index)
            .map(|previous| std::mem::replace(previous, pattern))
    }

    pub fn remove_pattern(&mut self, index: usize) -> Option<BannerPattern> {
        (index < self.patterns.len()).then(|| self.patterns.remove(index))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beacon {
    pub tier: u8,
    pub primary_effect: Option<String>,
    pub secondary_effect: Option<String>,
    pub custom_name: Option<String>,
    pub lock: Option<ContainerLock>,
    range: Option<f64>,
}
pub type CraftBeacon = CraftBlockEntityState<Beacon>;

impl Beacon {
    pub fn effect_range(&self) -> f64 {
        self.range
            .unwrap_or_else(|| f64::from(self.tier) * 10.0 + 10.0)
    }
    pub fn set_effect_range(&mut self, range: f64) {
        self.range = if range < 0.0 { None } else { Some(range) };
    }
    pub fn reset_effect_range(&mut self) {
        self.range = None;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BeeOccupant {
    pub data: Compound,
    pub ticks_in_hive: i32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Beehive {
    pub flower: Option<BlockPos>,
    pub occupants: Vec<BeeOccupant>,
    max_entities: usize,
}
pub type CraftBeehive = CraftBlockEntityState<Beehive>;

impl Default for Beehive {
    fn default() -> Self {
        Self {
            flower: None,
            occupants: Vec::new(),
            max_entities: 3,
        }
    }
}
impl Beehive {
    pub fn is_full(&self) -> bool {
        self.occupants.len() >= self.max_entities
    }
    pub fn max_entities(&self) -> usize {
        self.max_entities
    }
    pub fn set_max_entities(&mut self, count: usize) -> bool {
        if count == 0 {
            return false;
        }
        self.max_entities = count;
        true
    }
    pub fn add_occupant(&mut self, occupant: BeeOccupant) -> bool {
        if self.is_full() {
            return false;
        }
        self.occupants.push(occupant);
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bell;
pub type CraftBell = CraftBlockEntityState<Bell>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BellStatus {
    pub shaking: bool,
    pub shaking_ticks: i32,
    pub resonating: bool,
    pub resonating_ticks: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandBlock {
    pub command: String,
    pub custom_name: Option<String>,
    pub success_count: i32,
    pub automatic: bool,
    pub condition_met: bool,
    pub track_output: bool,
    pub last_output: Option<String>,
}
pub type CraftCommandBlock = CraftBlockEntityState<CommandBlock>;

impl CommandBlock {
    pub fn name(&self) -> &str {
        self.custom_name.as_deref().unwrap_or("@")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comparator {
    pub output_signal: i32,
}
pub type CraftComparator = CraftBlockEntityState<Comparator>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conduit {
    pub target: Option<Uuid>,
}
pub type CraftConduit = CraftBlockEntityState<Conduit>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConduitStatus {
    pub active: bool,
    pub hunting: bool,
    pub frame_blocks: Vec<BlockPos>,
}

impl ConduitStatus {
    pub fn range(&self) -> usize {
        (self.frame_blocks.len() / 7) * 16
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnchantingTable {
    pub custom_name: Option<String>,
}
pub type CraftEnchantingTable = CraftBlockEntityState<EnchantingTable>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EndGateway {
    pub exit: Option<BlockPos>,
    pub exact_teleport: bool,
    pub age: i64,
}
pub type CraftEndGateway = CraftBlockEntityState<EndGateway>;

impl CraftEndGateway {
    pub fn set_exit(
        &mut self,
        world: &mut impl BlockWorld,
        exit: Option<(WorldId, BlockPos)>,
    ) -> Result<(), BlockError> {
        if let Some((exit_world, _)) = exit
            && self.state().handle().map(|at| at.world) != Some(exit_world)
        {
            return Err(BlockError::Unavailable);
        }
        self.edit(world, |gateway| gateway.exit = exit.map(|(_, pos)| pos))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MovingPiston {
    pub moving_block: CraftBlockData,
    pub direction: Direction,
    pub extending: bool,
    pub piston_head: bool,
    pub progress: f32,
}
pub type CraftMovingPiston = CraftBlockEntityState<MovingPiston>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SculkSensor {
    frequency: u8,
    range_override: Option<u32>,
}
pub type CraftSculkSensor = CraftBlockEntityState<SculkSensor>;

impl SculkSensor {
    pub fn last_vibration_frequency(&self) -> u8 {
        self.frequency
    }
    pub fn set_last_vibration_frequency(&mut self, frequency: u8) -> bool {
        if frequency > 15 {
            return false;
        }
        self.frequency = frequency;
        true
    }
    pub fn listener_range(&self, default: u32) -> u32 {
        self.range_override.unwrap_or(default)
    }
    pub fn set_listener_range(&mut self, range: u32) -> bool {
        if range == 0 {
            return false;
        }
        self.range_override = Some(range);
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalibratedSculkSensor(pub SculkSensor);
pub type CraftCalibratedSculkSensor = CraftBlockEntityState<CalibratedSculkSensor>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SculkShrieker {
    pub warning_level: i32,
}
pub type CraftSculkShrieker = CraftBlockEntityState<SculkShrieker>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Skull {
    pub profile: Option<CraftPlayerProfile>,
    pub note_block_sound: Option<String>,
    pub custom_name: Option<String>,
}
pub type CraftSkull = CraftBlockEntityState<Skull>;

impl Skull {
    pub fn has_owner(&self) -> bool {
        self.profile.is_some()
    }
    pub fn owner(&self) -> Option<&str> {
        self.profile.as_ref()?.name()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mirror {
    #[default]
    None,
    LeftRight,
    FrontBack,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    None,
    Clockwise90,
    Clockwise180,
    Counterclockwise90,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StructureMode {
    Save,
    #[default]
    Load,
    Corner,
    Data,
}

impl StructureMode {
    pub fn block_property(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Load => "load",
            Self::Corner => "corner",
            Self::Data => "data",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructureBlock {
    pub name: Option<String>,
    author: String,
    relative_position: BlockPos,
    size: BlockPos,
    pub mirror: Mirror,
    pub rotation: Rotation,
    pub mode: StructureMode,
    pub ignore_entities: bool,
    pub show_air: bool,
    pub show_bounding_box: bool,
    integrity: f32,
    pub seed: i64,
    pub metadata: String,
}
pub type CraftStructureBlock = CraftBlockEntityState<StructureBlock>;

impl Default for StructureBlock {
    fn default() -> Self {
        Self {
            name: None,
            author: String::new(),
            relative_position: [0, 1, 0],
            size: [0; 3],
            mirror: Mirror::None,
            rotation: Rotation::None,
            mode: StructureMode::Load,
            ignore_entities: true,
            show_air: false,
            show_bounding_box: true,
            integrity: 1.0,
            seed: 0,
            metadata: String::new(),
        }
    }
}

impl StructureBlock {
    pub fn author(&self) -> &str {
        &self.author
    }
    pub fn set_author(&mut self, author: String) -> bool {
        if author.is_empty() {
            return false;
        }
        self.author = author;
        true
    }
    pub fn relative_position(&self) -> BlockPos {
        self.relative_position
    }
    pub fn set_relative_position(&mut self, position: BlockPos) -> bool {
        if !position.iter().all(|n| (-48..=48).contains(n)) {
            return false;
        }
        self.relative_position = position;
        true
    }
    pub fn size(&self) -> BlockPos {
        self.size
    }
    pub fn set_size(&mut self, size: BlockPos) -> bool {
        if !size.iter().all(|n| (0..=48).contains(n)) {
            return false;
        }
        self.size = size;
        true
    }
    pub fn integrity(&self) -> f32 {
        self.integrity
    }
    pub fn set_integrity(&mut self, integrity: f32) -> bool {
        if !(0.0..=1.0).contains(&integrity) {
            return false;
        }
        self.integrity = integrity;
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CreakingHeart {
    pub creaking: Option<Uuid>,
}
pub type CraftCreakingHeart = CraftBlockEntityState<CreakingHeart>;

macro_rules! copy_only_tiles {
    ($($data:ident: $craft:ident),*) => { $(
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct $data;
        pub type $craft = CraftBlockEntityState<$data>;
    )* };
}
copy_only_tiles!(
    CopperGolemStatue: CraftCopperGolemStatue, DaylightDetector: CraftDaylightDetector,
    EndPortal: CraftEndPortal, Jigsaw: CraftJigsaw, PotentSulfur: CraftPotentSulfur,
    SculkCatalyst: CraftSculkCatalyst, TestBlock: CraftTestBlock,
    TestInstanceBlock: CraftTestInstanceBlock, OtherTile: CraftOtherTile
);

pub trait TileWorld: BlockWorld {
    fn ring_bell(
        &mut self,
        at: CraftBlock,
        entity: Option<Uuid>,
        direction: Option<Direction>,
    ) -> bool;
    fn bell_status(&self, at: CraftBlock) -> Option<BellStatus>;
    fn is_hive_sedated(&self, at: CraftBlock) -> bool;
    fn release_bees(&mut self, at: CraftBlock) -> Vec<Uuid>;
    fn beacon_entities_in_range(&self, at: CraftBlock) -> Vec<Uuid>;
    fn conduit_status(&self, at: CraftBlock) -> Option<ConduitStatus>;
    fn set_conduit_target(&mut self, at: CraftBlock, target: Option<Uuid>) -> bool;
    fn bloom(&mut self, at: CraftBlock, cursor: BlockPos, charge: u32);
    fn shriek(&mut self, at: CraftBlock, player: Uuid);
    fn spawn_creaking(&mut self, at: CraftBlock) -> Option<Uuid>;
    fn set_creaking(&mut self, at: CraftBlock, entity: Option<Uuid>) -> bool;
    fn spread_resin(&mut self, at: CraftBlock) -> bool;
}

fn live_tile(
    world: &impl TileWorld,
    block: Option<CraftBlock>,
    kind: BlockEntityKind,
) -> Result<CraftBlock, BlockError> {
    let at = block.ok_or(BlockError::Unplaced)?;
    if world.is_world_generation(at) {
        return Err(BlockError::WorldGeneration);
    }
    match world.block_entity(at).map(|tile| tile.snapshot.data.kind()) {
        Some(actual) if actual == kind => Ok(at),
        Some(_) => Err(BlockError::WrongEntity),
        None => Err(BlockError::Unavailable),
    }
}

impl CraftBell {
    pub fn ring(
        &self,
        world: &mut impl TileWorld,
        entity: Option<Uuid>,
        direction: Option<Direction>,
    ) -> Result<bool, BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::Bell)?;
        Ok(world.ring_bell(at, entity, direction))
    }

    pub fn status(&self, world: &impl TileWorld) -> Option<BellStatus> {
        world.bell_status(self.state().handle()?)
    }
}

impl CraftBeehive {
    pub fn release_entities(&self, world: &mut impl TileWorld) -> Result<Vec<Uuid>, BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::Beehive)?;
        Ok(world.release_bees(at))
    }
    pub fn is_sedated(&self, world: &impl TileWorld) -> bool {
        self.state()
            .handle()
            .is_some_and(|at| world.is_hive_sedated(at))
    }
}

impl CraftBeacon {
    pub fn entities_in_range(&self, world: &impl TileWorld) -> Vec<Uuid> {
        self.state()
            .handle()
            .map_or_else(Vec::new, |at| world.beacon_entities_in_range(at))
    }
}

impl CraftConduit {
    pub fn status(&self, world: &impl TileWorld) -> Option<ConduitStatus> {
        world.conduit_status(self.state().handle()?)
    }

    pub fn set_target(
        &self,
        world: &mut impl TileWorld,
        target: Option<Uuid>,
    ) -> Result<bool, BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::Conduit)?;
        Ok(world.set_conduit_target(at, target))
    }
}

impl CraftSculkCatalyst {
    pub fn bloom(
        &self,
        world: &mut impl TileWorld,
        cursor: BlockPos,
        charge: u32,
    ) -> Result<(), BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::SculkCatalyst)?;
        world.bloom(at, cursor, charge);
        Ok(())
    }
}

impl CraftSculkShrieker {
    pub fn try_shriek(&self, world: &mut impl TileWorld, player: Uuid) -> Result<(), BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::SculkShrieker)?;
        world.shriek(at, player);
        Ok(())
    }
}

impl CraftCreakingHeart {
    pub fn spawn_creaking(&self, world: &mut impl TileWorld) -> Result<Option<Uuid>, BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::CreakingHeart)?;
        Ok(world.spawn_creaking(at))
    }
    pub fn set_creaking(
        &self,
        world: &mut impl TileWorld,
        entity: Option<Uuid>,
    ) -> Result<bool, BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::CreakingHeart)?;
        Ok(world.set_creaking(at, entity))
    }
    pub fn spread_resin(&self, world: &mut impl TileWorld) -> Result<bool, BlockError> {
        let at = live_tile(world, self.state().handle(), BlockEntityKind::CreakingHeart)?;
        Ok(world.spread_resin(at))
    }
}
