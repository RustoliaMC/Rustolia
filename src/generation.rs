//! Join seeded density, aquifers, biome resolution and material rules with
//! section palettes, decoration, buried treasure and optional surface
//! structures. Old chunk borders can supply density and biome blending.
pub mod brute;
pub mod datapack;
pub use datapack::{CustomGenerator, DataPackWorldgen};
pub(crate) mod dimension;
mod flat;
use crate::assets_path::resolve;
pub(crate) use flat::{PROFILE_LIMIT, is_superflat};
pub(crate) mod locate;
mod place;
mod worldgen_bridge;
pub use worldgen_bridge::VanillaGameplayData;

use crate::chunk::{ChunkData, DATA_VERSION};
use crate::climate::{BiomePreset, Climate, OwnedClimateSampler, VANILLA_CLIMATE};
use crate::nbt::{NbtString, Tag};
use crate::region::ChunkPos;
use crate::registry::RegistrySnapshot;
use crate::terrain::structure::{
    AncientCityCatalog, BastionCatalog, Beardifier, CampCatalog, CityCatalog, FortressCatalog,
    FossilCatalog, GeneratedStructures, MansionCatalog, OutpostCatalog, RingSearch, RuinCatalog,
    StructureCatalog, StructurePlan, StructureProfile, StructureReplayCache, StructureSeeds,
    StructurePlacementEvents, StructureSpawnEvents, TemplateCatalog, TempleCatalog, TrailRuinsCatalog, TrialChamberCatalog,
    VANILLA_ANCIENT_CITIES, VANILLA_BASTIONS, VANILLA_CAMPS, VANILLA_CITIES, VANILLA_FORTRESSES,
    VANILLA_FOSSILS, VANILLA_MANSIONS, VANILLA_OUTPOSTS, VANILLA_RUINS, VANILLA_STRUCTURES,
    VANILLA_TEMPLATES, VANILLA_TEMPLES, VANILLA_TRAIL_RUINS, VANILLA_TRIAL_CHAMBERS,
    VANILLA_VILLAGES, VillageCatalog,
};
use crate::terrain::{BaseBlock, SurfaceSampler, Terrain, VANILLA_TERRAIN};
use crate::terrain::{
    CarvedVolume, DecoratedVolume, GeneratedNest, OreDecorator, TerrainDecorator, VANILLA_AQUATIC,
    VANILLA_CAVERNS, VANILLA_DECORATIONS, VANILLA_END_FEATURES, VANILLA_FROST,
    VANILLA_MONSTER_ROOMS, VANILLA_NETHER_FEATURES, VANILLA_NETHER_PATCHES, VANILLA_ORES,
    VANILLA_STALKS, VANILLA_VEGETATION, VANILLA_WOODLANDS,
};
use crate::worldgen_density::blending::{Blender, BlendingChunk, BlendingData, PackedBlendingData};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, OnceLock};

// Adjacent decoration windows share immutable inputs. The linked order uses
// chunk keys so promotion and eviction need only a fixed number of lookups.
type Cache = InputCache<CarvedVolume>;
type Input<T> = Arc<OnceLock<io::Result<Arc<T>>>>;

pub(crate) const SHARDS: usize = 16;

pub(crate) fn chunk_cache_shard(pos: ChunkPos) -> usize {
    let x = (pos.x as u32).wrapping_mul(3_418_731_287);
    let z = (pos.z as u32).wrapping_mul(1_328_979_875);
    (x ^ z) as usize & (SHARDS - 1)
}

pub(crate) struct InputCache<T> {
    shards: [Mutex<CacheState<T>>; SHARDS],
}

struct CacheState<T> {
    capacity: usize,
    entries: HashMap<ChunkPos, CacheEntry<T>>,
    building: HashMap<ChunkPos, Input<T>>,
    oldest: Option<ChunkPos>,
    newest: Option<ChunkPos>,
}

struct CacheEntry<T> {
    slot: Input<T>,
    older: Option<ChunkPos>,
    newer: Option<ChunkPos>,
}

impl<T> Default for InputCache<T> {
    fn default() -> Self {
        Self::with_capacity(1024)
    }
}

impl<T> InputCache<T> {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        assert!(capacity > 0);
        Self {
            shards: std::array::from_fn(|index: usize| {
                Mutex::new(CacheState {
                    capacity: (capacity / SHARDS + usize::from(index < capacity % SHARDS)).max(1),
                    entries: HashMap::new(),
                    building: HashMap::new(),
                    oldest: None,
                    newest: None,
                })
            }),
        }
    }

    // A biome probe can sample directly when the shard or input is busy.
    fn ready(&self, pos: ChunkPos) -> Option<Arc<T>> {
        let mut cache = self.shards[chunk_cache_shard(pos)].try_lock().ok()?;
        let value = Arc::clone(cache.entries.get(&pos)?.slot.get()?.as_ref().ok()?);
        cache.touch(pos);
        Some(value)
    }

    pub(crate) fn get_or_init(
        &self,
        pos: ChunkPos,
        init: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        let shard = &self.shards[chunk_cache_shard(pos)];
        let slot = {
            let mut cache = shard.lock().expect("generation cache");
            if let Some(entry) = cache.entries.get(&pos) {
                let result = Self::clone_result(entry.slot.get().expect("completed cache entry"));
                cache.touch(pos);
                return result;
            }
            // Only finished entries participate in eviction.
            Arc::clone(cache.building.entry(pos).or_default())
        };
        let result = slot.get_or_init(|| init().map(Arc::new));
        let mut cache = shard.lock().expect("generation cache");
        if cache
            .building
            .get(&pos)
            .is_some_and(|current| Arc::ptr_eq(current, &slot))
        {
            let finished = cache.building.remove(&pos).unwrap();
            cache.insert(pos, finished);
        }
        drop(cache);
        Self::clone_result(result)
    }

    pub(crate) fn get_or_insert(&self, pos: ChunkPos, init: impl FnOnce() -> T) -> Arc<T> {
        self.get_or_init(pos, || Ok(init()))
            .expect("infallible generation cache")
    }

    fn clone_result(result: &io::Result<Arc<T>>) -> io::Result<Arc<T>> {
        result
            .as_ref()
            .cloned()
            .map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }
}

impl<T> CacheState<T> {
    fn insert(&mut self, pos: ChunkPos, slot: Input<T>) {
        if self.entries.len() == self.capacity {
            let oldest = self.oldest.expect("full cache");
            self.unlink(oldest);
            self.entries.remove(&oldest);
        }
        self.entries.insert(
            pos,
            CacheEntry {
                slot,
                older: None,
                newer: None,
            },
        );
        self.append(pos);
    }

    fn touch(&mut self, pos: ChunkPos) {
        if self.newest != Some(pos) {
            self.unlink(pos);
            self.append(pos);
        }
    }

    fn unlink(&mut self, pos: ChunkPos) {
        let entry = &self.entries[&pos];
        let (older, newer) = (entry.older, entry.newer);
        if let Some(older) = older {
            self.entries.get_mut(&older).unwrap().newer = newer;
        } else {
            self.oldest = newer;
        }
        if let Some(newer) = newer {
            self.entries.get_mut(&newer).unwrap().older = older;
        } else {
            self.newest = older;
        }
    }

    fn append(&mut self, pos: ChunkPos) {
        let entry = self.entries.get_mut(&pos).unwrap();
        entry.older = self.newest;
        entry.newer = None;
        if let Some(newest) = self.newest {
            self.entries.get_mut(&newest).unwrap().newer = Some(pos);
        } else {
            self.oldest = Some(pos);
        }
        self.newest = Some(pos);
    }
}

pub(crate) const MARKER: &[u8] = b"Rustolia disposable terrain world v1\n";

/// Read the old-generation section range and optional border heights from Anvil.
pub fn extract_blending_data(chunk: &ChunkData) -> Option<PackedBlendingData> {
    packed_blending_data(&chunk.to_nbt())
}

pub(crate) fn packed_blending_data(nbt: &crate::nbt::Compound) -> Option<PackedBlendingData> {
    let Tag::Compound(data) = nbt.get("blending_data")? else {
        return None;
    };
    let (&Tag::Int(min_section), &Tag::Int(max_section)) =
        (data.get("min_section")?, data.get("max_section")?)
    else {
        return None;
    };
    if !(-128..max_section).contains(&min_section) || max_section > 128 {
        return None;
    }
    let heights = match data.get("heights") {
        Some(Tag::List(values)) if values.len() == 16 => {
            let mut heights = [0.; 16];
            for (height, tag) in heights.iter_mut().zip(values) {
                *height = match *tag {
                    Tag::Float(bits) => f32::from_bits(bits),
                    Tag::Double(bits) if bits == f64::MAX.to_bits() => f32::MAX,
                    Tag::Double(bits) => f64::from_bits(bits) as f32,
                    _ => return None,
                };
                if !height.is_finite() {
                    return None;
                }
            }
            Some(heights)
        }
        None => None,
        Some(_) => return None,
    };
    Some(PackedBlendingData {
        min_section,
        max_section,
        heights,
    })
}

/// Build a blender for a new chunk using a stable lookup of saved old chunks
/// and their extracted metadata. Border density and biomes come from the
/// saved sections, including when the optional heights have already been packed.
pub fn build_chunk_blender<'a>(
    center: ChunkPos,
    registry: &RegistrySnapshot,
    mut old_chunk: impl FnMut(ChunkPos) -> Option<(&'a ChunkData, PackedBlendingData)>,
) -> Option<Blender> {
    Generator::validate(center).ok()?;
    let mut neighbor = |[x, z]: [i32; 2]| {
        let pos = ChunkPos::new(x, z);
        if pos == center {
            return None;
        }
        let (chunk, packed) = old_chunk(pos)?;
        (chunk.pos() == pos
            && (-128..packed.max_section).contains(&packed.min_section)
            && packed.max_section <= 128)
            .then_some((chunk, packed))
    };
    let blender = Blender::around([center.x, center.z], |pos| {
        let (chunk, packed) = neighbor(pos)?;
        let mut data = BlendingData::unpack(packed);
        let sides =
            BlendingData::side_by_generation_age(pos, false, |side| neighbor(side).is_some());
        data.calculate_data(&OldChunk::new(chunk, registry), &sides);
        Some(Arc::new(data))
    });
    (!blender.is_empty()).then_some(blender)
}

struct OldChunk<'a> {
    chunk: &'a ChunkData,
    blocks: HashMap<i32, Vec<(String, bool)>>,
}

impl<'a> OldChunk<'a> {
    fn new(chunk: &'a ChunkData, registry: &RegistrySnapshot) -> Self {
        let blocks = chunk
            .sections()
            .iter()
            .filter_map(|section| {
                let palette = section
                    .block_palette()?
                    .iter()
                    .map(|state| {
                        let ground = registry
                            .chunk_metadata(state)
                            .is_some_and(|meta| meta.blocks_motion_no_leaves);
                        (state.name().to_string_lossy(), ground)
                    })
                    .collect();
                Some((i32::from(section.y()), palette))
            })
            .collect();
        Self { chunk, blocks }
    }

