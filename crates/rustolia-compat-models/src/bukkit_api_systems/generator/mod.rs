//! Chunk generation callbacks, biome selection, and bounded population access.

pub mod structure;

use std::collections::{BTreeMap, BTreeSet};

pub type BlockPos = [i32; 3];
pub type ChunkPos = [i32; 2];
pub type Biome = String;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Environment {
    Normal,
    Nether,
    TheEnd,
    Custom,
}

pub trait WorldInfo {
    fn name(&self) -> &str;
    fn key(&self) -> &str;
    fn feature_flags(&self) -> &[String] {
        &[]
    }
    fn uid(&self) -> [u8; 16];
    fn environment(&self) -> Environment;
    fn seed(&self) -> i64;
    fn min_height(&self) -> i32;
    fn max_height(&self) -> i32;
    fn vanilla_biome_provider(&self) -> &dyn BiomeProvider;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomeParameterPoint {
    pub temperature: f64,
    pub humidity: f64,
    pub continentalness: f64,
    pub erosion: f64,
    pub depth: f64,
    pub weirdness: f64,
}

pub trait BiomeProvider: Send + Sync {
    fn biome(&self, world: &dyn WorldInfo, pos: BlockPos) -> Biome;
    fn biome_at_parameters(
        &self,
        world: &dyn WorldInfo,
        pos: BlockPos,
        _: &BiomeParameterPoint,
    ) -> Biome {
        self.biome(world, pos)
    }
    fn biomes(&self, world: &dyn WorldInfo) -> Vec<Biome>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockData {
    pub material: String,
    pub properties: BTreeMap<String, String>,
    pub legacy_data: u8,
}
impl BlockData {
    pub fn material(material: impl Into<String>) -> Self {
        Self {
            material: material.into(),
            properties: BTreeMap::new(),
            legacy_data: 0,
        }
    }
}
impl Default for BlockData {
    fn default() -> Self {
        Self::material("minecraft:air")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationError {
    InvalidBounds,
    OutOfBounds,
    Unsupported,
}

/// Chunk-local writes outside the chunk are ignored. Region upper bounds are exclusive.
#[derive(Clone, Debug)]
pub struct ChunkData {
    min_height: i32,
    max_height: i32,
    blocks: BTreeMap<BlockPos, BlockData>,
    biomes: BTreeMap<BlockPos, Biome>,
    default_biome: Biome,
}
impl ChunkData {
    pub fn new(
        min_height: i32,
        max_height: i32,
        default_biome: Biome,
    ) -> Result<Self, GenerationError> {
        if min_height >= max_height {
            return Err(GenerationError::InvalidBounds);
        }
        Ok(Self {
            min_height,
            max_height,
            blocks: BTreeMap::new(),
            biomes: BTreeMap::new(),
            default_biome,
        })
    }
    pub fn min_height(&self) -> i32 {
        self.min_height
    }
    pub fn max_height(&self) -> i32 {
        self.max_height
    }
    pub fn contains(&self, [x, y, z]: BlockPos) -> bool {
        (0..16).contains(&x)
            && (0..16).contains(&z)
            && (self.min_height..self.max_height).contains(&y)
    }
    pub fn biome(&self, pos: BlockPos) -> &str {
        let [x, y, z] = pos;
        let y = y.clamp(self.min_height, self.max_height - 1);
        self.biomes
            .get(&[(x & 15) >> 2, y >> 2, (z & 15) >> 2])
            .unwrap_or(&self.default_biome)
    }
    pub fn initialize_biome(&mut self, pos: BlockPos, biome: Biome) {
        if self.contains(pos) {
            self.biomes
                .insert(pos.map(|coordinate| coordinate >> 2), biome);
        }
    }
    pub fn set_block(&mut self, pos: BlockPos, data: BlockData) {
        if self.contains(pos) {
            write_block(&mut self.blocks, pos, data);
        }
    }
    pub fn block_data(&self, pos: BlockPos) -> BlockData {
        self.blocks.get(&pos).cloned().unwrap_or_default()
    }
    pub fn material(&self, pos: BlockPos) -> &str {
        self.blocks
            .get(&pos)
            .map_or("minecraft:air", |data| &data.material)
    }
    pub fn legacy_data(&self, pos: BlockPos) -> u8 {
        self.blocks.get(&pos).map_or(0, |data| data.legacy_data)
    }
    pub fn set_region(&mut self, min: BlockPos, max: BlockPos, data: BlockData) {
        let x_range = min[0].max(0)..max[0].min(16);
        let y_range = min[1].max(self.min_height)..max[1].min(self.max_height);
        let z_range = min[2].max(0)..max[2].min(16);
        if x_range.is_empty() || y_range.is_empty() || z_range.is_empty() {
            return;
        }
        for x in x_range {
            for y in y_range.clone() {
                for z in z_range.clone() {
                    write_block(&mut self.blocks, [x, y, z], data.clone());
                }
            }
        }
    }
}
fn write_block(blocks: &mut BTreeMap<BlockPos, BlockData>, pos: BlockPos, data: BlockData) {
    if data.material == "minecraft:air" {
        blocks.remove(&pos);
    } else {
        blocks.insert(pos, data);
    }
}

pub trait BiomeGrid {
    fn biome(&self, x: i32, z: i32) -> Biome;
    fn biome_3d(&self, pos: BlockPos) -> Biome;
    fn set_biome(&mut self, x: i32, z: i32, biome: Biome);
    fn set_biome_3d(&mut self, pos: BlockPos, biome: Biome);
}

pub trait GenerationRandom {
    fn next_u64(&mut self) -> u64;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightMap {
    WorldSurface,
    WorldSurfaceWg,
    OceanFloor,
    OceanFloorWg,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

pub struct GenerationContext<'a> {
    pub world: &'a dyn WorldInfo,
    pub random: &'a mut dyn GenerationRandom,
    pub chunk: ChunkPos,
}

pub trait ChunkGenerator: Send + Sync {
    fn generate_noise(&self, _: &mut GenerationContext<'_>, _: &mut ChunkData) {}
    fn generate_surface(&self, _: &mut GenerationContext<'_>, _: &mut ChunkData) {}
    fn generate_bedrock(&self, _: &mut GenerationContext<'_>, _: &mut ChunkData) {}
    fn generate_caves(&self, _: &mut GenerationContext<'_>, _: &mut ChunkData) {}
    fn default_biome_provider(&self, _: &dyn WorldInfo) -> Option<&dyn BiomeProvider> {
        None
    }
    fn base_height(
        &self,
        _: &dyn WorldInfo,
        _: &mut dyn GenerationRandom,
        _: i32,
        _: i32,
        _: HeightMap,
    ) -> Result<i32, GenerationError> {
        Err(GenerationError::Unsupported)
    }
    fn generate_chunk_data(
        &self,
        _: &mut GenerationContext<'_>,
        _: &mut dyn BiomeGrid,
    ) -> Result<ChunkData, GenerationError> {
        Err(GenerationError::Unsupported)
    }
    fn can_spawn(&self, world: &dyn WorldInfo, highest_material: &str) -> bool {
        let material = highest_material
            .strip_prefix("minecraft:")
            .unwrap_or(highest_material);
        match world.environment() {
            Environment::Nether => true,
            Environment::TheEnd => !matches!(material, "air" | "water" | "lava"),
            _ => matches!(material, "sand" | "gravel"),
        }
    }
    fn default_populators(&self, _: &dyn WorldInfo) -> Vec<&dyn BlockPopulator> {
        Vec::new()
    }
    fn fixed_spawn_location(
        &self,
        _: &dyn WorldInfo,
        _: &mut dyn GenerationRandom,
    ) -> Option<[f64; 3]> {
        None
    }
    fn is_parallel_capable(&self) -> bool {
        false
    }
    fn should_generate_noise(&self) -> bool {
        false
    }
    fn should_generate_surface(&self) -> bool {
        false
    }
    fn should_generate_bedrock(&self) -> bool {
        false
    }
    fn should_generate_caves(&self) -> bool {
        false
    }
    fn should_generate_decorations(&self) -> bool {
        false
    }
    fn should_generate_mobs(&self) -> bool {
        false
    }
    fn should_generate_structures(&self) -> bool {
        false
    }
    fn should_generate_noise_at(&self, _: &mut GenerationContext<'_>) -> bool {
        self.should_generate_noise()
    }
    fn should_generate_surface_at(&self, _: &mut GenerationContext<'_>) -> bool {
        self.should_generate_surface()
    }
    fn should_generate_caves_at(&self, _: &mut GenerationContext<'_>) -> bool {
        self.should_generate_caves()
    }
    fn should_generate_decorations_at(&self, _: &mut GenerationContext<'_>) -> bool {
        self.should_generate_decorations()
    }
    fn should_generate_mobs_at(&self, _: &mut GenerationContext<'_>) -> bool {
        self.should_generate_mobs()
    }
    fn should_generate_structures_at(&self, _: &mut GenerationContext<'_>) -> bool {
        self.should_generate_structures()
    }
}

pub trait BlockPopulator: Send + Sync {
    fn populate_legacy(&self, _: &mut GenerationContext<'_>, _: &mut ChunkData) {}
    fn populate(&self, _: &mut GenerationContext<'_>, _: &mut LimitedRegion<'_>) {}
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockState {
    pub data: BlockData,
    pub tile_data: Option<super::configuration::Value>,
}

/// Population accesses world coordinates within the buffered chunk and world heights.
pub struct LimitedRegion<'a> {
    world: &'a dyn WorldInfo,
    center: ChunkPos,
    buffer: i32,
    blocks: BTreeMap<BlockPos, BlockState>,
    biomes: BTreeMap<BlockPos, Biome>,
    block_updates: BTreeSet<BlockPos>,
    fluid_updates: BTreeSet<BlockPos>,
}
impl<'a> LimitedRegion<'a> {
    pub fn new(
        world: &'a dyn WorldInfo,
        center: ChunkPos,
        buffer: i32,
    ) -> Result<Self, GenerationError> {
        if buffer < 0 || world.min_height() >= world.max_height() {
            return Err(GenerationError::InvalidBounds);
        }
        Ok(Self {
            world,
            center,
            buffer,
            blocks: BTreeMap::new(),
            biomes: BTreeMap::new(),
            block_updates: BTreeSet::new(),
            fluid_updates: BTreeSet::new(),
        })
    }
    pub fn world(&self) -> &dyn WorldInfo {
        self.world
    }
    pub fn buffer(&self) -> i32 {
        self.buffer
    }
    pub fn center_chunk(&self) -> ChunkPos {
        self.center
    }
    pub fn center_block(&self) -> [i32; 2] {
        self.center.map(|coordinate| coordinate << 4)
    }
    pub fn is_in_region(&self, [x, y, z]: BlockPos) -> bool {
        let buffer = i64::from(self.buffer);
        let within = |chunk, coordinate| {
            let start = i64::from(chunk) * 16;
            (start - buffer..start + 16 + buffer).contains(&i64::from(coordinate))
        };
        within(self.center[0], x)
            && within(self.center[1], z)
            && (self.world.min_height()..self.world.max_height()).contains(&y)
    }
    pub fn contains_location(&self, position: [f64; 3]) -> bool {
        position
            .iter()
            .all(|coordinate| (f64::from(i32::MIN)..f64::from(i32::MAX) + 1.0).contains(coordinate))
            && self.is_in_region(position.map(|coordinate| coordinate.floor() as i32))
    }
    fn check(&self, pos: BlockPos) -> Result<(), GenerationError> {
        self.is_in_region(pos)
            .then_some(())
            .ok_or(GenerationError::OutOfBounds)
    }
    pub fn block_state(&self, pos: BlockPos) -> Result<Option<&BlockState>, GenerationError> {
        self.check(pos)?;
        Ok(self.blocks.get(&pos))
    }
    pub fn set_block_state(
        &mut self,
        pos: BlockPos,
        state: BlockState,
    ) -> Result<(), GenerationError> {
        self.check(pos)?;
        self.blocks.insert(pos, state);
        Ok(())
    }
    pub fn changed_blocks(&self) -> impl Iterator<Item = (BlockPos, &BlockState)> {
        self.blocks.iter().map(|(&pos, state)| (pos, state))
    }
    pub fn tile_entities(&self) -> impl Iterator<Item = (BlockPos, &BlockState)> {
        self.blocks
            .iter()
            .filter(|(_, state)| state.tile_data.is_some())
            .map(|(&pos, state)| (pos, state))
    }
    pub fn biome(&self, pos: BlockPos) -> Result<Biome, GenerationError> {
        self.check(pos)?;
        Ok(self
            .biomes
            .get(&pos)
            .cloned()
            .unwrap_or_else(|| self.world.vanilla_biome_provider().biome(self.world, pos)))
    }
    pub fn set_biome(&mut self, pos: BlockPos, biome: Biome) -> Result<(), GenerationError> {
        self.check(pos)?;
        self.biomes.insert(pos, biome);
        Ok(())
    }
    pub fn schedule_block_update(&mut self, pos: BlockPos) -> Result<(), GenerationError> {
        self.check(pos)?;
        self.block_updates.insert(pos);
        Ok(())
    }
    pub fn schedule_fluid_update(&mut self, pos: BlockPos) -> Result<(), GenerationError> {
        self.check(pos)?;
        self.fluid_updates.insert(pos);
        Ok(())
    }
    pub fn block_updates(&self) -> &BTreeSet<BlockPos> {
        &self.block_updates
    }
    pub fn fluid_updates(&self) -> &BTreeSet<BlockPos> {
        &self.fluid_updates
    }
}

impl BiomeParameterPoint {
    pub fn min_temperature(&self) -> f64 {
        self.temperature
    }
    pub fn max_temperature(&self) -> f64 {
        self.temperature
    }
    pub fn min_humidity(&self) -> f64 {
        self.humidity
    }
    pub fn max_humidity(&self) -> f64 {
        self.humidity
    }
    pub fn min_continentalness(&self) -> f64 {
        self.continentalness
    }
    pub fn max_continentalness(&self) -> f64 {
        self.continentalness
    }
    pub fn min_erosion(&self) -> f64 {
        self.erosion
    }
    pub fn max_erosion(&self) -> f64 {
        self.erosion
    }
    pub fn min_depth(&self) -> f64 {
        self.depth
    }
    pub fn max_depth(&self) -> f64 {
        self.depth
    }
    pub fn min_weirdness(&self) -> f64 {
        self.weirdness
    }
    pub fn max_weirdness(&self) -> f64 {
        self.weirdness
    }
}
