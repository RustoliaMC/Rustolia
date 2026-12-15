use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};

use super::{
    catalog::{
        Difficulty, GameMode, HeightMap, Material, MusicInstrument, Sound, TreeType, WorldType,
    },
    key::{InvalidKey, Keyed, NamespacedKey},
    location::{Location, WorldHandle},
    util::{BoundingBox, Vector, noise::JavaRandom},
};

pub trait BanEntry {
    type Target;

    fn target(&self) -> &Self::Target;
    fn created(&self) -> SystemTime;
    fn set_created(&mut self, created: SystemTime);
    fn source(&self) -> Option<&str>;
    fn set_source(&mut self, source: String);
    fn expiration(&self) -> Option<SystemTime>;
    fn set_expiration(&mut self, expiration: Option<SystemTime>);
    fn reason(&self) -> Option<&str>;
    fn set_reason(&mut self, reason: Option<String>);
    fn save(&mut self);
    fn remove(&mut self);
}

pub trait BanList {
    type Target;
    type Entry: BanEntry<Target = Self::Target>;

    fn entry(&self, target: &Self::Target) -> Option<&Self::Entry>;
    fn entries(&self) -> Vec<&Self::Entry>;
    fn add_ban(
        &mut self,
        target: Self::Target,
        reason: Option<String>,
        expires: Option<SystemTime>,
        source: Option<String>,
    ) -> &mut Self::Entry;
    fn pardon(&mut self, target: &Self::Target);

    fn is_banned(&self, target: &Self::Target, now: SystemTime) -> bool {
        self.entry(target)
            .is_some_and(|entry| entry.expiration().is_none_or(|expiry| now < expiry))
    }

    fn add_temporary_ban(
        &mut self,
        target: Self::Target,
        reason: Option<String>,
        duration: Duration,
        source: Option<String>,
    ) -> Option<&mut Self::Entry> {
        let expires = SystemTime::now().checked_add(duration)?;
        Some(self.add_ban(target, reason, Some(expires), source))
    }
}

pub trait BlockChangeDelegate {
    type BlockData;
    fn set_block_data(&mut self, position: [i32; 3], data: Self::BlockData) -> bool;
    fn block_data(&self, position: [i32; 3]) -> Self::BlockData;
    fn height(&self) -> i32;
    fn is_empty(&self, position: [i32; 3]) -> bool;
}

pub trait ChunkSnapshot: Send + Sync {
    type BlockData: PartialEq;
    type Biome: PartialEq;

    fn coordinates(&self) -> [i32; 2];
    fn world_name(&self) -> &str;
    fn world_key(&self) -> &NamespacedKey;
    fn block_type(&self, position: [i32; 3]) -> Material;
    fn block_data(&self, position: [i32; 3]) -> Self::BlockData;
    fn legacy_data(&self, position: [i32; 3]) -> i32;
    fn block_sky_light(&self, position: [i32; 3]) -> u8;
    fn block_emitted_light(&self, position: [i32; 3]) -> u8;
    fn highest_block_y(&self, x: i32, z: i32) -> i32;
    fn biome(&self, position: [i32; 3]) -> Self::Biome;
    fn raw_biome_temperature(&self, position: [i32; 3]) -> f64;
    fn capture_full_time(&self) -> i64;
    fn is_section_empty(&self, section_y: i32) -> bool;
    fn contains_block(&self, block: &Self::BlockData) -> bool;
    fn contains_biome(&self, biome: &Self::Biome) -> bool;
}

pub trait FeatureFlag: Keyed {}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FeatureFlagImpl(pub NamespacedKey);

impl Keyed for FeatureFlagImpl {
    fn key(&self) -> NamespacedKey {
        self.0.clone()
    }
}