    fn block(&self, [x, y, z]: [i32; 3]) -> Option<&(String, bool)> {
        let section = y >> 4;
        let index = (((y & 15) * 16 + z) * 16 + x) as usize;
        let id = self.chunk.section(section)?.block_index(index)?;
        self.blocks.get(&section)?.get(id)
    }
}

impl BlendingChunk for OldChunk<'_> {
    fn world_surface(&self, _: i32, _: i32) -> Option<i32> {
        // Scan the saved blocks from the packed upper bound.
        None
    }

    fn block_id(&self, pos: [i32; 3]) -> &str {
        self.block(pos)
            .map_or("minecraft:air", |(name, _)| name.as_str())
    }

    fn is_ground(&self, pos: [i32; 3]) -> bool {
        self.block(pos).is_some_and(|(_, ground)| *ground)
    }

    fn noise_biome(&self, [x, y, z]: [i32; 3]) -> String {
        let pos = self.chunk.pos();
        self.chunk
            .biome(pos.x * 16 + x * 4, y * 4, pos.z * 16 + z * 4)
            .map_or_else(String::new, NbtString::to_string_lossy)
    }
}

/// Resolve a dedicated server's noise-based Overworld preset. Superflat
/// uses a fixed biome and explicit layers instead.
pub fn terrain_preset(level_type: &str) -> io::Result<BiomePreset> {
    match level_type {
        "minecraft:normal" | "normal" | "default" => Ok(BiomePreset::Overworld),
        "minecraft:amplified" | "amplified" => Ok(BiomePreset::Amplified),
        "minecraft:large_biomes" | "large_biomes" | "largebiomes" => Ok(BiomePreset::LargeBiomes),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported terrain level-type, expected normal, amplified or large_biomes",
        )),
    }
}

// The marker uses one canonical spelling per preset, independent of any
// aliases accepted in server.properties. Old Overworld saves are unchanged.
fn saved_preset(bytes: &[u8], requested: BiomePreset) -> io::Result<BiomePreset> {
    let saved = match bytes.split(|b| *b == b' ').next() {
        Some(b"overworld") => BiomePreset::Overworld,
        Some(b"amplified") => BiomePreset::Amplified,
        Some(b"large_biomes") => BiomePreset::LargeBiomes,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported preset in terrain.seed",
            ));
        }
    };
    if requested != BiomePreset::Overworld && requested != saved {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "level-type conflicts with terrain.seed",
        ));
    }
    Ok(saved)
}

/// Snapshot and Gradle source launcher for fresh terrain previews.
pub const LATEST_SNAPSHOT: &str = VANILLA_STRUCTURES;
pub const LATEST_SCRIPT: &str = "parity/terrain/structures.gradle";
pub const LATEST_TASK: &str = ":canvas-server:rustoliaStructureDump";

/// Additional generator inputs after the base registry. Each tuple contains
/// a local snapshot path, the source launcher and the matching Gradle task.
pub const LATEST_INPUTS: &[(&str, &str, &str)] = &[
    (
        VANILLA_CLIMATE,
        "parity/climate/dump.gradle",
        ":canvas-server:rustoliaClimateDump",
    ),
    (
        VANILLA_TERRAIN,
        "parity/terrain/dump.gradle",
        ":canvas-server:rustoliaTerrainDump",
    ),
    (
        VANILLA_CAVERNS,
        "parity/terrain/caverns.gradle",
        ":canvas-server:rustoliaCavernDump",
    ),
    (LATEST_SNAPSHOT, LATEST_SCRIPT, LATEST_TASK),
];

enum Decoration {
    None,
    Ores(OreDecorator),
    Features(TerrainDecorator),
    Structures(TerrainDecorator, Box<StructureCatalog>),
}

// Preview markers pin both the placement profile and the seed. New profiles
// can be added without changing the output of existing disposable worlds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Carved,
    Ores,
    Springs,
    Vegetation,
    Woodlands,
    Frost,
    Caverns,
    Treasure,
    SwampHuts,
    Temples,
    Templates,
    Ruins,
    Fossils,
    Aquatic,
    Stalks,
    NetherPatches,
    NetherFeatures,
    NetherTerrain,
    EndFeatures,
    EndCities,
    Fortresses,
    Bastions,
    MonsterRooms,
    Villages,
    TrialChambers,
    CavernsAndRooms,
    BiomeFeatures,
    SwampHutsAndRooms,
}

impl Stage {
    const LATEST: Self = Self::Treasure;
    const ROOM_STAGES: &[Self] = &[
        Self::MonsterRooms,
        Self::Villages,
        Self::TrialChambers,
        Self::CavernsAndRooms,
        Self::BiomeFeatures,
        Self::SwampHutsAndRooms,
    ];
    // Only stages that can persist a hut may consume its pending mob pair.
    const HUT_STAGES: &[Self] = &[
        Self::SwampHuts,
        Self::SwampHutsAndRooms,
        Self::Temples,
        Self::Templates,
        Self::Ruins,
        Self::Fossils,
        Self::Aquatic,
        Self::Stalks,
        Self::NetherPatches,
        Self::NetherFeatures,
        Self::EndFeatures,
        Self::EndCities,
        Self::Fortresses,
        Self::Bastions,
        Self::MonsterRooms,
        Self::Villages,
        Self::TrialChambers,
    ];

    fn includes_fossils(self) -> bool {
        matches!(
            self,
            Self::Fossils
                | Self::Aquatic
                | Self::Stalks
                | Self::NetherPatches
                | Self::NetherFeatures
                | Self::EndFeatures
                | Self::EndCities
                | Self::Fortresses
                | Self::Bastions
                | Self::MonsterRooms
                | Self::Villages
                | Self::TrialChambers
        )
    }

    fn name(self) -> &'static str {
        match self {
            Self::Carved => "carved",
            Self::Ores => "ores",
            Self::Springs => "springs",
            Self::Vegetation => "vegetation",
            Self::Woodlands => "woodlands",
            Self::Frost => "frost",
            Self::Caverns => "caverns",
            Self::Treasure => "treasure",
            Self::SwampHuts => "swamp_huts",
            Self::Temples => "temples",
            Self::Templates => "templates",
            Self::Ruins => "ruins",
            Self::Fossils => "fossils",
            Self::Aquatic => "aquatic",
            Self::Stalks => "stalks",
            Self::NetherPatches => "nether_patches",
            Self::NetherFeatures => "nether_features",
            Self::NetherTerrain => "nether_terrain",
            Self::EndFeatures => "end_features",
            Self::EndCities => "end_cities",
            Self::Fortresses => "fortresses",
            Self::Bastions => "bastions",
            Self::MonsterRooms => "monster_rooms",
            Self::Villages => "villages",
            Self::TrialChambers => "trial_chambers",
            Self::CavernsAndRooms => "caverns_and_rooms",
            Self::BiomeFeatures => "biome_features",
            Self::SwampHutsAndRooms => "swamp_huts_and_rooms",
        }
    }

    fn metadata(self, seed: i64) -> String {
        self.header("overworld", seed)
    }

    fn header(self, preset: &str, seed: i64) -> String {
        format!("{preset} {} v1 {DATA_VERSION} {seed}\n", self.name())
    }

    fn metadata_for(self, preset: BiomePreset, seed: i64) -> String {
        match preset {
            BiomePreset::Overworld => self.metadata(seed),
            BiomePreset::Amplified => self.header("amplified", seed),
            BiomePreset::LargeBiomes => self.header("large_biomes", seed),
            BiomePreset::Nether => self.header("nether", seed),
            BiomePreset::End => self.header("end", seed),
        }
    }

    fn resume(bytes: &[u8], seed: i64) -> io::Result<Self> {
        let preset = saved_preset(bytes, BiomePreset::Overworld)?;
        [
            Self::Carved,
            Self::Ores,
            Self::Springs,
            Self::Vegetation,
            Self::Woodlands,
            Self::Frost,
            Self::Caverns,
            Self::CavernsAndRooms,
            Self::BiomeFeatures,
            Self::Treasure,
        ]
        .into_iter()
        .chain(Self::HUT_STAGES.iter().copied())
        .find(|stage| stage.metadata_for(preset, seed).as_bytes() == bytes)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "terrain preview seed or generator version mismatch",
            )
        })
    }
}

pub(crate) fn overworld_has_huts(marker: &crate::nbt::NbtString) -> bool {
    *marker == "superflat"
        || Stage::HUT_STAGES
            .iter()
            .any(|stage| *marker == stage.name())
}

pub(crate) fn overworld_has_rooms(marker: &crate::nbt::NbtString) -> bool {
    Stage::ROOM_STAGES
        .iter()
        .any(|stage| *marker == stage.name())
}

/// Recover a saved terrain preview's seed before constructing its generator.
/// Require the same canonical profile and version as a locked preview resume.
pub fn preview_seed(bytes: &[u8]) -> io::Result<i64> {
    preview_seed_for(bytes, BiomePreset::Overworld)
}

