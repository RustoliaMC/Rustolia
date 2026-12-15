use super::util::{
    BlockPos, BlockState, BoundingBox, CraftNamespacedKey, RandomSourceWrapper, Vec3,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GenerationError {
    InvalidHeight,
    OutOfBounds,
    Detached,
    Unsupported,
    InvalidBiome,
    InvalidMaterial,
    MismatchedState,
    EntityOutsideRegion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftWorldInfo {
    pub name: String,
    pub uid: [u8; 16],
    pub environment: CraftNamespacedKey,
    pub seed: i64,
    pub min_height: i32,
    pub max_height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CraftBiomeParameterPoint {
    pub temperature: f64,
    pub humidity: f64,
    pub continentalness: f64,
    pub erosion: f64,
    pub depth: f64,
    pub weirdness: f64,
}

impl CraftBiomeParameterPoint {
    pub fn from_quantized(values: [i64; 6]) -> Self {
        let [
            temperature,
            humidity,
            continentalness,
            erosion,
            depth,
            weirdness,
        ] = values.map(|value| f64::from(value as f32 / 10_000.0));
        Self {
            temperature,
            humidity,
            continentalness,
            erosion,
            depth,
            weirdness,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CraftChunkData {
    min_height: i32,
    max_height: i32,
    attached: bool,
    blocks: BTreeMap<BlockPos, BlockState>,
    biomes: BTreeMap<BlockPos, CraftNamespacedKey>,
    default_biome: CraftNamespacedKey,
}

fn contains_horizontal(x: i32, z: i32) -> bool {
    (0..16).contains(&x) && (0..16).contains(&z)
}

impl CraftChunkData {
    pub fn new(
        min_height: i32,
        max_height: i32,
        default_biome: CraftNamespacedKey,
    ) -> Result<Self, GenerationError> {
        if min_height >= max_height {
            return Err(GenerationError::InvalidHeight);
        }
        Ok(Self {
            min_height,
            max_height,
            attached: true,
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
    pub fn break_link(&mut self) {
        self.attached = false;
    }

    fn handle(&self) -> Result<(), GenerationError> {
        if self.attached {
            Ok(())
        } else {
            Err(GenerationError::Detached)
        }
    }

    pub fn contains(&self, [x, y, z]: BlockPos) -> bool {
        contains_horizontal(x, z) && (self.min_height..self.max_height).contains(&y)
    }

    pub fn block(&self, pos: BlockPos) -> Result<BlockState, GenerationError> {
        if !self.contains(pos) {
            return Ok(BlockState::default());
        }
        self.handle()?;
        Ok(self.blocks.get(&pos).cloned().unwrap_or_default())
    }

    pub fn legacy_data(&self, pos: BlockPos) -> Result<u8, GenerationError> {
        Ok(super::util::CraftMagicNumbers::to_legacy_data(
            &self.block(pos)?,
        ))
    }

    pub fn set_legacy_block(
        &mut self,
        pos: BlockPos,
        data: &super::legacy::MaterialData,
    ) -> Result<(), GenerationError> {
        let state = super::util::CraftMagicNumbers::block_from_material_data(data)
            .map_err(|_| GenerationError::InvalidMaterial)?;
        self.set_block(pos, state)
    }

    pub fn set_block(&mut self, pos: BlockPos, state: BlockState) -> Result<(), GenerationError> {
        if self.contains(pos) {
            self.handle()?;
            if state == BlockState::default() {
                self.blocks.remove(&pos);
            } else {
                self.blocks.insert(pos, state);
            }
        }
        Ok(())
    }

    /// Fills the intersection with this chunk. The upper corner is exclusive.
    pub fn set_region(
        &mut self,
        min: BlockPos,
        max: BlockPos,
        state: &BlockState,
    ) -> Result<(), GenerationError> {
        let min = [min[0].max(0), min[1].max(self.min_height), min[2].max(0)];
        let max = [max[0].min(16), max[1].min(self.max_height), max[2].min(16)];
        if (0..3).any(|axis| min[axis] >= max[axis]) {
            return Ok(());
        }
        self.handle()?;
        for y in min[1]..max[1] {
            for x in min[0]..max[0] {
                for z in min[2]..max[2] {
                    self.set_block([x, y, z], state.clone())?;
                }
            }
        }
        Ok(())
    }

    pub fn biome(&self, [x, y, z]: BlockPos) -> Result<&CraftNamespacedKey, GenerationError> {
        self.handle()?;
        let y = y.clamp(self.min_height, self.max_height - 1);
        Ok(self
            .biomes
            .get(&[x.rem_euclid(16) >> 2, y >> 2, z.rem_euclid(16) >> 2])
            .unwrap_or(&self.default_biome))
    }

    pub fn set_biome(
        &mut self,
        pos @ [x, y, z]: BlockPos,
        biome: CraftNamespacedKey,
    ) -> Result<(), GenerationError> {
        if !self.contains(pos) {
            return Err(GenerationError::OutOfBounds);
        }
        self.handle()?;
        self.biomes.insert([x >> 2, y >> 2, z >> 2], biome);
        Ok(())
    }

    /// Highest matching block, or the heightmap sentinel when the column is empty.
    pub fn height(
        &self,
        x: i32,
        z: i32,
        matches: impl Fn(&BlockState) -> bool,
    ) -> Result<i32, GenerationError> {
        if !contains_horizontal(x, z) {
            return Err(GenerationError::OutOfBounds);
        }
        self.handle()?;
        Ok(self
            .blocks
            .iter()
            .filter_map(|(&[bx, y, bz], state)| (x == bx && z == bz && matches(state)).then_some(y))
            .max()
            .unwrap_or(self.min_height.saturating_sub(1)))
    }

    pub fn block_entities(&self) -> impl Iterator<Item = (&BlockPos, &BlockState)> {
        self.blocks
            .iter()
            .filter(|(_, state)| state.block_entity.is_some())
    }
}

#[derive(Clone, Debug)]
pub struct OldCraftChunkData {
    chunk: CraftChunkData,
    sections: BTreeSet<i32>,
}

impl OldCraftChunkData {
    pub fn new(chunk: CraftChunkData) -> Self {
        Self {
            chunk,
            sections: BTreeSet::new(),
        }
    }
    pub fn block(&self, position: BlockPos) -> Result<BlockState, GenerationError> {
        self.chunk.block(position)
    }
    pub fn biome(&self, _: BlockPos) -> Result<&CraftNamespacedKey, GenerationError> {
        Err(GenerationError::Unsupported)
    }
    pub fn height(&self, _: i32, _: i32) -> Result<i32, GenerationError> {
        Err(GenerationError::Unsupported)
    }

    pub fn set_block(&mut self, pos: BlockPos, state: BlockState) -> Result<(), GenerationError> {
        if self.chunk.contains(pos) {
            self.sections.insert(pos[1] >> 4);
        }
        self.chunk.set_block(pos, state)
    }

    pub fn set_region(
        &mut self,
        min: BlockPos,
        max: BlockPos,
        state: &BlockState,
    ) -> Result<(), GenerationError> {
        self.chunk.set_region(min, max, state)?;
        let lower = min[1].max(self.chunk.min_height);
        let upper = max[1].min(self.chunk.max_height);
        if min[0].max(0) < max[0].min(16) && min[2].max(0) < max[2].min(16) && lower < upper {
            self.sections.extend((lower >> 4)..=((upper - 1) >> 4));
        }
        Ok(())
    }

    pub fn merge_into(self, destination: &mut CraftChunkData) -> Result<(), GenerationError> {
        destination.handle()?;
        destination
            .blocks
            .retain(|pos, _| !self.sections.contains(&(pos[1] >> 4)));
        for (pos, state) in self.chunk.blocks {
            destination.set_block(pos, state)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenerationEntity {
    pub id: u128,
    pub position: Vec3,
    pub alive: bool,
    pub generation: bool,
    pub passengers: Vec<GenerationEntity>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum UpdateKind {
    Block,
    Fluid,
}

pub struct CraftLimitedRegion {
    center: [i32; 2],
    bounds: BoundingBox,
    attached: bool,
    blocks: BTreeMap<BlockPos, BlockState>,
    biomes: BTreeMap<BlockPos, CraftNamespacedKey>,
    default_biome: CraftNamespacedKey,
    updates: BTreeSet<(BlockPos, UpdateKind)>,
    entities_loaded: bool,
    entities: Vec<GenerationEntity>,
    outside_entities: Vec<GenerationEntity>,
}

impl CraftLimitedRegion {
    pub const BUFFER: i32 = 16;

    pub fn new(
        center: [i32; 2],
        world: &CraftWorldInfo,
        default_biome: CraftNamespacedKey,
    ) -> Result<Self, GenerationError> {
        if world.min_height >= world.max_height {
            return Err(GenerationError::InvalidHeight);
        }
        let [x, z] = center.map(|coord| f64::from(coord) * 16.0);
        Ok(Self {
            center,
            bounds: BoundingBox::new(
                [x - 16.0, world.min_height.into(), z - 16.0],
                [x + 32.0, world.max_height.into(), z + 32.0],
            ),
            attached: true,
            blocks: BTreeMap::new(),
            biomes: BTreeMap::new(),
            default_biome,
            updates: BTreeSet::new(),
            entities_loaded: false,
            entities: Vec::new(),
            outside_entities: Vec::new(),
        })
    }
    pub fn center_chunk(&self) -> [i32; 2] {
        self.center
    }
    pub fn bounds(&self) -> BoundingBox {
        self.bounds
    }
    pub fn is_in_region(&self, position: Vec3) -> bool {
        self.bounds.contains(position)
    }
    pub fn break_link(&mut self) {
        self.attached = false;
    }

    fn handle(&self) -> Result<(), GenerationError> {
        if self.attached {
            Ok(())
        } else {
            Err(GenerationError::Detached)
        }
    }

    fn check(&self, pos: BlockPos) -> Result<(), GenerationError> {
        if !self.is_in_region(pos.map(f64::from)) {
            return Err(GenerationError::OutOfBounds);
        }
        self.handle()
    }

    pub fn block(&self, pos: BlockPos) -> Result<BlockState, GenerationError> {
        self.check(pos)?;
        Ok(self.blocks.get(&pos).cloned().unwrap_or_default())
    }
    pub fn set_block(&mut self, pos: BlockPos, state: BlockState) -> Result<(), GenerationError> {
        self.check(pos)?;
        if state == BlockState::default() {
            self.blocks.remove(&pos);
        } else {
            self.blocks.insert(pos, state);
        }
        Ok(())
    }
    pub fn set_block_entity(
        &mut self,
        pos: BlockPos,
        state: &BlockState,
    ) -> Result<(), GenerationError> {
        self.check(pos)?;
        let Some(current) = self.blocks.get_mut(&pos) else {
            if state.id == "minecraft:air" {
                return Ok(());
            }
            return Err(GenerationError::MismatchedState);
        };
        if current.id != state.id
            || !state
                .properties
                .iter()
                .all(|(key, value)| current.properties.get(key) == Some(value))
        {
            return Err(GenerationError::MismatchedState);
        }
        if current.block_entity.is_some() && state.block_entity.is_some() {
            current.block_entity.clone_from(&state.block_entity);
        }
        Ok(())
    }
    pub fn biome(&self, pos: BlockPos) -> Result<&CraftNamespacedKey, GenerationError> {
        self.check(pos)?;
        Ok(self
            .biomes
            .get(&pos.map(|coord| coord >> 2))
            .unwrap_or(&self.default_biome))
    }
    pub fn set_biome(
        &mut self,
        pos: BlockPos,
        biome: CraftNamespacedKey,
    ) -> Result<(), GenerationError> {
        self.check(pos)?;
        self.biomes.insert(pos.map(|coord| coord >> 2), biome);
        Ok(())
    }
    pub fn height(
        &self,
        x: i32,
        z: i32,
        matches: impl Fn(&BlockState) -> bool,
    ) -> Result<i32, GenerationError> {
        let bottom = self.bounds.min[1] as i32;
        self.check([x, bottom, z])?;
        Ok(self
            .blocks
            .iter()
            .filter_map(|(&[bx, y, bz], state)| (x == bx && z == bz && matches(state)).then_some(y))
            .max()
            .unwrap_or(bottom.saturating_sub(1)))
    }
    pub fn schedule_update(
        &mut self,
        pos: BlockPos,
        kind: UpdateKind,
    ) -> Result<(), GenerationError> {
        self.check(pos)?;
        self.updates.insert((pos, kind));
        Ok(())
    }
    pub fn take_updates(&mut self) -> BTreeSet<(BlockPos, UpdateKind)> {
        std::mem::take(&mut self.updates)
    }
    pub fn tile_entities(
        &self,
    ) -> Result<impl Iterator<Item = (&BlockPos, &BlockState)>, GenerationError> {
        self.handle()?;
        Ok(self
            .blocks
            .iter()
            .filter(|(_, state)| state.block_entity.is_some()))
    }
    pub fn generate_tree(
        &mut self,
        blocks: impl IntoIterator<Item = (BlockPos, BlockState)>,
        mut allow: impl FnMut(BlockPos, &mut BlockState) -> bool,
    ) -> Result<bool, GenerationError> {
        let blocks: Vec<_> = blocks.into_iter().collect();
        for (pos, _) in &blocks {
            self.check(*pos)?;
        }
        let nonempty = !blocks.is_empty();
        for (pos, mut state) in blocks {
            if allow(pos, &mut state) {
                self.set_block(pos, state)?;
            }
        }
        Ok(nonempty)
    }
    pub fn load_entities(
        &mut self,
        input: impl IntoIterator<Item = GenerationEntity>,
    ) -> Result<(), GenerationError> {
        if self.entities_loaded {
            return Ok(());
        }
        self.handle()?;
        for mut entity in input {
            if self.is_in_region(entity.position) {
                entity.generation = true;
                self.entities.push(entity);
            } else {
                self.outside_entities.push(entity);
            }
        }
        self.entities_loaded = true;
        Ok(())
    }
    pub fn spawn(&mut self, mut entity: GenerationEntity) -> Result<(), GenerationError> {
        if !self.is_in_region(entity.position) {
            return Err(GenerationError::OutOfBounds);
        }
        self.handle()?;
        entity.generation = true;
        self.entities.push(entity);
        Ok(())
    }
    pub fn entities_mut(&mut self) -> Result<&mut [GenerationEntity], GenerationError> {
        self.handle()?;
        Ok(&mut self.entities)
    }
    /// The boolean indicates whether to replace existing entity storage.
    pub fn save_entities(&mut self) -> Result<(bool, Vec<GenerationEntity>), GenerationError> {
        self.handle()?;
        if self
            .entities
            .iter()
            .any(|e| e.alive && !self.is_in_region(e.position))
        {
            return Err(GenerationError::EntityOutsideRegion);
        }
        let mut output = std::mem::take(&mut self.entities);
        output.retain(|entity| entity.alive);
        output.append(&mut self.outside_entities);
        Ok((self.entities_loaded, output))
    }
}

pub trait BiomeProvider {
    fn biomes(&self, world: &CraftWorldInfo) -> Vec<CraftNamespacedKey>;
    fn biome(
        &self,
        world: &CraftWorldInfo,
        position: BlockPos,
        climate: CraftBiomeParameterPoint,
    ) -> CraftNamespacedKey;
}

pub struct CustomWorldChunkManager<P> {
    pub world: CraftWorldInfo,
    pub provider: P,
    pub registered: BTreeSet<CraftNamespacedKey>,
}

impl<P: BiomeProvider> CustomWorldChunkManager<P> {
    pub fn possible_biomes(&self) -> Result<Vec<CraftNamespacedKey>, GenerationError> {
        let biomes = self.provider.biomes(&self.world);
        if biomes.iter().any(|key| !self.registered.contains(key)) {
            return Err(GenerationError::InvalidBiome);
        }
        Ok(biomes)
    }

    pub fn biome(
        &self,
        quart: BlockPos,
        sampler: impl FnOnce(BlockPos) -> [i64; 6],
    ) -> Result<CraftNamespacedKey, GenerationError> {
        let key = self.provider.biome(
            &self.world,
            quart.map(|value| value.wrapping_mul(4)),
            CraftBiomeParameterPoint::from_quantized(sampler(quart)),
        );
        if self.registered.contains(&key) {
            Ok(key)
        } else {
            Err(GenerationError::InvalidBiome)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GenerationStage {
    Structures,
    Noise,
    Surface,
    Bedrock,
    Caves,
    Decorations,
    Mobs,
}

impl GenerationStage {
    fn salt(self) -> &'static str {
        match self {
            Self::Structures => "should-structures",
            Self::Noise => "should-noise",
            Self::Surface => "should-surface",
            Self::Bedrock => "should-bedrock",
            Self::Caves => "should-caves",
            Self::Decorations => "should-decoration",
            Self::Mobs => "should-mobs",
        }
    }
}

pub trait InternalChunkGenerator {
    fn generate(
        &mut self,
        stage: GenerationStage,
        world: &CraftWorldInfo,
        position: [i32; 2],
        random: &mut RandomSourceWrapper,
        chunk: &mut CraftChunkData,
    ) -> Result<(), GenerationError>;
}

pub trait PluginChunkGenerator: InternalChunkGenerator {
    fn should_generate(
        &self,
        _: GenerationStage,
        _: &CraftWorldInfo,
        _: [i32; 2],
        _: &mut RandomSourceWrapper,
    ) -> bool {
        true
    }
    fn generate_legacy(
        &mut self,
        _: &CraftWorldInfo,
        _: [i32; 2],
        _: &mut RandomSourceWrapper,
        _: &mut CraftChunkData,
    ) -> Result<OldCraftChunkData, GenerationError> {
        Err(GenerationError::Unsupported)
    }
    fn base_height(&mut self, _: &CraftWorldInfo, _: i32, _: i32) -> Result<i32, GenerationError> {
        Err(GenerationError::Unsupported)
    }
}

pub struct CustomChunkGenerator<D, P> {
    pub delegate: D,
    pub plugin: P,
    new_api: bool,
    implements_base_height: bool,
}

impl<D: InternalChunkGenerator, P: PluginChunkGenerator> CustomChunkGenerator<D, P> {
    pub fn new(delegate: D, plugin: P) -> Self {
        Self {
            delegate,
            plugin,
            new_api: false,
            implements_base_height: true,
        }
    }

    pub fn run(
        &mut self,
        stage: GenerationStage,
        world: &CraftWorldInfo,
        [x, z]: [i32; 2],
        chunk: &mut CraftChunkData,
    ) -> Result<(), GenerationError> {
        let hash = stage.salt().bytes().fold(0i32, |acc, byte| {
            acc.wrapping_mul(31).wrapping_add(byte.into())
        });
        let seed = position_seed(x, hash, z) ^ world.seed;
        let position = [x, z];
        let mut random = RandomSourceWrapper::new(seed);
        if stage != GenerationStage::Bedrock
            && self
                .plugin
                .should_generate(stage, world, position, &mut random)
        {
            self.delegate
                .generate(stage, world, position, &mut random, chunk)?;
        }
        if matches!(
            stage,
            GenerationStage::Noise
                | GenerationStage::Surface
                | GenerationStage::Bedrock
                | GenerationStage::Caves
        ) {
            let callback_seed = if stage == GenerationStage::Caves {
                world.seed
            } else {
                legacy_chunk_seed(x, z)
            };
            random.set_seed(callback_seed);
            self.plugin
                .generate(stage, world, position, &mut random, chunk)?;
        }
        if stage == GenerationStage::Bedrock && !self.new_api {
            random.set_seed(legacy_chunk_seed(x, z));
            match self
                .plugin
                .generate_legacy(world, position, &mut random, chunk)
            {
                Err(GenerationError::Unsupported) => self.new_api = true,
                result => result?.merge_into(chunk)?,
            }
        }
        Ok(())
    }

    pub fn build_terrain(
        &mut self,
        world: &CraftWorldInfo,
        position: [i32; 2],
        chunk: &mut CraftChunkData,
    ) -> Result<(), GenerationError> {
        for stage in [
            GenerationStage::Noise,
            GenerationStage::Surface,
            GenerationStage::Bedrock,
            GenerationStage::Caves,
        ] {
            self.run(stage, world, position, chunk)?;
        }
        Ok(())
    }

    pub fn base_height(
        &mut self,
        world: &CraftWorldInfo,
        x: i32,
        z: i32,
        vanilla: impl FnOnce() -> Result<i32, GenerationError>,
    ) -> Result<i32, GenerationError> {
        if self.implements_base_height {
            match self.plugin.base_height(world, x, z) {
                Err(GenerationError::Unsupported) => self.implements_base_height = false,
                result => return result,
            }
        }
        vanilla()
    }
}

fn legacy_chunk_seed(x: i32, z: i32) -> i64 {
    i64::from(x)
        .wrapping_mul(341873128712)
        .wrapping_add(i64::from(z).wrapping_mul(132897987541))
}

fn position_seed(x: i32, y: i32, z: i32) -> i64 {
    let seed = i64::from(x.wrapping_mul(3_129_871)) ^ (i64::from(z) * 116_129_781) ^ i64::from(y);
    seed.wrapping_mul(seed)
        .wrapping_mul(42_317_861)
        .wrapping_add(seed.wrapping_mul(11))
        >> 16
}

pub mod structure {
    use super::{BoundingBox, CraftNamespacedKey};

    #[derive(Clone, Debug, PartialEq)]
    pub struct CraftStructurePiece {
        pub bounds: BoundingBox,
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct CraftStructureType {
        pub key: CraftNamespacedKey,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct CraftGeneratedStructure {
        pub key: CraftNamespacedKey,
        pub bounds: BoundingBox,
        pub pieces: Vec<CraftStructurePiece>,
        pub persistent_data: std::collections::BTreeMap<CraftNamespacedKey, Vec<u8>>,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> CraftWorldInfo {
        CraftWorldInfo {
            name: "test".into(),
            uid: [0; 16],
            environment: "overworld".parse().unwrap(),
            seed: 0,
            min_height: -64,
            max_height: 320,
        }
    }

    #[test]
    fn chunk_fill_clips_exclusive_bounds_and_checks_handle() {
        let mut chunk = CraftChunkData::new(-64, 320, "plains".parse().unwrap()).unwrap();
        let stone = BlockState::new("minecraft:stone");
        chunk
            .set_region([-8, -65, 15], [20, -63, 30], &stone)
            .unwrap();
        assert_eq!(chunk.block([15, -64, 15]), Ok(stone));
        assert_eq!(chunk.block([16, -64, 15]), Ok(BlockState::default()));
        assert_eq!(chunk.block([15, -63, 15]), Ok(BlockState::default()));
        assert_eq!(
            chunk.height(-1, 0, |_| true),
            Err(GenerationError::OutOfBounds)
        );
        chunk.break_link();
        assert_eq!(chunk.block([0, 0, 0]), Err(GenerationError::Detached));
    }

    #[test]
    fn terrain_hooks_use_chunk_and_world_seeds_in_stage_order() {
        #[derive(Default)]
        struct Trace(Vec<(GenerationStage, i32)>);
        impl InternalChunkGenerator for Trace {
            fn generate(
                &mut self,
                stage: GenerationStage,
                _: &CraftWorldInfo,
                _: [i32; 2],
                random: &mut RandomSourceWrapper,
                _: &mut CraftChunkData,
            ) -> Result<(), GenerationError> {
                self.0.push((stage, random.next_i32()));
                Ok(())
            }
        }
        impl PluginChunkGenerator for Trace {
            fn should_generate(
                &self,
                stage: GenerationStage,
                _: &CraftWorldInfo,
                _: [i32; 2],
                _: &mut RandomSourceWrapper,
            ) -> bool {
                stage != GenerationStage::Noise
            }
        }
        let mut generator = CustomChunkGenerator::new(Trace::default(), Trace::default());
        let mut world = world();
        world.seed = 7;
        let mut chunk = CraftChunkData::new(-64, 320, "plains".parse().unwrap()).unwrap();
        generator
            .build_terrain(&world, [2, -3], &mut chunk)
            .unwrap();
        let sampled = RandomSourceWrapper::new(legacy_chunk_seed(2, -3)).next_i32();
        assert_eq!(
            generator.plugin.0,
            [
                (GenerationStage::Noise, sampled),
                (GenerationStage::Surface, sampled),
                (GenerationStage::Bedrock, sampled),
                (
                    GenerationStage::Caves,
                    RandomSourceWrapper::new(7).next_i32()
                ),
            ]
        );
        assert_eq!(
            generator
                .delegate
                .0
                .iter()
                .map(|(stage, _)| *stage)
                .collect::<Vec<_>>(),
            [GenerationStage::Surface, GenerationStage::Caves]
        );
    }

    #[test]
    fn limited_region_bounds_do_not_wrap_and_save_entities_validates() {
        let mut region =
            CraftLimitedRegion::new([-1, 0], &world(), "plains".parse().unwrap()).unwrap();
        assert!(region.is_in_region([-32.0, -64.0, -16.0]));
        assert!(!region.is_in_region([16.0, 0.0, 0.0]));
        assert_eq!(
            region.set_block([0, 320, 0], BlockState::default()),
            Err(GenerationError::OutOfBounds)
        );
        region
            .spawn(GenerationEntity {
                id: 7,
                position: [0.0; 3],
                alive: true,
                generation: false,
                passengers: vec![],
            })
            .unwrap();
        region.entities_mut().unwrap()[0].position[1] = 320.0;
        assert_eq!(
            region.save_entities(),
            Err(GenerationError::EntityOutsideRegion)
        );
        region.entities_mut().unwrap()[0].position[1] = 0.0;
        assert!(region.save_entities().unwrap().1[0].generation);
    }
}