impl FeatureFlag for FeatureFlagImpl {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExperimentalFeature {
    TradeRebalance,
    RedstoneExperiments,
    MinecartImprovements,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MinecraftExperimental(pub ExperimentalFeature);

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UndefinedNullability(pub String);

pub trait Nameable {
    fn custom_name(&self) -> Option<&str>;
    fn set_custom_name(&mut self, name: Option<String>);
}

pub trait Translatable {
    fn translation_key(&self) -> String;
}

impl Translatable for MusicInstrument {
    fn translation_key(&self) -> String {
        format!("instrument.minecraft.{}", self.key_value())
    }
}

pub trait MusicInstrumentData {
    fn instrument(&self) -> MusicInstrument;
    fn duration(&self) -> f32;
    fn range(&self) -> f32;
    fn description(&self) -> &str;
    fn sound(&self) -> Sound;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundGroup {
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: Sound,
    pub step_sound: Sound,
    pub place_sound: Sound,
    pub hit_sound: Sound,
    pub fall_sound: Sound,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MoonPhase {
    FullMoon,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
    NewMoon,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
}

pub type BlockStatePredicate<T> = dyn FnMut(&mut T) -> bool;

pub trait RegionAccessor {
    type Biome;
    type BlockData;
    type BlockState;
    type FluidData;
    type Entity;
    type EntityType;

    fn biome(&self, position: [i32; 3]) -> Self::Biome;
    fn computed_biome(&self, position: [i32; 3]) -> Self::Biome;
    fn set_biome(&mut self, position: [i32; 3], biome: Self::Biome);
    fn block_state(&self, position: [i32; 3]) -> Self::BlockState;
    fn fluid_data(&self, position: [i32; 3]) -> Self::FluidData;
    fn block_data(&self, position: [i32; 3]) -> Self::BlockData;
    fn block_type(&self, position: [i32; 3]) -> Material;
    fn set_block_data(&mut self, position: [i32; 3], data: Self::BlockData);
    fn set_block_type(&mut self, position: [i32; 3], material: Material);
    fn generate_tree(
        &mut self,
        location: &Location,
        random: &mut JavaRandom,
        kind: TreeType,
        transform: Option<&mut BlockStatePredicate<Self::BlockState>>,
    ) -> bool;
    fn spawn_entity(
        &mut self,
        location: &Location,
        kind: Self::EntityType,
        randomize: bool,
    ) -> Self::Entity;
    fn entities(&self) -> Vec<Self::Entity>;
    fn living_entities(&self) -> Vec<Self::Entity>;
    fn create_entity(&self, location: &Location, kind: Self::EntityType) -> Self::Entity;
    fn add_entity(&mut self, entity: Self::Entity) -> Self::Entity;
    fn highest_block_y(&self, x: i32, z: i32, height_map: HeightMap) -> i32;
    fn moon_phase(&self) -> MoonPhase;
    fn key(&self) -> &NamespacedKey;
    fn line_of_sight_exists(&self, from: &Location, to: &Location) -> bool;
    fn has_collisions_in(&self, bounds: BoundingBox) -> bool;
}

pub trait ServerTickManager {
    type Entity;

    fn is_running_normally(&self) -> bool;
    fn is_stepping(&self) -> bool;
    fn is_sprinting(&self) -> bool;
    fn is_frozen(&self) -> bool;
    fn tick_rate(&self) -> f32;
    fn set_tick_rate(&mut self, rate: f32);
    fn set_frozen(&mut self, frozen: bool);
    fn step_game_if_frozen(&mut self, ticks: i32) -> bool;
    fn stop_stepping(&mut self) -> bool;
    fn request_game_to_sprint(&mut self, ticks: i32) -> bool;
    fn stop_sprinting(&mut self) -> bool;
    fn is_entity_frozen(&self, entity: &Self::Entity) -> bool;
    fn frozen_ticks_to_run(&self) -> i32;
}

pub trait UnsafeValues {
    type LegacyMaterial;
    type BlockData;
    type ItemStack;
    type Entity;
    type Advancement;
    type PotionData;
    type ItemHover;

    fn to_legacy_material(&self, material: Material) -> Option<Material>;
    fn material_from_legacy(&self, material: Material) -> Option<Material>;
    fn legacy_material_data(
        &self,
        material: &Self::LegacyMaterial,
        item_priority: bool,
    ) -> Option<Material>;
    fn block_data_from_legacy(&self, material: Material, data: u8) -> Option<Self::BlockData>;
    fn material_by_version(&self, name: &str, data_version: i32) -> Option<Material>;
    fn data_version(&self) -> i32;
    fn modify_item_stack(
        &self,
        item: Self::ItemStack,
        components: &str,
    ) -> Result<Self::ItemStack, String>;
    fn load_advancement(
        &mut self,
        key: NamespacedKey,
        json: &str,
        persist: bool,
    ) -> Result<Self::Advancement, String>;
    fn load_advancements(
        &mut self,
        advancements: &BTreeMap<NamespacedKey, String>,
        persist: bool,
    ) -> Vec<Result<Self::Advancement, String>> {
        advancements
            .iter()
            .map(|(key, json)| self.load_advancement(key.clone(), json, persist))
            .collect()
    }
    fn check_supported(
        &self,
        description: &super::plugin::PluginDescriptionFile,
    ) -> Result<(), super::plugin::InvalidPluginException>;
    fn internal_potion_data(&self, key: &NamespacedKey) -> Option<Self::PotionData>;
    fn registry_element_name(&self, element: std::any::TypeId, value: &str) -> Option<String>;
    fn registry_get<T: Keyed + 'static>(
        &self,
        registry: &NamespacedKey,
        key: &NamespacedKey,
    ) -> Option<T>
    where
        Self: Sized;
    fn serialize_item_as_json(
        &self,
        item: &Self::ItemStack,
    ) -> Result<serde_json::Map<String, serde_json::Value>, String>;
    fn deserialize_item_from_json(
        &self,
        data: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Self::ItemStack, String>;
    fn deserialize_stack(
        &self,
        data: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Self::ItemStack, String>;
    fn deserialize_item_hover(&self, hover: &Self::ItemHover) -> Result<Self::ItemStack, String>;
    fn remove_advancement(&mut self, key: &NamespacedKey) -> bool;
    fn is_supported_api_version(&self, version: &str) -> bool;
    fn serialize_entity(&self, entity: &Self::Entity) -> Result<Vec<u8>, String>;
    fn deserialize_entity(
        &self,
        data: &[u8],
        world: &WorldHandle,
        preserve_uuid: bool,
        preserve_passengers: bool,
    ) -> Result<Self::Entity, String>;
    fn next_entity_id(&mut self, world: &WorldHandle) -> i32;
    fn main_level_name(&self) -> &str;
    fn protocol_version(&self) -> i32;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Utility;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Warning {
    pub value: bool,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WarningState {
    On,
    Off,
    #[default]
    Default,
}

impl WarningState {
    pub fn value(value: Option<&str>) -> Self {
        match value.map(str::to_ascii_lowercase).as_deref() {
            Some("off" | "false" | "f" | "no" | "n") => Self::Off,
            Some("on" | "true" | "t" | "yes" | "y") => Self::On,
            _ => Self::Default,
        }
    }

    pub fn print_for(self, warning: Option<&Warning>, always_print: bool) -> bool {
        always_print
            || match self {
                Self::On => true,
                Self::Off => false,
                Self::Default => warning.is_none_or(|warning| warning.value),
            }
    }
}

pub trait WorldBorder {
    fn world(&self) -> Option<&WorldHandle>;
    fn reset(&mut self);
    fn size(&self) -> f64;
    fn change_size(&mut self, size: f64, ticks: u32) -> Result<(), BorderError>;
    fn center(&self) -> Location;
    fn set_center(&mut self, x: f64, z: f64) -> Result<(), BorderError>;
    fn damage_buffer(&self) -> f64;
    fn set_damage_buffer(&mut self, blocks: f64);
    fn damage_amount(&self) -> f64;
    fn set_damage_amount(&mut self, damage: f64);
    fn warning_time_ticks(&self) -> u32;
    fn set_warning_time_ticks(&mut self, ticks: u32);
    fn warning_distance(&self) -> i32;
    fn set_warning_distance(&mut self, blocks: i32);
    fn max_size(&self) -> f64;
    fn max_center_coordinate(&self) -> f64;
    fn is_inside(&self, location: &Location) -> bool;

    fn set_size(&mut self, size: f64) -> Result<(), BorderError> {
        self.change_size(size, 0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BorderError {
    Size,
    Center,
    World,
    Duration,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Environment {
    #[default]
    Normal,
    Nether,
    TheEnd,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForcedSpawn {
    pub position: Vector,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldCreator {
    pub key: NamespacedKey,
    pub name: String,
    pub seed: i64,
    pub environment: Environment,
    pub world_type: WorldType,
    pub generator: Option<String>,
    pub biome_provider: Option<String>,
    pub generate_structures: bool,
    pub generator_settings: String,
    pub hardcore: bool,
    pub bonus_chest: bool,
    pub forced_spawn: Option<ForcedSpawn>,
    pub keep_spawn_loaded: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldCreatorError {
    InvalidKey(InvalidKey),
    IdentityMismatch,
}

impl WorldCreator {
    pub fn from_name(name: &str, main_level_name: &str) -> Result<Self, InvalidKey> {
        let value = if name == main_level_name {
            "overworld".to_owned()
        } else if name == format!("{main_level_name}_nether") {
            "the_nether".to_owned()
        } else if name == format!("{main_level_name}_the_end") {
            "the_end".to_owned()
        } else {
            name.to_lowercase().replace(' ', "_")
        };
        Ok(Self::build(name, NamespacedKey::minecraft(value)?))
    }

    pub fn of_key(key: NamespacedKey) -> Self {
        let name = if key.namespace() == NamespacedKey::MINECRAFT {
            key.value().to_owned()
        } else {
            format!("{}_{}", key.namespace(), key.value())
        };
        Self::build(name, key)
    }

    pub fn of_name_and_key(
        name: &str,
        key: NamespacedKey,
        main_level_name: &str,
    ) -> Result<Self, WorldCreatorError> {
        let creator =
            Self::from_name(name, main_level_name).map_err(WorldCreatorError::InvalidKey)?;
        if creator.key != key {
            return Err(WorldCreatorError::IdentityMismatch);
        }
        Ok(creator)
    }

    fn build(name: impl Into<String>, key: NamespacedKey) -> Self {
        Self {
            key,
            name: name.into(),
            seed: world_seed(),
            environment: Environment::Normal,
            world_type: WorldType::NORMAL,
            generator: None,
            biome_provider: None,
            generate_structures: true,
            generator_settings: String::new(),
            hardcore: false,
            bonus_chest: false,
            forced_spawn: None,
            keep_spawn_loaded: None,
        }
    }

    pub fn copy_options(&mut self, creator: &Self) -> &mut Self {
        self.seed = creator.seed;
        self.environment = creator.environment;
        self.generator.clone_from(&creator.generator);
        self.biome_provider.clone_from(&creator.biome_provider);
        self.world_type = creator.world_type;
        self.generate_structures = creator.generate_structures;
        self.generator_settings
            .clone_from(&creator.generator_settings);
        self.hardcore = creator.hardcore;
        self.bonus_chest = creator.bonus_chest;
        self
    }

    pub fn forced_spawn(mut self, position: Vector, yaw: f32, pitch: f32) -> Self {
        self.forced_spawn = Some(ForcedSpawn {
            position,
            yaw,
            pitch,
        });
        self
    }

    pub fn clear_forced_spawn(mut self) -> Self {
        self.forced_spawn = None;
        self
    }

    pub fn create_world(self, server: &dyn Server) -> Result<Arc<dyn World>, String> {
        server.create_world(self)
    }
}

pub trait Chunk: Send + Sync {
    fn world(&self) -> &WorldHandle;
    fn coordinates(&self) -> [i32; 2];
    fn is_loaded(&self) -> bool;
    fn is_generated(&self) -> bool;
    fn is_force_loaded(&self) -> bool;
    fn inhabited_time(&self) -> i64;

    fn chunk_key(&self) -> i64 {
        let [x, z] = self.coordinates();
        chunk_key(x, z)
    }
}

pub const fn chunk_key(x: i32, z: i32) -> i64 {
    ((z as i64) << 32) | (x as u32 as i64)
}

pub const fn chunk_coordinates(key: i64) -> [i32; 2] {
    [key as i32, (key >> 32) as i32]
}

pub trait World: Send + Sync {
    fn handle(&self) -> &WorldHandle;
    fn name(&self) -> &str;
    fn seed(&self) -> i64;
    fn environment(&self) -> Environment;
    fn difficulty(&self) -> Difficulty;
    fn time(&self) -> i64;
    fn full_time(&self) -> i64;
    fn spawn_location(&self) -> Location;
    fn min_height(&self) -> i32;
    fn max_height(&self) -> i32;
    fn chunk_at(&self, x: i32, z: i32) -> Option<Arc<dyn Chunk>>;
    fn is_chunk_loaded(&self, x: i32, z: i32) -> bool;
    fn is_chunk_generated(&self, x: i32, z: i32) -> bool;
}

pub trait Server: Send + Sync {
    fn name(&self) -> &str;
    fn version(&self) -> &str;
    fn bukkit_version(&self) -> &str;
    fn worlds(&self) -> Vec<Arc<dyn World>>;
    fn create_world(&self, creator: WorldCreator) -> Result<Arc<dyn World>, String>;
    fn unload_world(&self, id: u128, save: bool) -> bool;
    fn default_game_mode(&self) -> GameMode;
    fn properties(&self) -> BTreeMap<String, String>;

    fn world(&self, key: &NamespacedKey) -> Option<Arc<dyn World>> {
        self.worlds()
            .into_iter()
            .find(|world| &world.handle().key == key)
    }

    fn world_by_name(&self, name: &str) -> Option<Arc<dyn World>> {
        self.worlds()
            .into_iter()
            .find(|world| world.name().eq_ignore_ascii_case(name))
    }
}

pub struct Bukkit;

static SERVER: OnceLock<Arc<dyn Server>> = OnceLock::new();

impl Bukkit {
    pub fn set_server(server: Arc<dyn Server>) -> Result<(), Arc<dyn Server>> {
        SERVER.set(server)
    }
    pub fn server() -> Option<&'static dyn Server> {
        SERVER.get().map(Arc::as_ref)
    }
    pub fn world_by_name(name: &str) -> Option<Arc<dyn World>> {
        Self::server()?.world_by_name(name)
    }

    pub fn create_world(creator: WorldCreator) -> Result<Arc<dyn World>, String> {
        Self::server()
            .ok_or_else(|| "Bukkit server is unbound".to_owned())?
            .create_world(creator)
    }

    pub fn unload_world(id: u128, save: bool) -> bool {
        Self::server().is_some_and(|server| server.unload_world(id, save))
    }

    pub fn world(key: &NamespacedKey) -> Option<Arc<dyn World>> {
        Self::server()?.world(key)
    }
    pub fn worlds() -> Vec<Arc<dyn World>> {
        Self::server().map(Server::worlds).unwrap_or_default()
    }
}

fn world_seed() -> i64 {
    // RandomState seeds its hasher independently for each new builder.
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(SystemTime::now()) as i64
}