/// A specific alternate preset must agree with the one used to generate
/// the save. The default launcher restores any supported Overworld variant.
pub fn preview_seed_for(bytes: &[u8], requested: BiomePreset) -> io::Result<i64> {
    let seed = std::str::from_utf8(bytes)
        .ok()
        .and_then(|line| line.strip_suffix('\n'))
        .and_then(|line| line.rsplit_once(' '))
        .and_then(|(_, seed)| seed.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid terrain.seed"))?;
    saved_preset(bytes, requested)?;
    if is_superflat(bytes) {
        flat::Settings::decode(bytes, seed)?;
        return Ok(seed);
    }
    Stage::resume(bytes, seed)?;
    Ok(seed)
}

fn structure_chunk_inside(border: crate::level::BorderState, pos: ChunkPos) -> bool {
    let [[left, right], [bottom, top]] = border.edges(30_000_000);
    let x = f64::from(pos.x) * 16.;
    let z = f64::from(pos.z) * 16.;
    x + 16. > left && x < right && z + 16. > bottom && z < top
}

pub struct Generator {
    registry: Arc<RegistrySnapshot>,
    sampler: SurfaceSampler,
    common_carvers: Option<u32>,
    climate: Arc<Climate>,
    climate_noise: OwnedClimateSampler,
    seed: i64,
    preset: BiomePreset,
    materials: [u32; 6],
    stage: Stage,
    decoration: Decoration,
    cache: Cache,
    last_single: Mutex<Option<(std::thread::ThreadId, ChunkPos)>>,
    quart_biomes: InputCache<Vec<[u32; 64]>>,
    beards: InputCache<Beardifier>,
    structure_replay: StructureReplayCache,
    structure_spawn_events: OnceLock<StructureSpawnEvents>,
    structure_placement_events: OnceLock<StructurePlacementEvents>,
    strongholds: OnceLock<Vec<ChunkPos>>,
    stronghold_searches: OnceLock<Vec<RingSearch>>,
    registries: Option<Arc<DataPackWorldgen>>,
    custom: Option<Arc<CustomGenerator>>,
    custom_staged: bool,
    flat: Option<flat::Flat>,
    requested_flat: Option<Box<serde_json::Map<String, serde_json::Value>>>,
}

impl Generator {
    pub(crate) fn set_flat_bedrock(&self, enabled: bool) {
        self.sampler.set_flat_bedrock(enabled);
        if let Some(custom) = &self.custom {
            custom.set_flat_bedrock(enabled);
        }
    }

    pub(crate) fn uses_saved_blending(&self) -> bool {
        self.flat.is_none()
            && self.custom_dimension().is_none()
            && self.dimension() == crate::level::BuiltinDimension::Overworld
            && self
                .custom
                .as_ref()
                .is_none_or(|custom| custom.uses_noise())
    }

    pub(crate) fn saved_blender<'a>(
        &self,
        pos: ChunkPos,
        lookup: impl FnMut(ChunkPos) -> Option<(&'a ChunkData, PackedBlendingData)>,
    ) -> Option<Blender> {
        build_chunk_blender(pos, &self.registry, lookup)
    }

    pub fn load(
        registry: Arc<RegistrySnapshot>,
        preset: BiomePreset,
        seed: i64,
    ) -> io::Result<Self> {
        let terrain = Terrain::load(resolve(VANILLA_TERRAIN))?;
        let climate = Climate::load(resolve(VANILLA_CLIMATE), &registry)?;
        use BaseBlock::*;
        let mut materials = [0; 6];
        for block in [Air, Stone, Netherrack, Water, Lava, EndStone] {
            materials[block as usize] =
                registry.default_block_state(block.name()).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "missing terrain material")
                })?;
        }
        let sampler = SurfaceSampler::new(terrain.sampler(preset, seed), &registry)?;
        let common_carvers = match preset {
            BiomePreset::End => None,
            BiomePreset::Nether => {
                sampler.common_carvers(climate.nether.points().iter().map(|p| p.biome))
            }
            _ => sampler.common_carvers(climate.overworld.points().iter().map(|p| p.biome)),
        };
        Ok(Self {
            registry,
            common_carvers,
            climate: Arc::new(climate),
            climate_noise: OwnedClimateSampler::new(preset, seed),
            seed,
            preset,
            materials,
            sampler,
            stage: Stage::Carved,
            decoration: Decoration::None,
            cache: Cache::default(),
            last_single: Mutex::default(),
            quart_biomes: InputCache::default(),
            beards: InputCache::default(),
            structure_replay: StructureReplayCache::default(),
            structure_spawn_events: OnceLock::new(),
            structure_placement_events: OnceLock::new(),
            strongholds: OnceLock::new(),
            stronghold_searches: OnceLock::new(),
            registries: None,
            custom: None,
            custom_staged: false,
            flat: None,
            requested_flat: None,
        })
    }

    fn with_stage(mut self, stage: Stage) -> io::Result<Self> {
        if self.custom.is_some() && !self.custom_staged {
            self.stage = stage;
            self.decoration = Decoration::None;
            return Ok(self);
        }
        let (registry, preset, seed) = (&self.registry, self.sampler.inner().preset(), self.seed);
        let features = || {
            if Stage::ROOM_STAGES.contains(&stage) {
                if self.flat.is_some() {
                    return TerrainDecorator::load_superflat(
                        resolve(VANILLA_MONSTER_ROOMS),
                        registry,
                        seed,
                    );
                }
                let mut rooms = TerrainDecorator::load_monster_rooms(
                    resolve(VANILLA_MONSTER_ROOMS),
                    registry,
                    preset,
                    seed,
                )?;
                if matches!(stage, Stage::CavernsAndRooms | Stage::SwampHutsAndRooms) {
                    rooms.retain_caverns_and_rooms();
                }
                Ok(rooms)
            } else if matches!(
                stage,
                Stage::EndFeatures | Stage::EndCities | Stage::Fortresses | Stage::Bastions
            ) {
                TerrainDecorator::load_end_features(
                    resolve(VANILLA_END_FEATURES),
                    registry,
                    preset,
                    seed,
                )
            } else if matches!(stage, Stage::NetherFeatures | Stage::NetherTerrain) {
                TerrainDecorator::load_nether_features(
                    resolve(VANILLA_NETHER_FEATURES),
                    registry,
                    preset,
                    seed,
                )
            } else if stage == Stage::NetherPatches {
                TerrainDecorator::load_nether_patches(
                    resolve(VANILLA_NETHER_PATCHES),
                    registry,
                    preset,
                    seed,
                )
            } else if stage == Stage::Stalks {
                TerrainDecorator::load_stalks(resolve(VANILLA_STALKS), registry, preset, seed)
            } else if stage == Stage::Aquatic {
                TerrainDecorator::load_aquatic(resolve(VANILLA_AQUATIC), registry, preset, seed)
            } else {
                TerrainDecorator::load_caverns(resolve(VANILLA_CAVERNS), registry, preset, seed)
            }
        };
        self.strongholds.take();
        self.stronghold_searches.take();
        self.decoration = match stage {
            Stage::Carved => Decoration::None,
            Stage::Ores => Decoration::Ores(OreDecorator::load(
                resolve(VANILLA_ORES),
                registry,
                preset,
                seed,
            )?),
            Stage::Springs => Decoration::Features(TerrainDecorator::load(
                resolve(VANILLA_DECORATIONS),
                registry,
                preset,
                seed,
            )?),
            Stage::Vegetation => Decoration::Features(TerrainDecorator::load_vegetation(
                resolve(VANILLA_VEGETATION),
                registry,
                preset,
                seed,
            )?),
            Stage::Caverns
            | Stage::CavernsAndRooms
            | Stage::BiomeFeatures
            | Stage::NetherTerrain => {
                let mut decorator = features()?;
                // Sculk veins and patches are biome features even when
                // generate-structures disables the city jigsaws.
                if matches!(stage, Stage::CavernsAndRooms | Stage::BiomeFeatures)
                    && !matches!(preset, BiomePreset::End | BiomePreset::Nether)
                {
                    AncientCityCatalog::load(resolve(VANILLA_ANCIENT_CITIES), registry)?
                        .install_sculk(&mut decorator, registry)?;
                }
                Decoration::Features(decorator)
            }
            Stage::EndFeatures if preset == BiomePreset::End => Decoration::Features(features()?),
            Stage::EndCities | Stage::Fortresses | Stage::Bastions | Stage::MonsterRooms
                if preset == BiomePreset::End =>
            {
                Decoration::Structures(
                    features()?,
                    Box::new(
                        StructureCatalog::load(resolve(VANILLA_STRUCTURES), registry)?
                            .with_end_cities(CityCatalog::load(resolve(VANILLA_CITIES), registry)?),
                    ),
                )
            }
            stage if stage.includes_fossils() && preset == BiomePreset::Nether => {
                let mut structures = StructureCatalog::load(resolve(VANILLA_STRUCTURES), registry)?
                    .with_fossils(FossilCatalog::load(resolve(VANILLA_FOSSILS), registry)?);
                if matches!(
                    stage,
                    Stage::Fortresses | Stage::Bastions | Stage::MonsterRooms
                ) {
                    structures = structures.with_fortresses(FortressCatalog::load(
                        resolve(VANILLA_FORTRESSES),
                        registry,
                    )?);
                }
                if matches!(stage, Stage::Bastions | Stage::MonsterRooms) {
                    structures = structures
                        .with_templates(TemplateCatalog::load(
                            resolve(VANILLA_TEMPLATES),
                            registry,
                        )?)
                        .with_bastions(BastionCatalog::load(resolve(VANILLA_BASTIONS), registry)?);
                }
                Decoration::Structures(features()?, Box::new(structures))
            }
            Stage::Temples
            | Stage::Templates
            | Stage::Ruins
            | Stage::Fossils
            | Stage::Aquatic
            | Stage::Stalks
            | Stage::NetherPatches
            | Stage::NetherFeatures
            | Stage::EndFeatures
            | Stage::EndCities
            | Stage::Fortresses
            | Stage::Bastions
            | Stage::MonsterRooms
            | Stage::Villages
            | Stage::TrialChambers => {
                let mut structures = StructureCatalog::load(resolve(VANILLA_STRUCTURES), registry)?
                    .with_temples(TempleCatalog::load(resolve(VANILLA_TEMPLES), registry)?);
                if stage != Stage::Temples {
                    structures = structures.with_templates(TemplateCatalog::load(
                        resolve(VANILLA_TEMPLATES),
                        registry,
                    )?);
                }
                if stage == Stage::Ruins || stage.includes_fossils() {
                    structures =
                        structures.with_ruins(RuinCatalog::load(resolve(VANILLA_RUINS), registry)?);
                }
                if stage == Stage::TrialChambers {
                    structures = structures.with_trial_chambers(TrialChamberCatalog::load(
                        resolve(VANILLA_TRIAL_CHAMBERS),
                        registry,
                    )?);
                }
                if matches!(stage, Stage::Villages | Stage::TrialChambers) {
                    structures = structures
                        .with_villages(VillageCatalog::load(resolve(VANILLA_VILLAGES), registry)?);
                }
                let mut decorator = features()?;
                if stage == Stage::TrialChambers {
                    let cities =
                        AncientCityCatalog::load(resolve(VANILLA_ANCIENT_CITIES), registry)?;
                    cities.install_sculk(&mut decorator, registry)?;
                    structures = structures
                        .with_outposts(OutpostCatalog::load(resolve(VANILLA_OUTPOSTS), registry)?)
                        .with_camps(CampCatalog::load(resolve(VANILLA_CAMPS), registry)?)
                        .with_ancient_cities(cities)
                        .with_trail_ruins(TrailRuinsCatalog::load(
                            resolve(VANILLA_TRAIL_RUINS),
                            registry,
                        )?)
                        .with_monuments(registry)?
                        .with_mineshafts(registry)?
                        .with_mansions(MansionCatalog::load(resolve(VANILLA_MANSIONS), registry)?);
                }
                Decoration::Structures(decorator, Box::new(structures))
            }
            Stage::Treasure | Stage::SwampHuts | Stage::SwampHutsAndRooms => {
                Decoration::Structures(
                    features()?,
                    Box::new(StructureCatalog::load(
                        resolve(VANILLA_STRUCTURES),
                        registry,
                    )?),
                )
            }
            Stage::Frost => Decoration::Features(TerrainDecorator::load_frost(
                resolve(VANILLA_FROST),
                registry,
                preset,
                seed,
            )?),
            Stage::Woodlands => Decoration::Features(TerrainDecorator::load_woodlands(
                resolve(VANILLA_WOODLANDS),
                registry,
                preset,
                seed,
            )?),
        };
        if let Some(pack) = &self.registries {
            if let Decoration::Structures(_, catalog) = &mut self.decoration {
                catalog.apply_structure_sets(&pack.structure_sets, registry)?;
            }
            if let Decoration::Features(decorator) | Decoration::Structures(decorator, _) =
                &mut self.decoration
            {
                pack.configure_decoration(registry, decorator);
            }
        }
        // Stages can change the structure catalog and the terrain it shapes.
        self.cache = Cache::default();
        self.quart_biomes = InputCache::default();
        self.beards = InputCache::default();
        self.structure_replay = StructureReplayCache::default();
        self.strongholds = OnceLock::new();
        self.stronghold_searches = OnceLock::new();
        self.stage = stage;
        Ok(self)
    }

    pub fn with_ores(self) -> io::Result<Self> {
        self.with_stage(Stage::Ores)
    }

    pub fn with_decorations(self) -> io::Result<Self> {
        self.with_stage(Stage::Springs)
    }

    pub fn with_vegetation(self) -> io::Result<Self> {
        self.with_stage(Stage::Vegetation)
    }

    pub fn with_woodlands(self) -> io::Result<Self> {
        self.with_stage(Stage::Woodlands)
    }

    pub fn with_frost(self) -> io::Result<Self> {
        self.with_stage(Stage::Frost)
    }

    pub fn with_caverns(self) -> io::Result<Self> {
        self.with_stage(Stage::Caverns)
    }

    /// Add biome-checked treasure starts, their pieces and deferred loot
    /// chests at the underground structures step of the caverns profile.
    pub fn with_treasure(self) -> io::Result<Self> {
        self.with_stage(Stage::Treasure)
    }

    /// Add swamp hut pieces and save the witch and cat requests with
    /// their source chunk for activation when it loads.
    pub fn with_swamp_huts(self) -> io::Result<Self> {
        self.with_stage(Stage::SwampHuts)
    }

    /// Include jungle temples and multi-chunk desert pyramids alongside
    /// the swamp hut profile. Container loot is still deferred.
    pub fn with_temples(self) -> io::Result<Self> {
        self.with_stage(Stage::Temples)
    }

    /// Include igloos and ocean and beached shipwrecks with the temple
    /// profile. Igloo inhabitants are saved as pending spawn requests.
    pub fn with_templates(self) -> io::Result<Self> {
        self.with_stage(Stage::Templates)
    }

    /// Include ocean ruin clusters with the optional template profile.
    /// Archaeology and chest loot are deferred, as are drowned spawns.
    pub fn with_ruins(self) -> io::Result<Self> {
        self.with_stage(Stage::Ruins)
    }

    /// Include Nether fossil terrain adjustment, bone templates and dried
    /// ghasts. Other dimensions retain the ocean ruin feature profile.
    pub fn with_fossils(self) -> io::Result<Self> {
        self.with_stage(Stage::Fossils)
    }

    /// Include kelp, seagrass, sea pickles and coral in the fossil profile.
    pub fn with_aquatic(self) -> io::Result<Self> {
        self.with_stage(Stage::Aquatic)
    }

    /// Include sugar cane, cactus, cactus flowers and bamboo with podzol.
    pub fn with_stalks(self) -> io::Result<Self> {
        self.with_stage(Stage::Stalks)
    }

    /// Add Nether replacement blobs, glowstone, forest plants and fire.
    pub fn with_nether_patches(self) -> io::Result<Self> {
        self.with_stage(Stage::NetherPatches)
    }

    /// Include the remaining Nether placements, including basalt formations,
    /// lava deltas, huge fungi and both vine patches.
    pub fn with_nether_features(self) -> io::Result<Self> {
        self.with_stage(Stage::NetherFeatures)
    }

    /// Add End islands, chorus, return gateways, the platform and seeded spikes.
    pub fn with_end_features(self) -> io::Result<Self> {
        self.with_stage(Stage::EndFeatures)
    }

    /// Include End city templates, chest data, shulkers and elytra frame requests.
    pub fn with_end_cities(self) -> io::Result<Self> {
        self.with_stage(Stage::EndCities)
    }

    /// Include Nether fortress pieces, supports, spawner data and loot tables.
    pub fn with_fortresses(self) -> io::Result<Self> {
        self.with_stage(Stage::Fortresses)
    }

    /// Include rigid bastion jigsaw layouts and the other Nether complexes.
    pub fn with_bastions(self) -> io::Result<Self> {
        self.with_stage(Stage::Bastions)
    }

    /// Add ordinary and deep Overworld dungeons with deferred loot and spawner data.
    pub fn with_monster_rooms(self) -> io::Result<Self> {
        self.with_stage(Stage::MonsterRooms)
    }

    /// Add the village pools, adaptation, deferred residents and loot used
    /// by fresh dedicated Overworlds with structure generation enabled.
    pub fn with_villages(self) -> io::Result<Self> {
        if matches!(self.preset, BiomePreset::Nether | BiomePreset::End) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "villages require an Overworld preset",
            ));
        }
        self.with_stage(Stage::Villages)
    }

    /// Include the underground jigsaw pools of the trial chambers.
    pub fn with_trial_chambers(self) -> io::Result<Self> {
        if matches!(self.preset, BiomePreset::Nether | BiomePreset::End) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "trial chambers require an Overworld preset",
            ));
        }
        self.with_stage(Stage::TrialChambers)
    }

    /// Select the current profile when creating a fresh terrain preview.
    pub fn with_latest(self) -> io::Result<Self> {
        self.with_stage(Stage::LATEST)
    }

    /// ChunkGenerator.applyBiomeDecoration still runs the complete list
    /// of placed biome features when structure starts have been disabled.
    pub(crate) fn fresh_preview(mut self, generate_structures: bool) -> io::Result<Self> {
        if let Some(input) = self.requested_flat.take() {
            return self.fresh_superflat(&input, generate_structures);
        }
        if generate_structures {
            self.with_trial_chambers()
        } else {
            self.with_stage(Stage::BiomeFeatures)
        }
    }

    pub(crate) fn resume_preview(mut self, bytes: &[u8]) -> io::Result<Self> {
        let preset = saved_preset(bytes, self.preset)?;
        let requested_flat = self.requested_flat.take().is_some();
        if is_superflat(bytes) {
            return self.resume_superflat(bytes);
        }
        if requested_flat {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "flat level-type conflicts with existing terrain",
            ));
        }
        let stage = Stage::resume(bytes, self.seed)?;
        if preset == self.preset || self.custom.is_some() {
            if self.preset != preset {
                self.climate_noise = OwnedClimateSampler::new(preset, self.seed);
                self.preset = preset;
            }
            self.with_stage(stage)
        } else {
            // The terrain launcher supplies no alternate preset. Rebuild all
            // preset-specific samplers before generating any more chunks.
            let mut generator = Self::load(self.registry, preset, self.seed)?;
            if let Some(pack) = self.registries {
                generator.bind_registries(&pack)?;
            }
            generator.with_stage(stage)
        }
    }

    pub(crate) fn preview_metadata(&self) -> String {
        if let Some(custom) = self.custom_dimension() {
            return format!("{}dimension {}\n", self.stage.metadata_for(self.preset, self.seed), custom.id);
        }
        if let Some(flat) = &self.flat {
            return flat.marker.clone();
        }
        self.stage.metadata_for(self.preset, self.seed)
    }

    /// Only the original Overworld preview predates the saved spawn record.
    pub(crate) fn allows_legacy_spawn(&self) -> bool {
        self.preset == BiomePreset::Overworld
            && !matches!(
                self.stage,
                Stage::CavernsAndRooms
                    | Stage::BiomeFeatures
                    | Stage::SwampHutsAndRooms
                    | Stage::Villages
                    | Stage::TrialChambers
            )
    }

    pub(crate) fn stage(&self) -> &'static str {
        if self.flat.is_some() {
            return "superflat";
        }
        self.stage.name()
    }

    pub fn dimension(&self) -> crate::level::BuiltinDimension {
        use crate::level::BuiltinDimension::*;
        match self.preset {
            BiomePreset::Overworld | BiomePreset::LargeBiomes | BiomePreset::Amplified => Overworld,
            BiomePreset::Nether => Nether,
            BiomePreset::End => End,
        }
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    fn structure_plan<'a>(&'a self, catalog: &'a StructureCatalog) -> StructurePlan<'a> {
        let mut plan = catalog.plan_with_sampler(
            self.biome_sampler(),
            self.sampler.inner().preset(),
            self.seed,
            StructureSeeds::default(),
        );
        plan.replay_cache = Some(&self.structure_replay);
        plan
    }

    fn decoration_plan(&self) -> Option<StructurePlan<'_>> {
        let Decoration::Structures(_, catalog) = &self.decoration else {
            return None;
        };
        let mut plan = self.structure_plan(catalog);
        plan.spawn_events = self.structure_spawn_events.get();
        plan.placement_events = self.structure_placement_events.get();
        plan.stronghold_searches = self
            .stronghold_searches
            .get_or_init(|| plan.stronghold_searches());
        plan.valid_strongholds = Some(&self.strongholds);
        Some(plan)
    }

    pub(crate) fn with_structure_spawn_events(&self, events: StructureSpawnEvents) {
        let _ = self.structure_spawn_events.set(events);
    }

    /// Supply native write hooks for the supported structure replay writers.
    pub fn with_structure_placement_events(&self, events: StructurePlacementEvents) {
        let _ = self.structure_placement_events.set(
            crate::terrain::structure::canonical_placement_events(events),
        );
    }

    /// NoiseBasedChunkGenerator.getOrigin runs independently of the switch
    /// that enables structures. Both use the same exported spawn targets.
    pub(crate) fn spawn_origin(&self) -> io::Result<ChunkPos> {
        if self.flat.is_some() || self.custom.is_some() {
            return Ok(ChunkPos::new(0, 0));
        }
        let fallback;
        let catalog = match &self.decoration {
            Decoration::Structures(_, structures) => structures.as_ref(),
            _ => {
                fallback = StructureCatalog::load(resolve(VANILLA_STRUCTURES), &self.registry)?;
                &fallback
            }
        };
        Ok(self.structure_plan(catalog).origin())
    }

    /// Stronghold starts in relocated ring order. The starting biome check
    /// is at ChunkPos.getWorldPosition(), independently of the ring search.
    pub fn ring_positions(&self) -> &[ChunkPos] {
        if self.dimension() != crate::level::BuiltinDimension::Overworld {
            return &[];
        }
        let Some(plan) = self.decoration_plan() else {
            return &[];
        };
        self.strongholds.get_or_init(|| plan.resolve_strongholds())
    }

    /// ChunkGenerator ranks the chunk centres but returns the placement's
    /// locate offset. The search radius only applies to random-spread sets.
    fn nearest_stronghold(
        &self,
        [x, y, z]: [i32; 3],
        border: crate::level::BorderState,
        saved: &mut impl FnMut(ChunkPos, &[&'static str]) -> io::Result<Option<Option<&'static str>>>,
        include: &mut impl FnMut(&'static str, ChunkPos, i32) -> bool,
    ) -> io::Result<Option<[i32; 3]>> {
        const ID: &str = "minecraft:stronghold";
        let Decoration::Structures(_, catalog) = &self.decoration else {
            return Ok(None);
        };
        let plan = self.structure_plan(catalog);
        let Some(set) = plan.set("minecraft:strongholds") else {
            return Ok(None);
        };
        let mut candidates: Vec<_> = self
            .ring_positions()
            .iter()
            .copied()
            .filter(|&pos| structure_chunk_inside(border, pos))
            .collect();
        candidates.sort_by_key(|pos| {
            i64::from(pos.x * 16 + 8 - x).pow(2)
                + i64::from(32 - y).pow(2)
                + i64::from(pos.z * 16 + 8 - z).pow(2)
        });
        for pos in candidates {
            let present = match saved(pos, &[ID])? {
                Some(start) => start.is_some(),
                None => !self.structure_replay.cancelled(pos, ID),
            };
            if present && include(ID, pos, 0) {
                return Ok(Some(set.locate_pos(pos)));
            }
        }
        Ok(None)
    }

    pub(crate) fn has_structures(&self) -> bool {
        matches!(self.decoration, Decoration::Structures(..))
    }

    pub(crate) fn locate_structure(
        &self,
        targets: &[&'static str],
        origin: [i32; 3],
        border: crate::level::BorderState,
        optimize: bool,
        radius: i32,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        self.locate_available(targets, origin, border, optimize, radius, |_, _, _| true)
    }

    pub(crate) fn locate_available(
        &self,
        targets: &[&'static str],
        origin: [i32; 3],
        border: crate::level::BorderState,
        optimize: bool,
        radius: i32,
        include: impl FnMut(&'static str, ChunkPos, i32) -> bool,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        self.locate_checked(
            targets,
            origin,
            border,
            optimize,
            radius,
            |_, _| Ok(None),
            include,
        )
    }

    pub(crate) fn locate_checked(
        &self,
        targets: &[&'static str],
        origin: [i32; 3],
        border: crate::level::BorderState,
        optimize: bool,
        radius: i32,
        mut saved: impl FnMut(ChunkPos, &[&'static str]) -> io::Result<Option<Option<&'static str>>>,
        mut include: impl FnMut(&'static str, ChunkPos, i32) -> bool,
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        const STRONGHOLD: &str = "minecraft:stronghold";
        let ring = if targets.contains(&STRONGHOLD) {
            self.nearest_stronghold(origin, border, &mut saved, &mut include)?
                .map(|pos| (STRONGHOLD, pos))
        } else {
            None
        };
        if targets == [STRONGHOLD] {
            return Ok(ring);
        }
        let Decoration::Structures(_, catalog) = &self.decoration else {
            return Ok(None);
        };
        let spread = self.structure_plan(catalog).locate_spread(
            self.sampler.inner(),
            targets,
            origin,
            Stage::HUT_STAGES.contains(&self.stage),
            (if optimize { radius } else { 0 })..=radius,
            |pos, names| {
                if structure_chunk_inside(border, pos) {
                    saved(pos, names)
                } else {
                    Ok(Some(None))
                }
            },
            |name, pos| !self.structure_replay.cancelled(pos, name),
            include,
        )?;
        // A listener can mix concentric rings with random-spread sets.
        // Java keeps the ring when both locate offsets are equally far.
        let distance = |pos: [i32; 3]| {
            pos.into_iter()
                .zip(origin)
                .map(|(p, o)| (f64::from(p) - f64::from(o)).powi(2))
                .sum::<f64>()
        };
        Ok(match (ring, spread) {
            (Some(a), Some(b)) if distance(a.1) <= distance(b.1) => Some(a),
            (ring, spread) => spread.or(ring),
        })
    }

    /// The intermediate volume before ore and surface rules are applied.
    pub fn generate_density(&self, pos: ChunkPos) -> io::Result<ChunkData> {
        if let Some(custom) = &self.custom
            && !self.custom_staged
        {
            return custom.generate_preview(pos, self.stage());
        }
        Self::validate(pos)?;
        if let Some(flat) = &self.flat {
            let volume = flat.carve();
            return ChunkData::from_noise(
                pos,
                -4,
                &volume.cells.states,
                &volume.cells.updates,
                &volume.biomes,
                &self.registry,
            )
            .map_err(io::Error::other);
        }
        let (min_y, _, biomes) = self.biomes(pos);
        let cells = self.sampler.inner().base_chunk(pos.x, pos.z);
        let states = cells
            .iter()
            .map(|cell| self.materials[cell.block as usize])
            .collect::<Vec<_>>();
        let updates = cells
            .iter()
            .map(|cell| cell.schedule_fluid_update)
            .collect::<Vec<_>>();
        ChunkData::from_noise(pos, min_y, &states, &updates, &biomes, &self.registry)
            .map_err(io::Error::other)
    }

    pub fn generate(&self, pos: ChunkPos) -> io::Result<ChunkData> {
        let workers = Self::terrain_workers();
        if !self.replays_decoration() || workers == 1 {
            return self.generate_on_worker(pos);
        }
        Self::validate(pos)?;
        let plan = self.decoration_plan();
        let nw = ChunkPos::new(pos.x - 2, pos.z - 2);
        let inputs: [_; 25] = std::array::from_fn(|index| {
            let input = ChunkPos::new(nw.x + (index % 5) as i32, nw.z + (index / 5) as i32);
            (input, self.cache.ready(input))
        });
        let decorate = || {
            self.generate_decorated(
                pos,
                |x, z| {
                    let (dx, dz) = (x - nw.x, z - nw.z);
                    if (0..5).contains(&dx)
                        && (0..5).contains(&dz)
                        && let Some(input) = &inputs[(dx + 5 * dz) as usize].1
                    {
                        return Ok(Arc::clone(input));
                    }
                    self.load_carved(x, z)
                },
                || self.carve(pos, None),
                plan.as_ref(),
            )
        };
        let mut work = inputs
            .iter()
            .filter_map(|(pos, input)| input.is_none().then_some(*pos))
            .collect::<Vec<_>>();
        work.extend(self.moving_halo(pos, workers));
        if work.len() <= 1 {
            return decorate();
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let jobs = (0..(workers - 1).min(work.len()))
                .map(|_| {
                    scope.spawn(|| {
                        while let Some(pos) =
                            work.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                        {
                            // The replay fetches required inputs itself, so an
                            // error in a speculative column cannot fail this chunk.
                            let _ = self.load_carved(pos.x, pos.z);
                        }
                    })
                })
                .collect::<Vec<_>>();
            let result = decorate();
            for job in jobs {
                job.join()
                    .map_err(|_| io::Error::other("terrain generation failed"))?;
            }
            result
        })
    }

    /// Follow consecutive cardinal requests on the same caller thread. The
    /// entering edges can carve while the current target decorates. Limit
    /// both the lookahead distance and the work given to the carving workers.
    fn moving_halo(&self, pos: ChunkPos, workers: usize) -> Vec<ChunkPos> {
        let thread = std::thread::current().id();
        let previous = self.last_single.lock().unwrap().replace((thread, pos));
        let Some((owner, previous)) = previous else {
            return Vec::new();
        };
        let (dx, dz) = (pos.x - previous.x, pos.z - previous.z);
        if owner != thread || dx.abs() + dz.abs() != 1 {
            return Vec::new();
        }
        let mut missing = Vec::new();
        let limit = 2 * (workers - 1);
        for distance in 1..=8 {
            let target = ChunkPos::new(pos.x + distance * dx, pos.z + distance * dz);
            if Self::validate(target).is_err() {
                break;
            }
            for offset in -2..=2 {
                let input = ChunkPos::new(
                    target.x + 2 * dx + offset * dz,
                    target.z + 2 * dz + offset * dx,
                );
                if self.cache.ready(input).is_none() {
                    missing.push(input);
                }
            }
            if missing.is_empty() || missing.len() >= limit {
                break;
            }
        }
        missing
    }

    // Live generation already admits a bounded set of workers. Each worker
    // reuses its replay pages as it moves through the assigned columns.
    pub(crate) fn generate_on_worker(&self, pos: ChunkPos) -> io::Result<ChunkData> {
        if let Some(custom) = &self.custom
            && !self.custom_staged
        {
            return custom.generate_preview(pos, self.stage());
        }
        Self::validate(pos)?;
        let plan = self.decoration_plan();
        self.generate_decorated(
            pos,
            |x, z| self.load_carved(x, z),
            || self.carve(pos, None),
            plan.as_ref(),
        )
    }

    fn terrain_workers() -> usize {
        std::thread::available_parallelism().map_or(1, |cpus| (cpus.get() / 2).clamp(1, 12))
    }

    /// Generate a new chunk using the saved borders collected for this position.
    pub fn generate_with_blending(
        &self,
        pos: ChunkPos,
        blender: Option<&Blender>,
    ) -> io::Result<ChunkData> {
        let Some(blender) = blender.filter(|b| !b.is_empty() && self.flat.is_none()) else {
            return self.generate(pos);
        };
        self.generate_blended_on_worker(pos, blender)
    }

    pub(crate) fn generate_blended_on_worker(
        &self,
        pos: ChunkPos,
        blender: &Blender,
    ) -> io::Result<ChunkData> {
        if let Some(custom) = &self.custom
            && !self.custom_staged
        {
            return custom.generate_preview_with_blending(pos, self.stage(), blender);
        }
        Self::validate(pos)?;
        let mut target = None;
        let plan = self.decoration_plan();
        self.generate_decorated(
            pos,
            |x, z| {
                if ChunkPos::new(x, z) != pos {
                    return self.load_carved(x, z);
                }
                if let Some(volume) = &target {
                    return Ok(Arc::clone(volume));
                }
                // Blended replay inputs are private to this generation call.
                let volume = Arc::new(self.carve(pos, Some(blender))?);
                target = Some(Arc::clone(&volume));
                Ok(volume)
            },
            || self.carve(pos, Some(blender)),
            plan.as_ref(),
        )
    }

    fn generate_decorated(
        &self,
        pos: ChunkPos,
        load: impl FnMut(i32, i32) -> io::Result<Arc<CarvedVolume>>,
        carve: impl FnOnce() -> io::Result<CarvedVolume>,
        plan: Option<&StructurePlan<'_>>,
    ) -> io::Result<ChunkData> {
        let decorate = |volume| {
            (
                DecoratedVolume {
                    volume,
                    fluid_ticks: Vec::new(),
                    gateways: Vec::new(),
                    room_entities: Vec::new(),
                    crystals: Vec::new(),
                    block_ticks: Vec::new(),
                    post_processing: Vec::new(),
                },
                Vec::new(),
            )
        };
        let mut generated = None;
        let (decorated, nests) = match &self.decoration {
            Decoration::Structures(features, _) => {
                let (volume, nests, pieces) = features.decorate_structure_target(
                    pos,
                    load,
                    plan.expect("structure decoration plan"),
                    self.sampler.inner(),
                    &self.registry,
                    self.structure_profile(),
                )?;
                generated = Some(pieces);
                (volume, nests)
            }
            Decoration::Features(features) if self.stage == Stage::BiomeFeatures => {
                features.decorate_biome_target(pos, load, &self.registry, self.sampler.inner())?
            }
            Decoration::Features(features) => {
                features.decorate_woodland_target(pos.x, pos.z, load)?
            }
            Decoration::Ores(ores) => decorate(ores.decorate_target(pos.x, pos.z, load)?),
            Decoration::None => decorate(carve()?),
        };
        self.finish_decoration(pos, decorated, nests, generated.as_ref())
    }

    /// Generate consecutive chunks in northwest-to-southeast row order.
    /// Each worker reuses scratch across adjacent targets.
    pub fn generate_rect(
        &self,
        nw: ChunkPos,
        width: usize,
        depth: usize,
    ) -> io::Result<Vec<ChunkData>> {
        if width == 0 || depth == 0 {
            return Ok(Vec::new());
        }
        let overflow = || io::Error::new(io::ErrorKind::InvalidInput, "chunk rectangle overflow");
        let last = |start: i32, length: usize| {
            i32::try_from(length - 1)
                .ok()
                .and_then(|delta| start.checked_add(delta))
                .ok_or_else(overflow)
        };
        let se = ChunkPos::new(last(nw.x, width)?, last(nw.z, depth)?);
        if self.custom.is_none() {
            Self::validate(nw)?;
            Self::validate(se)?;
        }
        let count = width.checked_mul(depth).ok_or_else(overflow)?;
        let mut chunks = Vec::new();
        chunks.try_reserve_exact(count).map_err(io::Error::other)?;

        if !self.replays_decoration() || count == 1 {
            for z in nw.z..=se.z {
                for x in nw.x..=se.x {
                    chunks.push(self.generate(ChunkPos::new(x, z))?);
                }
            }
            return Ok(chunks);
        }

        let mut tiles = Vec::with_capacity(depth * width.div_ceil(3));
        for z in nw.z..=se.z {
            for x in (nw.x..=se.x).step_by(3) {
                tiles.push((ChunkPos::new(x, z), [(se.x - x + 1).min(3) as usize, 1]));
            }
        }
        self.generate_tiles(&tiles, &mut chunks)?;
        Ok(chunks)
    }

    fn generate_tiles(
        &self,
        tiles: &[(ChunkPos, [usize; 2])],
        chunks: &mut Vec<ChunkData>,
    ) -> io::Result<()> {
        let plan = self.decoration_plan();
        for tiles in tiles.chunks(32) {
            let workers = Self::terrain_workers().min(tiles.len());
            if workers <= 1 {
                for &(nw, size) in tiles {
                    chunks.extend(self.generate_decoration_rect(nw, size, plan.as_ref())?);
                }
                continue;
            }
            self.preload_terrain(tiles.iter().copied(), workers)?;
            for result in Self::run_terrain_workers(workers, |worker| {
                let first = worker * tiles.len() / workers;
                let end = (worker + 1) * tiles.len() / workers;
                let mut chunks = Vec::new();
                for &(nw, size) in &tiles[first..end] {
                    chunks.extend(self.generate_decoration_rect(nw, size, plan.as_ref())?);
                }
                Ok(chunks)
            })? {
                chunks.extend(result);
            }
        }
        Ok(())
    }

    pub(crate) fn preload_live_terrain(
        &self,
        positions: &[ChunkPos],
        workers: usize,
    ) -> io::Result<()> {
        if workers <= 1 {
            return Ok(());
        }
        for &pos in positions {
            Self::validate(pos)?;
        }
        self.preload_terrain(positions.iter().map(|&pos| (pos, [1, 1])), workers)
    }

    fn preload_terrain(
        &self,
        tiles: impl IntoIterator<Item = (ChunkPos, [usize; 2])>,
        workers: usize,
    ) -> io::Result<()> {
        let mut inputs = std::collections::HashSet::new();
        for (nw, [width, depth]) in tiles {
            for z in nw.z - 2..nw.z + depth as i32 + 2 {
                for x in nw.x - 2..nw.x + width as i32 + 2 {
                    inputs.insert(ChunkPos::new(x, z));
                }
            }
        }
        // Dense batches can carve in parallel before replay workers begin
        // waiting on overlapping inputs. Sparse groups load on demand
        // within the same bounded cache.
        if inputs.len() <= 384 {
            let mut missing = inputs
                .into_iter()
                .filter(|&pos| self.cache.ready(pos).is_none())
                .collect::<Vec<_>>();
            missing.sort_unstable_by_key(|pos| (pos.z, pos.x));
            let next = std::sync::atomic::AtomicUsize::new(0);
            Self::run_terrain_workers(workers.min(missing.len()), |_| {
                while let Some(pos) =
                    missing.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    self.load_carved(pos.x, pos.z)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn run_terrain_workers<T: Send>(
        workers: usize,
        run: impl Fn(usize) -> io::Result<T> + Sync,
    ) -> io::Result<Vec<T>> {
        std::thread::scope(|scope| {
            let jobs = (0..workers)
                .map(|worker| {
                    let run = &run;
                    scope.spawn(move || run(worker))
                })
                .collect::<Vec<_>>();
            jobs.into_iter()
                .map(|job| {
                    job.join()
                        .map_err(|_| io::Error::other("terrain generation failed"))?
                })
                .collect()
        })
    }

    /// Generate a sparse set of chunks in caller order, including duplicates.
    /// Dense rectangles of up to 3×3 share terrain inputs and replay buffers.
    pub fn generate_batch(&self, positions: &[ChunkPos]) -> io::Result<Vec<(ChunkPos, ChunkData)>> {
        if positions.len() <= 1 || !self.replays_decoration() {
            return positions
                .iter()
                .map(|&pos| Ok((pos, self.generate(pos)?)))
                .collect();
        }

        let mut remaining = HashMap::<ChunkPos, Vec<usize>>::new();
        for (index, &pos) in positions.iter().enumerate() {
            Self::validate(pos)?;
            remaining.entry(pos).or_default().push(index);
        }
        let mut order: Vec<_> = remaining.keys().copied().collect();
        order.sort_unstable_by_key(|pos| (pos.z, pos.x));
        let mut unassigned: std::collections::HashSet<_> = order.iter().copied().collect();
        let mut tiles = Vec::new();
        for nw in order {
            if !unassigned.contains(&nw) {
                continue;
            }
            let mut size = [1, 1];
            for depth in 1..=3 {
                for width in 1..=3 {
                    if width * depth > size[0] * size[1]
                        && (0..depth).all(|z| {
                            (0..width).all(|x| {
                                unassigned
                                    .contains(&ChunkPos::new(nw.x + x as i32, nw.z + z as i32))
                            })
                        })
                    {
                        size = [width, depth];
                    }
                }
            }

            for z in 0..size[1] {
                for x in 0..size[0] {
                    unassigned.remove(&ChunkPos::new(nw.x + x as i32, nw.z + z as i32));
                }
            }
            tiles.push((nw, size));
        }

        let mut generated = Vec::with_capacity(remaining.len());
        self.generate_tiles(&tiles, &mut generated)?;
        let mut result: Vec<_> = positions.iter().map(|_| None).collect();
        for chunk in generated {
            let pos = chunk.pos();
            let indices = remaining.remove(&pos).expect("requested tile position");
            let (&last, duplicates) = indices.split_last().expect("requested tile indices");
            for &index in duplicates {
                result[index] = Some((pos, chunk.clone()));
            }
            result[last] = Some((pos, chunk));
        }
        Ok(result
            .into_iter()
            .map(|entry| entry.expect("generated batch position"))
            .collect())
    }

    pub(crate) fn replays_decoration(&self) -> bool {
        matches!(
            self.decoration,
            Decoration::Features(_) | Decoration::Structures(..)
        )
    }

    fn generate_decoration_rect(
        &self,
        nw: ChunkPos,
        size: [usize; 2],
        plan: Option<&StructurePlan<'_>>,
    ) -> io::Result<Vec<ChunkData>> {
        if size == [1, 1] {
            return Ok(vec![self.generate_decorated(
                nw,
                |x, z| self.load_carved(x, z),
                || self.carve(nw, None),
                plan,
            )?]);
        }
        let load = |x, z| self.load_carved(x, z);
        let targets = match &self.decoration {
            Decoration::Structures(features, _) => features
                .decorate_structure_rect(
                    nw,
                    size,
                    load,
                    plan.expect("structure decoration plan"),
                    self.sampler.inner(),
                    &self.registry,
                    self.structure_profile(),
                )?
                .into_iter()
                .map(|(volume, nests, structures)| (volume, nests, Some(structures)))
                .collect::<Vec<_>>(),
            Decoration::Features(features) => features
                .decorate_feature_rect(
                    nw,
                    size,
                    load,
                    (self.stage == Stage::BiomeFeatures)
                        .then_some((self.registry.as_ref(), self.sampler.inner())),
                )?
                .into_iter()
                .map(|(volume, nests)| (volume, nests, None))
                .collect(),
            _ => unreachable!("checked decoration stage"),
        };
        targets
            .into_iter()
            .enumerate()
            .map(|(index, (volume, nests, structures))| {
                let pos = ChunkPos::new(
                    nw.x + (index % size[0]) as i32,
                    nw.z + (index / size[0]) as i32,
                );
                self.finish_decoration(pos, volume, nests, structures.as_ref())
            })
            .collect()
    }

    fn finish_decoration(
        &self,
        pos: ChunkPos,
        mut decorated: DecoratedVolume,
        nests: Vec<GeneratedNest>,
        generated: Option<&GeneratedStructures>,
    ) -> io::Result<ChunkData> {
        if !matches!(self.stage, Stage::Carved)
            && let Some(pack) = &self.registries
        {
            pack.decorate_staged(self, pos, &mut decorated.volume, |name| match &self.decoration {
                Decoration::Features(decorator) | Decoration::Structures(decorator, _) => {
                    decorator.has_feature(name)
                }
                _ => false,
            })?;
        }
        ChunkData::from_decorated(
            pos,
            self.sampler.settings().min_y >> 4,
            &decorated,
            &nests,
            generated,
            &self.registry,
            self.stage(),
        )
        .map_err(io::Error::other)
    }

    fn structure_profile(&self) -> StructureProfile {
        if matches!(self.stage, Stage::Bastions | Stage::MonsterRooms)
            && self.preset == BiomePreset::Nether
        {
            StructureProfile::Bastions
        } else if self.stage == Stage::Fortresses && self.preset == BiomePreset::Nether {
            StructureProfile::Fortresses
        } else if matches!(
            self.stage,
            Stage::EndCities | Stage::Fortresses | Stage::Bastions | Stage::MonsterRooms
        ) && self.preset == BiomePreset::End
        {
            StructureProfile::EndCities
        } else if self.stage.includes_fossils() {
            StructureProfile::Fossils
        } else if self.stage == Stage::Ruins {
            StructureProfile::Ruins
        } else if self.stage == Stage::Templates {
            StructureProfile::Templates
        } else if self.stage == Stage::Temples {
            StructureProfile::Temples
        } else if matches!(self.stage, Stage::SwampHuts | Stage::SwampHutsAndRooms) {
            StructureProfile::SwampHuts
        } else {
            StructureProfile::Treasure
        }
    }

    /// Generate a chunk and overlay one block-only structure template.
    pub fn generate_with_block_template(
        &self,
        pos: ChunkPos,
        template: &crate::nbt::Compound,
        origin: [i32; 3],
        palette: usize,
    ) -> io::Result<ChunkData> {
        let mut chunk = self.generate(pos)?;
        chunk.place_block_template(&self.registry, template, origin, palette)?;
        Ok(chunk)
    }

    fn validate(pos: ChunkPos) -> io::Result<()> {
        if pos.x.unsigned_abs() > 1_875_002 || pos.z.unsigned_abs() > 1_875_002 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "chunk outside world bounds",
            ));
        }
        Ok(())
    }

    fn load_carved(&self, x: i32, z: i32) -> io::Result<Arc<CarvedVolume>> {
        let pos = ChunkPos::new(x, z);
        self.cache.get_or_init(pos, || self.carve(pos, None))
    }

    /// Reuse the saved target privately. A pristine cache entry for this
    /// position cannot stand in for its persisted biomes or terrain.
    pub(crate) fn resume_terrain(
        &self,
        chunk: &ChunkData,
        status: crate::chunk::ChunkStatus,
        blender: Option<&Blender>,
    ) -> io::Result<ChunkData> {
        use crate::chunk::ChunkStatus;
        use crate::chunk_wire::ChunkIds;
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
        let pos = chunk.pos();
        Self::validate(pos)?;
        let mut biomes = self.biomes(pos).2;
        if status >= ChunkStatus::Biomes {
            for (i, section) in biomes.iter_mut().enumerate() {
                let y = chunk.min_section_y() + i as i32;
                let Some(saved) = chunk.section(y).filter(|s| s.biome_palette().is_some()) else {
                    continue;
                };
                for (index, id) in section.iter_mut().enumerate() {
                    *id = saved.biome_at(index)
                        .and_then(|name| self.registry.id("minecraft:worldgen/biome", &name.to_string_lossy()))
                        .ok_or_else(|| invalid("unknown protochunk biome"))?;
                }
            }
        }
        let height = self.sampler.settings().height;
        let mut target = if status == ChunkStatus::Carvers {
            CarvedVolume {
                cells: crate::terrain::SurfaceChunk {
                    states: vec![self.materials[BaseBlock::Air as usize]; height * 256],
                    updates: vec![false; height * 256],
                },
                biomes,
            }
        } else {
            self.carve_biomes(pos, blender, (status >= ChunkStatus::Biomes).then_some(biomes))?
        };
        for section in chunk.sections() {
            let Some(palette) = section.block_palette() else { continue };
            // ChunkIds normally substitutes air for unknown names on the wire.
            // Refuse to persist a lossy conversion during generation.
            for block in palette {
                let id = self.registry.block_id(block)
                    .ok_or_else(|| invalid("unknown protochunk block"))?;
                if self.registry.block_state(id).is_none_or(|s| s.name != block.name().to_string_lossy()) {
                    return Err(invalid("unresolved protochunk block state"));
                }
            }
            let base = (i32::from(section.y()) - chunk.min_section_y()) as usize * 16;
            for index in 0..4096 {
                let id = section.block_at(index)
                    .and_then(|block| self.registry.block_id(block))
                    .ok_or_else(|| invalid("unknown protochunk block"))?;
                let y = base + (index >> 8);
                if self.registry.block_metadata(id).is_some_and(|m| m.is_air)
                    && (status < ChunkStatus::Carvers || y >= height)
                {
                    continue;
                }
                if y >= height {
                    return Err(invalid("protochunk exceeds terrain height"));
                }
                let slot = (index & 255) * height + y;
                target.cells.states[slot] = id;
                target.cells.updates[slot] = false;
            }
        }
        let target = Arc::new(target);
        let plan = self.decoration_plan();
        self.generate_decorated(
            pos,
            |x, z| {
                if ChunkPos::new(x, z) == pos {
                    Ok(target.clone())
                } else {
                    self.load_carved(x, z)
                }
            },
            || Ok((*target).clone()),
            plan.as_ref(),
        )
    }

    fn carve(&self, pos: ChunkPos, blender: Option<&Blender>) -> io::Result<CarvedVolume> {
        self.carve_biomes(pos, blender, None)
    }

    fn carve_biomes(
        &self,
        pos: ChunkPos,
        blender: Option<&Blender>,
        saved: Option<Vec<[u32; 64]>>,
    ) -> io::Result<CarvedVolume> {
        if let Some(flat) = &self.flat {
            let mut volume = flat.carve();
            if let Some(biomes) = saved {
                volume.biomes = biomes;
            }
            return Ok(volume);
        }
        let climate = self.biome_sampler();
        let sample = |x, z| {
            self.quart_biomes
                .get_or_insert(ChunkPos::new(x, z), || self.biomes(ChunkPos::new(x, z)).2)
        };
        let retained = saved.is_some();
        let mut biomes = saved.unwrap_or_else(|| sample(pos.x, pos.z).as_ref().clone());
        let beard = if matches!(self.stage, Stage::Villages | Stage::TrialChambers)
            && let Decoration::Structures(_, catalog) = &self.decoration
        {
            Some(self.beards.get_or_init(pos, || {
                let mut plan = self.structure_plan(catalog);
                plan.spawn_events = self.structure_spawn_events.get();
                plan.pool_beardifier(self.sampler.inner(), pos)
            })?)
        } else if self.stage.includes_fossils()
            && self.preset == BiomePreset::Nether
            && let Decoration::Structures(_, catalog) = &self.decoration
        {
            Some(self.beards.get_or_init(pos, || {
                let mut plan = self.structure_plan(catalog);
                plan.spawn_events = self.structure_spawn_events.get();
                plan.fossil_beardifier(self.sampler.inner(), pos)
            })?)
        } else {
            None
        };
        let cells = if let Some(blender) = blender {
            if !retained {
                blender.blend_quart_biomes(
                    [pos.x, pos.z],
                    self.dimension().min_section(),
                    &mut biomes,
                    &self.registry,
                );
            }
            let mut cells = self.sampler.shaped_chunk_with_blending(
                [pos.x, pos.z],
                &climate,
                &biomes,
                beard.as_deref().unwrap_or(&Beardifier::default()),
                Some((blender, &self.registry)),
            )?;
            self.sampler.carve_with_context(
                pos.x,
                pos.z,
                &climate,
                &mut cells,
                None,
                Some(blender),
            )?;
            cells
        } else {
            let mut cells = self.sampler.shaped_chunk_with_biomes(
                [pos.x, pos.z],
                &biomes,
                beard.as_deref().unwrap_or(&Beardifier::default()),
                None,
                sample,
                climate.end_ids().is_some(),
            )?;
            self.sampler.carve_with_context(
                pos.x,
                pos.z,
                &climate,
                &mut cells,
                self.common_carvers,
                None,
            )?;
            cells
        };
        Ok(CarvedVolume { cells, biomes })
    }

    pub(crate) fn source_biome(&self, pos: [i32; 3]) -> Option<&str> {
        if let Some(custom) = &self.custom {
            return Some(custom.biome(pos));
        }
        let id = if let Some(flat) = &self.flat {
            flat.biome
        } else {
            self.biome_sampler().resolver().biome_quart(pos.map(|coordinate| coordinate >> 2))
        };
        self.registry.name("minecraft:worldgen/biome", id)
    }

    pub(crate) fn source_biomes(&self) -> Vec<String> {
        if let Some(custom) = &self.custom {
            return custom.source_biomes();
        }
        let ids = if let Some(flat) = &self.flat {
            vec![flat.biome]
        } else {
            self.biome_sampler().possible_biomes()
        };
        ids.into_iter()
            .filter_map(|id| self.registry.name("minecraft:worldgen/biome", id).map(str::to_owned))
            .collect()
    }

    /// Resolve a block's source biome without loading or generating terrain.
    /// On a cache miss keep fill_chunk's sampling order, since the previous
    /// climate search result breaks ties between equally close biomes.
    pub(crate) fn generated_biome(&self, [x, y, z]: [i32; 3]) -> io::Result<&str> {
        if let Some(custom) = &self.custom {
            return Ok(custom.biome([x, y, z]));
        }
        let pos = worldgen_bridge::chunk_at([x, y, z]);
        let section = ((y >> 4) - (self.sampler.settings().min_y >> 4)) as usize;
        let cell = (((y & 12) << 2) | (z & 12) | ((x & 12) >> 2)) as usize;
        let sample = |palette: &[[u32; 64]]| palette.get(section).map(|row| row[cell]);
        let id = match self.cache.ready(pos) {
            Some(volume) => sample(&volume.biomes),
            None => sample(&self.biomes(pos).2),
        };
        id.and_then(|id| self.registry.name("minecraft:worldgen/biome", id))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing generated biome"))
    }

    fn biomes(&self, pos: ChunkPos) -> (i32, crate::climate::ClimateSampler<'_>, Vec<[u32; 64]>) {
        let dimension = self.dimension();
        let min_y = dimension.min_section();
        let count = usize::from(dimension.sections());
        let mut biomes = vec![[0u32; 64]; count];
        let climate = self.biome_sampler();
        climate
            .resolver()
            .fill_chunk(pos.x, pos.z, min_y, &mut biomes);
        (min_y, climate, biomes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_only_exact_seed_and_stage_markers() {
        for (stage, name) in [
            (Stage::Carved, "carved"),
            (Stage::Ores, "ores"),
            (Stage::Springs, "springs"),
            (Stage::Vegetation, "vegetation"),
            (Stage::Woodlands, "woodlands"),
            (Stage::Frost, "frost"),
            (Stage::Caverns, "caverns"),
            (Stage::Treasure, "treasure"),
            (Stage::SwampHuts, "swamp_huts"),
            (Stage::Temples, "temples"),
            (Stage::Templates, "templates"),
            (Stage::Ruins, "ruins"),
            (Stage::Fossils, "fossils"),
            (Stage::Aquatic, "aquatic"),
            (Stage::Stalks, "stalks"),
            (Stage::NetherPatches, "nether_patches"),
            (Stage::NetherFeatures, "nether_features"),
            (Stage::EndFeatures, "end_features"),
            (Stage::EndCities, "end_cities"),
            (Stage::Fortresses, "fortresses"),
            (Stage::Bastions, "bastions"),
            (Stage::MonsterRooms, "monster_rooms"),
            (Stage::CavernsAndRooms, "caverns_and_rooms"),
            (Stage::SwampHutsAndRooms, "swamp_huts_and_rooms"),
        ] {
            let spec = format!("overworld {name} v1 {DATA_VERSION} -42\n");
            assert_eq!(stage.metadata(-42), spec);
            assert_eq!(Stage::resume(spec.as_bytes(), -42).unwrap(), stage);
            assert!(Stage::resume(spec.as_bytes(), 42).is_err());
            for mismatch in [
                spec.replace("v1", "v0"),
                spec.replace("overworld", "nether"),
                spec.trim_end().to_owned(),
                format!("{spec}extra"),
            ] {
                assert!(Stage::resume(mismatch.as_bytes(), -42).is_err());
            }
        }
    }

    #[test]
    fn terrain_cache_evicts_only_the_oldest_input_in_its_shard() {
        let cache = InputCache::with_capacity(2 * SHARDS);
        let input = |x: i32| cache.get_or_init(ChunkPos::new(x, 0), || Ok(x)).unwrap();
        let first = input(0);
        input(SHARDS as i32);
        let other_shard = input(1);
        assert!(Arc::ptr_eq(&first, &input(0)));
        input(2 * SHARDS as i32);
        assert!(cache.ready(ChunkPos::new(SHARDS as i32, 0)).is_none());
        assert!(Arc::ptr_eq(&first, &input(0)));
        assert!(Arc::ptr_eq(&other_shard, &input(1)));
    }

    #[test]
    fn terrain_cache_deduplicates_in_flight_inputs_during_eviction() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let cache = InputCache::with_capacity(SHARDS);
        let pos = ChunkPos::new(0, 0);
        let (started_tx, started_rx) = mpsc::channel();
        let timeout = Duration::from_secs(5);
        std::thread::scope(|scope| {
            let cache = &cache;
            let (finish_tx, finish_rx) = mpsc::channel();
            let owner = scope.spawn(move || {
                cache
                    .get_or_init(pos, || {
                        started_tx.send(()).unwrap();
                        finish_rx.recv().unwrap();
                        Ok(42)
                    })
                    .unwrap()
            });
            started_rx.recv_timeout(timeout).unwrap();
            for x in 1..=4 {
                let collision = ChunkPos::new(x * SHARDS as i32, 0);
                cache.get_or_init(collision, || Ok(x)).unwrap();
            }
            let shard = &cache.shards[chunk_cache_shard(pos)];
            assert!(shard.lock().unwrap().building.contains_key(&pos));
            assert!(cache.ready(pos).is_none());

            const WAITERS: usize = 8;
            let waiters = (0..WAITERS)
                .map(|_| {
                    scope.spawn(move || {
                        cache
                            .get_or_init(pos, || panic!("duplicate input build"))
                            .unwrap()
                    })
                })
                .collect::<Vec<_>>();
            let deadline = Instant::now() + timeout;
            loop {
                let state = shard.lock().unwrap();
                // The shard and owner hold two references in addition to the waiters.
                if Arc::strong_count(&state.building[&pos]) == WAITERS + 2 {
                    break;
                }
                drop(state);
                assert!(
                    Instant::now() < deadline,
                    "callers did not join the input build"
                );
                std::thread::yield_now();
            }
            finish_tx.send(()).unwrap();
            let input = owner.join().unwrap();
            assert_eq!(*input, 42);
            for waiter in waiters {
                assert!(Arc::ptr_eq(&input, &waiter.join().unwrap()));
            }
            let shard = shard.lock().unwrap();
            assert!(shard.building.is_empty());
            assert_eq!(shard.entries.len(), 1);
        });
    }

    #[test]
    fn generation_inputs_are_shareable_across_workers() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<OwnedClimateSampler>();
        assert_send_sync::<crate::climate::ClimateSampler<'static>>();
        assert_send_sync::<Cache>();
        assert_send_sync::<InputCache<Beardifier>>();
    }

    #[test]
    fn terrain_cache_keeps_a_1024_chunk_working_set() {
        let cache = InputCache::default();
        let positions = (0..1024).map(|x| ChunkPos::new(x % 32, x / 32));
        for pos in positions.clone() {
            cache.get_or_init(pos, || Ok(pos)).unwrap();
        }
        for pos in positions {
            assert_eq!(cache.ready(pos).as_deref(), Some(&pos));
        }
        for shard in &cache.shards {
            assert_eq!(shard.lock().unwrap().entries.len(), 1024 / SHARDS);
        }
    }

    fn snapshot_generator(preset: BiomePreset, stage: Stage) -> Generator {
        let registry = RegistrySnapshot::load(resolve(crate::registry::VANILLA_SNAPSHOT)).unwrap();
        Generator::load(Arc::new(registry), preset, 0)
            .unwrap()
            .with_stage(stage)
            .unwrap()
    }

    #[test]
    fn cancelling_a_valid_structure_start_skips_placement_and_references() {
        let generator = snapshot_generator(BiomePreset::Overworld, Stage::Treasure);
        let plan = generator.decoration_plan().unwrap();
        let (source, start) = (-30..=30)
            .flat_map(|z| (-30..=30).map(move |x| ChunkPos::new(x, z)))
            .find_map(|source| {
                plan.buried_treasure_start(generator.sampler.inner(), source)
                    .unwrap()
                    .map(|start| (source, start))
            })
            .expect("valid buried treasure");
        let key = "minecraft:buried_treasure";
        let baseline = generator.generate_on_worker(source).unwrap();
        assert!(baseline.structure_start_boxes(key).is_some());
        assert_eq!(baseline.structure_references(key), &[source.packed()]);
        let spawned = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&spawned);
        generator.with_structure_spawn_events(Arc::new(move |event| {
            if event.structure == key && event.source == source {
                seen.lock().unwrap().push(event.bounds);
                return false;
            }
            true
        }));

        for _ in 0..2 {
            let cancelled = generator.generate_on_worker(source).unwrap();
            assert!(cancelled.structure_start_boxes(key).is_none());
            assert!(cancelled.structure_references(key).is_empty());
            assert!(cancelled.block_entities().unwrap().iter().all(|tag| {
                !matches!(tag, Tag::Compound(tag) if
                    tag.get("LootTable") == Some(&Tag::String("minecraft:chests/buried_treasure".into())))
            }));
        }
        let Tag::List(children) = start.to_nbt().remove("Children").unwrap() else {
            panic!()
        };
        let Tag::Compound(piece) = &children[0] else {
            panic!()
        };
        let Tag::IntArray(bounds) = piece.get("BB").unwrap() else {
            panic!()
        };
        assert_eq!(spawned.lock().unwrap().as_slice(), [bounds.as_slice()]);
    }

    fn chunk_bytes(chunk: ChunkData) -> Vec<u8> {
        crate::nbt::write_file(&chunk.into_nbt()).unwrap()
    }

    fn old_chunk(pos: ChunkPos, biome: &str, heights: Option<Vec<Tag>>) -> ChunkData {
        let chunk = ChunkData::new_flat(
            pos,
            0,
            4,
            &[(48, crate::chunk::BlockState::new("minecraft:stone"))],
            biome,
        )
        .unwrap();
        let mut data: crate::nbt::Compound =
            [("min_section", Tag::Int(0)), ("max_section", Tag::Int(4))]
                .into_iter()
                .collect();
        if let Some(heights) = heights {
            data.insert("heights", Tag::List(heights));
        }
        let mut nbt = chunk.into_nbt();
        nbt.insert("blending_data", Tag::Compound(data));
        ChunkData::from_nbt(nbt).unwrap()
    }

    #[test]
    fn extracts_anvil_blending_data_after_nbt_round_trip() {
        let mut expected = std::array::from_fn(|i| 47. + i as f32 * 0.25);
        expected[5] = f32::MAX;
        for heights in [
            expected.map(|h| Tag::Float(h.to_bits())),
            expected.map(|h| {
                let height = if h == f32::MAX {
                    f64::MAX
                } else {
                    f64::from(h)
                };
                Tag::Double(height.to_bits())
            }),
        ] {
            let chunk = old_chunk(
                ChunkPos::new(-1, 0),
                "minecraft:plains",
                Some(heights.to_vec()),
            );
            let bytes = chunk_bytes(chunk);
            let nbt = crate::nbt::read_file(&bytes, Default::default()).unwrap();
            let chunk = ChunkData::from_nbt(nbt).unwrap();
            assert_eq!(
                extract_blending_data(&chunk),
                Some(PackedBlendingData {
                    min_section: 0,
                    max_section: 4,
                    heights: Some(expected),
                })
            );
        }
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn fresh_chunk_generation_is_byte_identical_without_blending() {
        let generator = snapshot_generator(BiomePreset::Overworld, Stage::Carved);
        let pos = ChunkPos::new(0, 0);
        let chunk = generator.generate(pos).unwrap();
        assert!(extract_blending_data(&chunk).is_none());
        let blender = build_chunk_blender(pos, &generator.registry, |_| None);
        assert!(blender.is_none());
        assert_eq!(
            chunk_bytes(chunk),
            chunk_bytes(
                generator
                    .generate_with_blending(pos, blender.as_ref())
                    .unwrap()
            )
        );
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn old_neighbor_blends_density_and_biomes_at_the_seam() {
        let generator = snapshot_generator(BiomePreset::Overworld, Stage::Carved);
        let pos = ChunkPos::new(0, 0);
        let fresh = generator.generate(pos).unwrap();
        let fresh_biome = fresh.biome(0, 8, 4).unwrap();
        let biome = if *fresh_biome == "minecraft:mushroom_fields" {
            "minecraft:desert"
        } else {
            "minecraft:mushroom_fields"
        };
        let old = old_chunk(ChunkPos::new(-1, 0), biome, None);
        let packed = extract_blending_data(&old).unwrap();
        assert!(packed.heights.is_none());
        let blender = build_chunk_blender(pos, &generator.registry, |p| {
            (p == old.pos()).then(|| (&old, packed.clone()))
        })
        .unwrap();
        assert!(!blender.is_empty());
        let [edge, near, farther, distant] =
            [0, 4, 8, 12].map(|x| blender.blend_density([x, 8, 4], 1.));
        assert!(edge < near && near < farther && farther < distant);
        assert_eq!(distant, 1.);
        assert_eq!(blender.blend_biome([0, 2, 1]), Some(biome));
        assert_eq!(blender.blend_biome([32, 2, 1]), None);

        let blended = generator
            .generate_with_blending(pos, Some(&blender))
            .unwrap();
        assert!(*blended.biome(0, 8, 4).unwrap() == biome);
        assert_eq!(
            chunk_bytes(generator.generate(pos).unwrap()),
            chunk_bytes(fresh)
        );
    }

    fn assert_rect_parity(generator: &Generator, nw: ChunkPos, width: usize, depth: usize) {
        let tile = generator.generate_rect(nw, width, depth).unwrap();
        assert_eq!(tile.len(), width * depth);
        for (index, chunk) in tile.into_iter().enumerate() {
            let pos = ChunkPos::new(nw.x + (index % width) as i32, nw.z + (index / width) as i32);
            assert_eq!(chunk.pos(), pos);
            assert!(
                chunk_bytes(chunk) == chunk_bytes(generator.generate(pos).unwrap()),
                "serialized chunk differs at {pos:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn overworld_decoration_tile_matches_single_chunks() {
        let generator = snapshot_generator(BiomePreset::Overworld, Stage::TrialChambers);
        let Decoration::Structures(_, catalog) = &generator.decoration else {
            panic!("expected full structure decoration");
        };
        let plan = generator.structure_plan(catalog);
        let mut nearby =
            (-4..=4).flat_map(|z| (-4..=4).map(move |x| ChunkPos::new(x * 32, z * 32)));
        let start = nearby
            .find_map(|probe| {
                let source = plan.potential_chunk("minecraft:trial_chambers", probe)?;
                plan.trial_chamber_start(generator.sampler.inner(), source)
                    .unwrap()
                    .map(|_| source)
            })
            .expect("trial chamber in the test area");
        assert_rect_parity(&generator, ChunkPos::new(start.x - 1, start.z - 1), 4, 4);
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn nether_and_end_decoration_tiles_match_single_chunks() {
        for (preset, stage, nw) in [
            (
                BiomePreset::Nether,
                Stage::Bastions,
                ChunkPos::new(-433, -258),
            ),
            (BiomePreset::End, Stage::EndCities, ChunkPos::new(286, -258)),
        ] {
            assert_rect_parity(&snapshot_generator(preset, stage), nw, 4, 4);
        }
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn sparse_feature_batch_preserves_order_and_duplicates() {
        let generator = snapshot_generator(BiomePreset::Overworld, Stage::BiomeFeatures);
        let a = ChunkPos::new(-1, -1);
        let b = ChunkPos::new(0, -1);
        let c = ChunkPos::new(19, -9);
        let requested = [b, c, a, b];
        let batch = generator.generate_batch(&requested).unwrap();
        assert_eq!(batch.len(), requested.len());
        for ((pos, chunk), requested) in batch.into_iter().zip(requested) {
            assert_eq!(pos, requested);
            assert_eq!(chunk.pos(), pos);
            assert!(chunk_bytes(chunk) == chunk_bytes(generator.generate(pos).unwrap()));
        }
    }
}
