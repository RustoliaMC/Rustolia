use super::super::generator::{CraftLimitedRegion, GenerationEntity, GenerationError};
use super::CraftNamespacedKey;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub type Vec3 = [f64; 3];
pub type BlockPos = [i32; 3];

pub struct CraftVector;

impl CraftVector {
    pub fn to_block_pos(vector: Vec3) -> BlockPos {
        vector.map(|value| value.floor() as i32)
    }
    pub fn from_block_pos(position: BlockPos) -> Vec3 {
        position.map(f64::from)
    }
}

pub type CraftBlockVector = BlockPos;

#[derive(Clone, Debug, PartialEq)]
pub struct CraftLocation {
    pub world: Option<CraftNamespacedKey>,
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

impl CraftLocation {
    pub fn new(world: Option<CraftNamespacedKey>, position: Vec3) -> Self {
        Self {
            world,
            position,
            yaw: 0.0,
            pitch: 0.0,
        }
    }
    pub fn block_pos(&self) -> BlockPos {
        CraftVector::to_block_pos(self.position)
    }
    pub fn global_pos(&self) -> Option<(&CraftNamespacedKey, BlockPos)> {
        Some((self.world.as_ref()?, self.block_pos()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: Vec3,
    pub max: Vec3,
}

impl BoundingBox {
    pub fn new(a: Vec3, b: Vec3) -> Self {
        Self {
            min: std::array::from_fn(|i| a[i].min(b[i])),
            max: std::array::from_fn(|i| a[i].max(b[i])),
        }
    }
    pub fn contains(&self, point: Vec3) -> bool {
        (0..3).all(|i| point[i] >= self.min[i] && point[i] < self.max[i])
    }
    pub fn overlaps(&self, other: &Self) -> bool {
        (0..3).all(|i| self.max[i] > other.min[i] && self.min[i] < other.max[i])
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftVoxelShape(pub Vec<BoundingBox>);

impl CraftVoxelShape {
    pub fn overlaps(&self, other: &BoundingBox) -> bool {
        self.0.iter().any(|bounds| bounds.overlaps(other))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockFace {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InternalHit {
    Miss,
    Block {
        hit: Vec3,
        block: BlockPos,
        face: BlockFace,
    },
    Entity {
        hit: Vec3,
        entity: u128,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftRayTraceResult {
    pub hit: Vec3,
    pub block: Option<(CraftNamespacedKey, BlockPos, BlockFace)>,
    pub entity: Option<u128>,
}

impl CraftRayTraceResult {
    pub fn from_internal(world: CraftNamespacedKey, hit: InternalHit) -> Option<Self> {
        match hit {
            InternalHit::Miss => None,
            InternalHit::Block { hit, block, face } => Some(Self {
                hit,
                block: Some((world, block, face)),
                entity: None,
            }),
            InternalHit::Entity { hit, entity } => Some(Self {
                hit,
                block: None,
                entity: Some(entity),
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftBiomeSearchResult {
    pub location: CraftLocation,
    pub biome: CraftNamespacedKey,
}
#[derive(Clone, Debug, PartialEq)]
pub struct CraftStructureSearchResult {
    pub location: CraftLocation,
    pub structure: CraftNamespacedKey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum CraftDifficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

pub struct CraftDimensionUtil;

impl CraftDimensionUtil {
    pub fn main_dimension_key<'a>(
        dimension: &'a CraftNamespacedKey,
        stem: &'a CraftNamespacedKey,
    ) -> &'a CraftNamespacedKey {
        if stem.namespace() == "minecraft"
            && matches!(stem.key(), "overworld" | "the_nether" | "the_end")
        {
            stem
        } else {
            dimension
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CraftSpawnCategory {
    Monster,
    Animal,
    WaterAnimal,
    WaterAmbient,
    WaterUndergroundCreature,
    Ambient,
    Axolotl,
    Misc,
}

impl CraftSpawnCategory {
    pub fn is_valid_for_limits(self) -> bool {
        self != Self::Misc
    }
    pub fn spawn_limit(self) -> Option<&'static str> {
        Some(match self {
            Self::Monster => "spawn-limits.monsters",
            Self::Animal => "spawn-limits.animals",
            Self::WaterAnimal => "spawn-limits.water-animals",
            Self::WaterAmbient => "spawn-limits.water-ambient",
            Self::WaterUndergroundCreature => "spawn-limits.water-underground-creature",
            Self::Ambient => "spawn-limits.ambient",
            Self::Axolotl => "spawn-limits.axolotls",
            Self::Misc => return None,
        })
    }
    pub fn ticks_per_spawn(self) -> Option<(&'static str, u32)> {
        Some(match self {
            Self::Monster => ("ticks-per.monster-spawns", 1),
            Self::Animal => ("ticks-per.animal-spawns", 400),
            Self::WaterAnimal => ("ticks-per.water-spawns", 1),
            Self::WaterAmbient => ("ticks-per.water-ambient-spawns", 1),
            Self::WaterUndergroundCreature => ("ticks-per.water-underground-creature-spawns", 1),
            Self::Ambient => ("ticks-per.ambient-spawns", 1),
            Self::Axolotl => ("ticks-per.axolotl-spawns", 1),
            Self::Misc => return None,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct CraftIconCache(pub Option<Vec<u8>>);

impl CraftIconCache {
    pub fn data(&self) -> Option<String> {
        let mut result = String::from("data:image/png;base64,");
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for chunk in self.0.as_ref()?.chunks(3) {
            let a = chunk[0];
            let b = chunk.get(1).copied().unwrap_or(0);
            let c = chunk.get(2).copied().unwrap_or(0);
            for (index, code) in [
                a >> 2,
                (a & 3) << 4 | b >> 4,
                (b & 15) << 2 | c >> 6,
                c & 63,
            ]
            .into_iter()
            .enumerate()
            {
                result.push(if index > chunk.len() {
                    '='
                } else {
                    alphabet[usize::from(code)] as char
                });
            }
        }
        Some(result)
    }
}

pub trait Handleable {
    type Handle: ?Sized;
    fn handle(&self) -> &Self::Handle;
}

#[derive(Clone, Debug)]
pub struct RandomSourceWrapper {
    state: u64,
    gaussian: Option<f64>,
}

impl RandomSourceWrapper {
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const MASK: u64 = (1 << 48) - 1;
    pub fn new(seed: i64) -> Self {
        let mut random = Self {
            state: 0,
            gaussian: None,
        };
        random.set_seed(seed);
        random
    }
    pub fn set_seed(&mut self, seed: i64) {
        self.state = (seed as u64 ^ Self::MULTIPLIER) & Self::MASK;
        self.gaussian = None;
    }
    fn bits(&mut self, count: u32) -> u32 {
        self.state = self.state.wrapping_mul(Self::MULTIPLIER).wrapping_add(11) & Self::MASK;
        (self.state >> (48 - count)) as u32
    }
    pub fn next_i32(&mut self) -> i32 {
        self.bits(32) as i32
    }
    pub fn next_bounded(&mut self, bound: i32) -> Option<i32> {
        if bound <= 0 {
            return None;
        }
        let mask = bound - 1;
        if bound & mask == 0 {
            return Some(((i64::from(bound) * i64::from(self.bits(31))) >> 31) as i32);
        }
        loop {
            let bits = self.bits(31) as i32;
            let result = bits % bound;
            if bits.wrapping_sub(result).wrapping_add(mask) >= 0 {
                return Some(result);
            }
        }
    }
    pub fn next_i64(&mut self) -> i64 {
        (i64::from(self.next_i32()) << 32).wrapping_add(i64::from(self.next_i32()))
    }
    pub fn next_bool(&mut self) -> bool {
        self.bits(1) != 0
    }
    pub fn next_f32(&mut self) -> f32 {
        self.bits(24) as f32 / (1 << 24) as f32
    }
    pub fn next_f64(&mut self) -> f64 {
        ((u64::from(self.bits(26)) << 27) | u64::from(self.bits(27))) as f64 / (1u64 << 53) as f64
    }
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(value) = self.gaussian.take() {
            return value;
        }
        loop {
            let x = 2.0 * self.next_f64() - 1.0;
            let y = 2.0 * self.next_f64() - 1.0;
            let length = x * x + y * y;
            if length == 0.0 || length >= 1.0 {
                continue;
            }
            let factor = (-2.0 * length.ln() / length).sqrt();
            self.gaussian = Some(y * factor);
            return x * factor;
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockState {
    pub id: String,
    pub properties: BTreeMap<String, String>,
    pub block_entity: Option<String>,
}

impl Default for BlockState {
    fn default() -> Self {
        Self::new("minecraft:air")
    }
}

impl BlockState {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            properties: BTreeMap::new(),
            block_entity: None,
        }
    }
}

pub trait LevelAccessor {
    fn block(&self, pos: BlockPos) -> BlockState;
    fn set_block(&mut self, pos: BlockPos, state: BlockState, flags: u32) -> bool;
    fn add_entity(&mut self, entity: GenerationEntity) -> bool;
}

pub struct DummyLevelAccessor;

impl LevelAccessor for DummyLevelAccessor {
    fn block(&self, _: BlockPos) -> BlockState {
        BlockState::default()
    }
    fn set_block(&mut self, _: BlockPos, _: BlockState, _: u32) -> bool {
        false
    }
    fn add_entity(&mut self, _: GenerationEntity) -> bool {
        false
    }
}

pub struct DelegatedLevelAccessor<L>(pub L);

impl<L: LevelAccessor> LevelAccessor for DelegatedLevelAccessor<L> {
    fn block(&self, pos: BlockPos) -> BlockState {
        self.0.block(pos)
    }
    fn set_block(&mut self, pos: BlockPos, state: BlockState, flags: u32) -> bool {
        self.0.set_block(pos, state, flags)
    }
    fn add_entity(&mut self, entity: GenerationEntity) -> bool {
        self.0.add_entity(entity)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapturedBlock {
    pub position: BlockPos,
    pub state: BlockState,
    pub flags: u32,
}

pub struct BlockStateListPopulator<L> {
    pub level: L,
    blocks: Vec<CapturedBlock>,
}

impl<L: LevelAccessor> BlockStateListPopulator<L> {
    pub fn new(level: L) -> Self {
        Self {
            level,
            blocks: Vec::new(),
        }
    }
    pub fn snapshots(&self) -> &[CapturedBlock] {
        &self.blocks
    }
    pub fn place_some(
        &mut self,
        mut filter: impl FnMut(&CapturedBlock) -> bool,
        mut before: impl FnMut(&mut CapturedBlock),
    ) {
        for mut snapshot in self.blocks.iter().cloned() {
            if filter(&snapshot) {
                before(&mut snapshot);
                self.level
                    .set_block(snapshot.position, snapshot.state, snapshot.flags);
            }
        }
    }
}

impl<L: LevelAccessor> LevelAccessor for BlockStateListPopulator<L> {
    fn block(&self, pos: BlockPos) -> BlockState {
        self.blocks
            .iter()
            .find(|block| block.position == pos)
            .map_or_else(|| self.level.block(pos), |block| block.state.clone())
    }

    fn set_block(&mut self, pos: BlockPos, mut state: BlockState, flags: u32) -> bool {
        self.blocks.retain(|block| block.position != pos);
        let old = self.level.block(pos);
        if old.id == state.id && state.block_entity.is_none() {
            state.block_entity = old.block_entity;
        }
        self.blocks.push(CapturedBlock {
            position: pos,
            state,
            flags,
        });
        true
    }

    fn add_entity(&mut self, entity: GenerationEntity) -> bool {
        self.level.add_entity(entity)
    }
}

type BlockTransform = Box<
    dyn FnMut(&CraftLimitedRegion, BlockPos, BlockState, &BlockState, &BlockState) -> BlockState,
>;
type EntityTransform = Box<dyn FnMut(&CraftLimitedRegion, &mut GenerationEntity, bool) -> bool>;

pub struct CraftStructureTransformer {
    region: Option<CraftLimitedRegion>,
    blocks: Vec<BlockTransform>,
    entities: Vec<EntityTransform>,
}

impl CraftStructureTransformer {
    pub fn new(region: CraftLimitedRegion) -> Self {
        Self {
            region: Some(region),
            blocks: Vec::new(),
            entities: Vec::new(),
        }
    }
    pub fn add_block_transform(
        &mut self,
        transform: impl FnMut(
            &CraftLimitedRegion,
            BlockPos,
            BlockState,
            &BlockState,
            &BlockState,
        ) -> BlockState
        + 'static,
    ) {
        self.blocks.push(Box::new(transform));
    }
    pub fn add_entity_transform(
        &mut self,
        transform: impl FnMut(&CraftLimitedRegion, &mut GenerationEntity, bool) -> bool + 'static,
    ) {
        self.entities.push(Box::new(transform));
    }
    pub fn can_transform_blocks(&self) -> bool {
        self.region.is_some() && !self.blocks.is_empty()
    }
    pub fn transform_block(
        &mut self,
        pos: BlockPos,
        original: BlockState,
    ) -> Result<BlockState, GenerationError> {
        let Some(region) = self.region.as_ref().filter(|_| !self.blocks.is_empty()) else {
            return Ok(original);
        };
        let world = region.block(pos)?;
        let mut current = original.clone();
        for transform in &mut self.blocks {
            current = transform(region, pos, current, &original, &world);
        }
        Ok(current)
    }
    pub fn transform_entity(&mut self, entity: &mut GenerationEntity) -> bool {
        let Some(region) = self.region.as_ref().filter(|_| !self.entities.is_empty()) else {
            return true;
        };
        entity.generation = true;
        self.entities
            .iter_mut()
            .fold(true, |allow, transform| transform(region, entity, allow))
    }
    pub fn discard(&mut self) -> Result<(bool, Vec<GenerationEntity>), GenerationError> {
        let region = self.region.as_mut().ok_or(GenerationError::Detached)?;
        let entities = region.save_entities()?;
        region.break_link();
        self.region = None;
        self.blocks.clear();
        self.entities.clear();
        Ok(entities)
    }
}

pub struct TransformerLevelAccessor<L> {
    pub delegate: L,
    pub transformer: Option<CraftStructureTransformer>,
}

impl<L: LevelAccessor> LevelAccessor for TransformerLevelAccessor<L> {
    fn block(&self, pos: BlockPos) -> BlockState {
        self.delegate.block(pos)
    }
    fn set_block(&mut self, pos: BlockPos, state: BlockState, flags: u32) -> bool {
        let state = if let Some(transform) = self.transformer.as_mut() {
            match transform.transform_block(pos, state) {
                Ok(state) => state,
                Err(_) => return false,
            }
        } else {
            state
        };
        self.delegate.set_block(pos, state, flags)
    }
    fn add_entity(&mut self, mut entity: GenerationEntity) -> bool {
        if self
            .transformer
            .as_mut()
            .is_some_and(|transform| !transform.transform_entity(&mut entity))
        {
            return false;
        }
        self.delegate.add_entity(entity)
    }
}

pub struct ClassTraverser<'a> {
    parents: &'a BTreeMap<String, Vec<String>>,
    visited: BTreeSet<&'a str>,
    pending: VecDeque<&'a str>,
}

impl<'a> ClassTraverser<'a> {
    pub fn new(owner: &'a str, parents: &'a BTreeMap<String, Vec<String>>) -> Self {
        Self {
            parents,
            visited: BTreeSet::from([owner]),
            pending: VecDeque::from([owner]),
        }
    }
}

impl<'a> Iterator for ClassTraverser<'a> {
    type Item = &'a str;
    fn next(&mut self) -> Option<Self::Item> {
        let next = self.pending.pop_front()?;
        if let Some(parents) = self.parents.get(next) {
            for parent in parents {
                if self.visited.insert(parent) {
                    self.pending.push_back(parent);
                }
            }
        }
        Some(next)
    }
}

#[derive(Clone, Debug, Default)]
pub struct LimitedClassRemapper {
    pub prefixes: BTreeMap<String, String>,
}

impl LimitedClassRemapper {
    pub fn map<'a>(&self, class: &'a str) -> std::borrow::Cow<'a, str> {
        for (from, to) in self.prefixes.iter().rev() {
            if let Some(tail) = class.strip_prefix(from) {
                return std::borrow::Cow::Owned(format!("{to}{tail}"));
            }
        }
        std::borrow::Cow::Borrowed(class)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

pub struct ForwardLogHandler<F>(pub F);

impl<F: Fn(&str, LogLevel, &str, Option<&str>)> ForwardLogHandler<F> {
    pub fn publish(
        &self,
        logger: Option<&str>,
        level: &str,
        message: &str,
        exception: Option<&str>,
    ) {
        let target = match level {
            "SEVERE" => LogLevel::Error,
            "WARNING" => LogLevel::Warn,
            "INFO" => LogLevel::Info,
            "CONFIG" => LogLevel::Debug,
            _ => LogLevel::Trace,
        };
        (self.0)(logger.unwrap_or("null"), target, message, exception);
    }
}

pub trait ShutdownServer: Send + 'static {
    fn halt(&self);
    fn started(&self) -> bool;
    fn running(&self) -> bool;
    fn stopped(&self) -> bool;
    fn fully_shutdown(&self) -> bool;
    fn force_close(&self);
    fn shutdown_logging(&self);
}

pub struct ServerShutdownThread;

impl ServerShutdownThread {
    pub fn spawn(server: impl ShutdownServer) -> std::io::Result<JoinHandle<()>> {
        thread::Builder::new()
            .name("Server Shutdown Thread".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    server.halt();
                    let poll = Duration::from_millis(100);
                    while !server.stopped() && !server.started() && server.running() {
                        thread::sleep(poll);
                    }
                    for _ in 0..10 {
                        if server.stopped() {
                            break;
                        }
                        thread::sleep(poll);
                    }
                    if !server.stopped() {
                        server.force_close();
                    }
                    while !server.fully_shutdown() {
                        thread::sleep(Duration::from_secs(1));
                    }
                }));
                server.shutdown_logging();
                if let Err(error) = result {
                    std::panic::resume_unwind(error);
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_random_and_base64_vectors() {
        assert_eq!(RandomSourceWrapper::new(0).next_i32(), -1155484576);
        assert_eq!(RandomSourceWrapper::new(0).next_i64(), -4962768465676381896);
        assert_eq!(
            CraftIconCache(Some(b"abcde".to_vec())).data().as_deref(),
            Some("data:image/png;base64,YWJjZGU=")
        );
        assert_eq!(CraftVector::to_block_pos([-0.01, 2.5, 0.0]), [-1, 2, 0]);
    }

    #[test]
    fn voxel_overlap_excludes_touching_faces() {
        let shape = CraftVoxelShape(vec![BoundingBox::new([0.0; 3], [1.0; 3])]);
        assert!(!shape.overlaps(&BoundingBox::new([1.0, 0.0, 0.0], [2.0; 3])));
        assert!(shape.overlaps(&BoundingBox::new([0.99, 0.0, 0.0], [2.0; 3])));
    }
}
