//! Local multiplayer server for the pinned protocol. Status and game sessions
//! share one listener. Dedicated mode also loads the host's admission rules.
mod admission;
mod configure;
mod paper_events;
pub use admission::{
    Admission, AdmissionAccess, BanRecord, BanTarget, LoginDecision, LoginDenial, LoginDenialKind,
    LoginEvent, LoginEvents, LoginMessage, LoginProfileEvents, install_login_events,
    install_login_profile_events,
};
pub use configure::{ConfigureEvent, ConfigureEvents, InitialSpawnEvents};
pub use paper_events::{
    AgeLock, ConductEvents, DragonFireballHit, DragonFlame, DragonFlameEvents, DragonPhaseChange,
    FailMove, FailMoveDecision, FailMoveEvents, FailMoveReason, LootGenerate, LootGenerateEvents,
    PaperEvents, SheepWool, SlimeGoal, SlimeGoalDecision, SlimeGoalEvent, SlimeGoalEvents,
};
pub mod assets;
mod autosave;
use autosave::PearlSave;
mod checkpoint;
mod command_storage;
mod dedicated;
pub use dedicated::DedicatedWorld;
mod diagnostics;
mod dimensions;
pub use dimensions::{WorldUnloadAccess, WorldUnloadResult};
pub use events::{
    BlockFromToEvent, BlockFromToEvents, ChunkLifecycleEvent, ChunkLifecycleEvents, MobDamageEvent,
    MobDamageEvents, ServerListPingEvent, ServerListPingEvents,
};
pub use events::{
    ContainerAction, ContainerEvent, ContainerEvents, EnchantChange, PlayerChunkEvent, PlayerChunkEvents,
    WorldSaveEvents,
};
pub use events::{CopperSortEvent, CopperSortEvents};
pub use events::{CureEffectEvent, CureEffectEvents};
pub use events::{GolemEvent, GolemEvents, MobRegainEvent, MobRegainEvents};
pub use events::{ShearEntityEvent, ShearEntityEvents};
mod events;
pub use crate::hopper::InventoryMoveReply;
pub use crate::mobs::TargetReason;
pub use crate::thrown::{LaunchEdit, LaunchProperties};
pub use events::{
    AbsorbedBlocks, AirChangeEvents, BlockDamageAbortEvents, BlockDamageEvent, BlockDamageEvents,
    BlockLevelChange, BlockLevelEvents, EntityDamageItemEvents, EntityJumpEvents, EntityNotice,
    EntityNoticeEvents, FoodLevelChangeEvents,
    GameplayActor, ItemLifecycle, ItemLifecycleEvents, KnockbackCause, KnockbackEvent,
    KnockbackEvents, PlayerAction, PlayerActionEvents, PlayerNotice, PlayerNoticeEvents,
    ReloadCause, RemovalCause, ResourcesReloadedEvents, SpongeAbsorbEvents, ToggleSwimEvents,
};
pub use events::{AdvancementDecision, AdvancementEvents, StatisticEvents, statistic_event_needed};
pub use events::{AnvilDamageEvent, AnvilDamageEvents};
pub use events::{
    ArmorStandEvent, ArmorStandEvents, StandDeath, BellEvent, BellEvents, StandCause, StandTarget,
};
pub use events::{
    ArrowEvent, ArrowEvents, ArrowPickupEvent, ArrowPickupEvents, FireballPrimeEvents,
    SmallFireballEvent, SmallFireballEvents,
};
pub use events::{BatEvent, BatEvents};
pub use events::{BeaconAction, BeaconEvent, BeaconEvents};
pub use events::{
    BlockClick, BlockDestroyEvent, BlockDestroyEvents, BlockDestroyReply, BlockDropEvents,
    BlockDropReply, BlockEvent, BlockEvents, BlockExplodeEvent, BlockExplodeEvents,
    BlockInteractEvent, BlockInteractEvents, BlockMultiPlaceEvent, BlockMultiPlaceEvents,
    BlockPlacement, BlockUse, BoatPlaceEvent, BoatPlaceEvents, BottleImpact, BreakEvents,
    BreakRewards, BucketEvent, BucketEvents, BucketReply, CauldronEvent, CauldronEvents,
    CauldronSource, CloudApplyEvent, CloudApplyEvents, CloudApplyReply, CloudProposal, CloudTuning, ConversionEvent, PluginExplosionSource,
    ConversionEvents, ConversionReason, ConversionStage, CrystalHitEvent, CrystalHitEvents,
    CrystalPlaceEvent, CrystalPlaceEvents, DecayEvent, DecayEvents, DragonEggFormEvent,
    DragonEggFormEvents, EggHatchEvent, EggHatchEvents, EntityChangeBlockEvent,
    EntityChangeBlockEvents, EntityChangeSource, EntityExplodeEvent, EntityExplodeEvents,
    FireAction, FireEvent, FireEvents, FireReply, FormEvent, FormEvents, GatewayEvent,
    GatewayEvents, GrowthChange, GrowthEvent, GrowthEvents, HarvestEvent, HarvestEvents, HitMob,
    InventoryMoveEvent, InventoryMoveEvents, InventoryPickupEvent, InventoryPickupEvents,
    InventoryPrepareEvent, InventoryPrepareEvents, InventorySearchEvent, InventorySearchEvents,
    LecternEvent, LecternEvents, LecternInsertEvents, LoveEvent, LoveEvents, LoveReply,
    MapFilledEvents, MoveInventory, PortalCreateEvent, PortalCreateEvents, PortalCreateReason,
    PotionHit, PotionSplashEvent, PotionSplashEvents, PotionSplashReply, ProjectileHitEvents,
    RedstoneEvent, RedstoneEvents, RideAction, RideEvent, RideEvents, SignChangeEvent,
    SignChangeEvents, SlimeSpawnEvent, SlimeSpawnEvents, SlimeSpawnReason, SlimeSplitEvent,
    SlimeSplitEvents, TargetHitEvents, XpBottleEvents,
};
pub use events::{BoatBlast, BoatDamageEvent, BoatDamageEvents, BoatHazard, BoatInventory};
pub use events::{BreedEvent, BreedEvents, FertilizeEvent, FertilizeEvents};
pub use events::{CampfireEvent, CampfireEvents, CampfireReply};
pub use events::{CareerEvent, CareerEvents, VillagerItemEvent, VillagerItemEvents};
pub use events::{CompostEvent, CompostEvents};
pub use events::{CrafterEvent, CrafterEvents};
pub use events::{
    CreatureSpawnEvent, CreatureSpawnEvents, CreatureSpawnReason, MobResurrectEvent,
    MobResurrectEvents, SpellEvent, SpellEvents,
};
pub use events::{CreeperAction, CreeperEvent, CreeperEvents};
pub use events::{CreeperPrimeEvent, CreeperPrimeEvents};
pub use events::{CrystalPrimeEvent, CrystalPrimeEvents};
pub use events::{CushionEvent, CushionEvents};
pub use events::{DecorationEvent, DecorationEvents, DecorationTarget};
pub use events::{DispenseAction, DispenseEvent, DispenseEvents, DispenseReply};
pub use events::{
    EndermanAttackPlayerEvent, EndermanAttackPlayerEvents, EndermanEscapeEvent,
    EndermanEscapeEvents,
};
pub use events::{EnterHiveEvent, EnterHiveEvents};
pub use events::{EntityTeleportEvent, EntityTeleportEvents};
pub use events::{FangSpawnEvent, FangSpawnEvents};
pub use events::{FireworkEvent, FireworkEvents};
pub use events::{FishBucketEvent, FishBucketEvents, PufferStateEvent, PufferStateEvents};
pub use events::{FishingAction, FishingEvent, FishingEvents, FishingReply, FishingState};
pub use events::{FlowerPotEvent, FlowerPotEvents};
pub use events::{GameEvent, GameEvents, PlateEntity, PlateEvent, PlateEvents};
pub use events::{GeyserEvent, GeyserEvents};
pub use events::{GrindstoneEvent, GrindstoneEvents};
pub use events::{GroundDamageEvent, GroundDamageEvents};
pub use events::{HorseEvent, HorseEvents};
pub use events::{ItemFrameAction, ItemFrameEvent, ItemFrameEvents};
pub use events::{KnotEvent, KnotEvents, LeashEvent, LeashEvents, LeashKnot};
pub use events::{
    LightningAction, LightningEvent, LightningEvents, LightningSource, LightningVehicleAction,
};
pub use events::{MobDeathDecision, MobDeathEvent, MobDeathEvents, TargetEvent, TargetEvents};
pub use events::{
    MobPortalAction, MobPortalDecision, MobPortalEvent, MobPortalEvents, PortalActor,
};
pub use events::{NameEntityEvent, NameEntityEvents, NameEntityReply};
pub use events::{NoteEvent, NoteEvents};
pub use events::{PathfindEvent, PathfindEvents};
pub use events::{PhantomEvent, PhantomEvents};
pub use events::{PickEvent, PickEvents, PickTarget};
pub use events::{PigZombieAngerEvent, PigZombieAngerEvents};
pub use events::{PiglinBarterEvent, PiglinBarterEvents};
pub use events::{PistonBreakEvent, PistonBreakEvents, PistonEvent, PistonEvents};
pub use events::{RaidAction, RaidEvent, RaidEvents, RaidStatus};
pub use events::{SculkBloomEvent, SculkBloomEvents};
pub use events::{
    MobMoveEvents, PreSpawnerSpawnDecision, PreSpawnerSpawnEvent, PreSpawnerSpawnEvents,
    SpawnerSpawnEvent, SpawnerSpawnEvents,
};
pub use events::{ShearBlockEvent, ShearBlockEvents};
pub use events::{ShulkerDuplicateEvent, ShulkerDuplicateEvents, ShulkerSnapshot};
pub use events::{SkeletonTrapEvent, SkeletonTrapEvents};
pub use events::{StructuresLocateEvent, StructuresLocateEvents, StructuresLocateReply};
pub use events::{TntAction, TntCause, TntEvent, TntEvents, TntSource};
pub use events::{TradeEvent, TradeEvents, TradeReply};
pub use events::{TrialSpawnEvent, TrialSpawnEvents, VaultEvent, VaultEvents};
pub use events::{TurtleAction, TurtleEvent, TurtleEvents};
pub use events::{VehicleAction, VehicleEvent, VehicleEvents, VehicleSnapshot};
pub use events::{VillageDefenseEvent, VillageDefenseEvents};
pub use events::{WardenAngerEvent, WardenAngerEvents};
pub use events::{WindContact, WindLaunchEvent, WindLaunchEvents, WindPrimeEvent, WindPrimeEvents};
pub use events::{WitchAction, WitchEvent, WitchEvents};
pub use events::{WolfEvent, WolfEvents, WolfSitEvents};
mod game;
pub use game::{
    BedEnterResult, ChatEvents, CommandDamageActor, CommandDamageSource, ControlReply,
    CreeperSource, EffectCause, FireworkSource, GameModeCause, LifeChange, PlayerControl,
    PlayerControls, PlayerDeath, PlayerHands, PluginCommand, PluginCommands, RaidBar,
    RespawnSource, SpawnChangeCause, TeleportCause,
};
mod ids;
mod limits;
mod operators;
pub use operators::Operators;
pub(crate) use operators::parse_uuid;
mod roster;
pub use roster::{ClientFeedback, ConnectionInfo, ExperienceEdit, ViewerChange};
mod session_error;
mod time;
pub use time::boss;
pub use time::{
    ClockTimeSkipEvents, DifficultyEvents, GameRuleAccess, GameRuleEvents, WeatherCause,
    WeatherEvents,
};
mod transport;
mod world;
pub(crate) use world::ActivePackTable;
pub(crate) use world::can_summon;
/// Check a Bukkit permission on the logged-in player's current region owner.
/// None indicates lookup failure. This must not grant the no-match fallback.
pub type PlayerPermissions = Arc<dyn Fn(i32, &str) -> Option<bool> + Send + Sync>;
/// Resolve a distinct callback for each mounted level at startup.
pub type DimensionRuleEvents =
    Arc<dyn Fn(crate::level::BuiltinDimension) -> GameRuleEvents + Send + Sync>;
use roster::Roster;
pub use roster::{
    EnderSnapshot, PlayerControlState, PlayerDetails, PlayerEntities, PlayerEvent, PlayerEventKind,
    PlayerEvents, PlayerLocation, PlayerSnapshot, PluginVital,
};

use crate::paper_server_runtime::antixray::ChunkPacketBlockControllerAntiXray;
use crate::paper_server_runtime::connection as paper_connection;
use crate::properties::{GameMode, ServerProperties};
use crate::protocol::online::{AuthenticatedProfile as Profile, ForwardedSession, SessionVerifier};
use crate::protocol::proxy::ProxyForwarding;
use crate::protocol::{
    ConfigurationTasks, Connection, LoginSession, PreparedConfiguration, VERSION, invalid,
    put_string, put_varint, varint,
};
use crate::region::ChunkPos;
use crate::registry::RegistrySnapshot;
use crate::scheduler::{AffinityTuning, Executor, SchedulerPolicy};
use crate::status::{StatusResponse, StatusService};
use crate::tick::TickRate;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use world::World;
pub use world::border::{BorderEdit, BorderEvent, BorderEvents};
pub use world::{
    ArrowSource, FireballHit, PluginBlockError, PluginEntityView, RuntimeRecipeEdit, WorldAccess, import_player,
    migrate_ground,
};

pub const MAX_PLAYERS: usize = 4;
#[cfg(test)]
const CENTER: ChunkPos = ChunkPos::new(2, 2);
const SPAWN: [f64; 3] = [40.5, 64., 40.5];

/// A neighbor notification and its owner-local block snapshots.
pub struct BlockPhysicsUpdate {
    pub pos: [i32; 3],
    pub source: [i32; 3],
    pub state: u32,
    pub owner: Arc<crate::scheduler::TickWorld>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<crate::chunk::ChunkData>>,
}

pub type BlockPhysicsEvents = Arc<dyn Fn(BlockPhysicsUpdate) -> bool + Send + Sync>;

pub struct DragonFireballLaunch {
    pub dragon_id: i32,
    pub dragon_uuid: [u8; 16],
    pub dragon_pose: crate::auxiliary::EntityPose,
    pub dragon_health: f32,
    pub fireball_id: i32,
    pub fireball_uuid: [u8; 16],
    pub fireball_pose: crate::auxiliary::EntityPose,
    pub owner: Arc<crate::scheduler::TickWorld>,
    pub chunks: std::collections::HashMap<ChunkPos, Arc<crate::chunk::ChunkData>>,
}

pub type DragonFireballEvents = Arc<dyn Fn(DragonFireballLaunch) -> bool + Send + Sync>;

/// Login policy and gameplay settings for a listening server.
#[derive(Clone)]
pub struct PlaySettings {
    pub function_permission_level: u8,
    pub initial_datapacks: Option<(Vec<String>, Vec<String>)>,
    pub verifier: Option<Arc<dyn SessionVerifier + Send + Sync>>,
    pub profile_key_verifier: Option<Arc<dyn SessionVerifier + Send + Sync>>,
    pub effective_online_mode: bool,
    pub proxy_forwarding: ProxyForwarding,
    /// None preserves the no-config lab's unrestricted command set.
    pub operators: Option<Arc<Operators>>,
    pub threshold: i32,
    pub brand: String,
    pub display_world_load_screen_for_cross_region_transfers: bool,
    pub configuration_tasks: ConfigurationTasks,
    pub initial_spawn_events: Option<InitialSpawnEvents>,
    /// Optional server settings directory for embedded hosts with an
    /// isolated save. World patches and administrative files stay local.
    pub config_root: Option<std::path::PathBuf>,
    /// Common Paper configuration. Each mounted world resolves its own patch.
    pub paper: Option<Arc<crate::config::PaperConfig>>,
    pub purpur_containers: crate::config::PurpurContainers,
    pub disable_chest_cat_detection: bool,
    pub hopper_settings: crate::hopper::Settings,
    pub tnt_settings: crate::config::TntSettings,
    pub chests_can_open_with_full_block_above: bool,
    pub player_permissions: Option<PlayerPermissions>,
    pub filter_velocity_packet: bool,
    pub flush_location_while_knockback: bool,
    pub strip_lore_from_entity_items: bool,
    pub entity_broadcast_range_percentage: i32,
    pub alternative_keepalive: bool,
    pub alternative_player_list_tick: bool,
    pub player_info_send_interval: i32,
    pub disable_chat_reporting: bool,
    pub disable_chat_verification_order: bool,
    pub enforce_secure_profile: bool,
    /// Minutes of inactivity allowed by the server. Zero disables timeouts.
    pub max_world_size: i32,
    pub player_idle_timeout: i32,
    pub allow_flight: bool,
    pub moved_too_quickly_multiplier: f64,
    pub moved_wrongly_threshold: f64,
    pub optimize_suffocation: bool,
    pub combat: crate::config::Combat,
    pub ranged_attack_mob_uncertainty_base_value: i32,
    pub projectiles: crate::config::Projectiles,
    pub villagers: crate::config::Villagers,
    pub spawner: crate::config::Spawner,
    pub sleeping: crate::config::Sleeping,
    pub enchant_command: crate::config::EnchantCommand,
    pub farming: crate::config::Farming,
    pub cactus_check_survival_before_growth: bool,
    pub disable_grass_light_checks: bool,
    pub disable_criterion_trigger: bool,
    pub disable_snow_light_checks: bool,
    pub disable_locator_bar_in_all_worlds: bool,
    pub waypoint_update_scale: f64,
    pub region_bars: crate::config::RegionBars,
    pub optimize_treasure_map_locating: bool,
    pub fluid_post_processing_algorithm: crate::config::FluidPostProcessingMode,
    pub visuals: crate::config::Visuals,
    pub entity_collision_mode: crate::config::EntityCollisionMode,
    pub vanilla_fixes: crate::config::VanillaFixes,
    pub mc30391: bool,
    pub mc136249: bool,
    pub mc227337: bool,
    pub prevent_excessive_velocity_move_out_of_region: bool,
    pub mc245394: bool,
    pub rate: TickRate,
    pub scheduler_policy: SchedulerPolicy,
    pub affinity_tuning: AffinityTuning,
    pub guard_severity: crate::config::GuardSeverity,
    pub overloaded_log_millis: i64,
    pub blacklist_non_player_entities_from_entering_nether_portals: bool,
    pub blacklist_non_player_entities_from_entering_end_portals: bool,
    pub blacklist_non_player_entities_from_entering_gateway_portals: bool,
    pub log_ender_pearl_rewrite_actions: bool,
    /// Mirrors the pinned DEBUG_DEV_COMMANDS or IS_RUNNING_IN_IDE registration gate.
    pub dev_commands: bool,
    /// Enable Rustolia's runtime datapack management commands.
    pub datapack_management: bool,
    /// Run automatic load and tick tags for hosts opting out of Canvas function lifecycle parity.
    pub automatic_function_tags: bool,
    pub default_mode: GameMode,
    pub difficulty: crate::properties::Difficulty,
    pub force_mode: bool,
    /// Use a separate, seed-locked overworld preview directory.
    pub terrain_seed: Option<i64>,
    pub drop_settings: crate::drops::DropSettings,
    pub map_settings: crate::config::MapSettings,
    pub portal_settings: crate::config::PortalSettings,
    pub tracking: crate::config::TrackingRanges,
    pub chunk_delivery: crate::config::ChunkDelivery,
    pub statistics: Arc<crate::config::StatSettings>,
    pub thunder_chance: i32,
    pub skeleton_horse_chance: f64,
    pub baby_zombie_movement_modifier: f64,
    pub wandering_trader: crate::config::WanderingTrader,
    pub pillager_patrols: crate::config::PillagerPatrols,
    pub hanging_tick_frequency: u32,
    pub zombie_villager_infection_chance: Option<f64>,
    pub zombie_aggressive_towards_villager: bool,
    pub enable_zombie_pigmen_portal_spawns: bool,
    pub nerf_pigmen_from_nether_portals: bool,
    pub mob_spawn_range: i8,
    pub monster_spawn_max_light_level: Option<u8>,
    pub disable_creeper_lingering_effect: bool,
    pub zombies_target_turtle_eggs: bool,
    pub piglins_guard_chests: bool,
    pub parrots_are_unaffected_by_player_movement: bool,
    pub phantoms: crate::config::Phantoms,
    pub orb_settings: crate::experience::OrbSettings,
    pub loot: Option<Arc<crate::loot::LootTables>>,
    pub trading: Option<Arc<crate::trading::Trading>>,
    pub advancements: Option<Arc<crate::advancements::Advancements>>,
    pub recipes: Option<Arc<crate::crafting::RecipeBook>>,
    pub map_colors: Option<Arc<crate::maps::colors::Colors>>,
    pub consumables: Option<Arc<crate::consumption::Consumables>>,
    pub brewing: Option<Arc<crate::brewing::Brewing>>,
    pub furnaces: Option<Arc<crate::furnace::Furnaces>>,
    pub grindstones: Option<Arc<crate::grindstone::Grindstones>>,
    pub smithing: Option<Arc<crate::smithing::Smithing>>,
    pub stonecutters: Option<Arc<crate::stonecutter::Stonecutters>>,
    pub anvils: Option<Arc<crate::anvil::Anvils>>,
    pub enchanting: Option<Arc<crate::enchanting::Enchanting>>,
    pub full_chiseled_bookshelves: bool,
    pub chain_end_crystal_explosions: bool,
    pub disable_signals: bool,
    pub max_chained_neighbor_updates: i32,
    pub redstone_events: Option<RedstoneEvents>,
    pub block_physics_events: Option<BlockPhysicsEvents>,
    pub dragon_fireball_events: Option<DragonFireballEvents>,
    pub fluids: Option<Arc<crate::fluids::Fluids>>,
    pub targeting: Option<Arc<crate::targeting::Targeting>>,
    pub armor: Option<Arc<crate::armor::Armor>>,
    /// A false result vetoes the proposed change.
    pub block_events: Option<BlockEvents>,
    pub break_events: Option<BreakEvents>,
    pub block_drop_events: Option<BlockDropEvents>,
    pub block_multi_place_events: Option<BlockMultiPlaceEvents>,
    pub bucket_events: Option<BucketEvents>,
    pub beacon_events: Option<BeaconEvents>,
    pub anvil_damage_events: Option<AnvilDamageEvents>,
    pub grindstone_events: Option<GrindstoneEvents>,
    pub note_events: Option<NoteEvents>,
    pub target_events: Option<TargetEvents>,
    pub pathfind_events: Option<PathfindEvents>,
    pub crystal_prime_events: Option<CrystalPrimeEvents>,
    pub crafter_events: Option<CrafterEvents>,
    pub flower_pot_events: Option<FlowerPotEvents>,
    pub campfire_events: Option<CampfireEvents>,
    pub fish_bucket_events: Option<FishBucketEvents>,
    pub puffer_state_events: Option<PufferStateEvents>,
    pub sign_change_events: Option<SignChangeEvents>,
    pub portal_create_events: Option<PortalCreateEvents>,
    pub structures_locate_events: Option<StructuresLocateEvents>,
    pub dragon_egg_form_events: Option<DragonEggFormEvents>,
    pub conversion_events: Option<ConversionEvents>,
    pub slime_split_events: Option<SlimeSplitEvents>,
    pub slime_spawn_events: Option<SlimeSpawnEvents>,
    pub creeper_events: Option<CreeperEvents>,
    pub lectern_events: Option<LecternEvents>,
    pub lectern_insert_events: Option<LecternInsertEvents>,
    pub block_interact_events: Option<BlockInteractEvents>,
    pub pick_events: Option<PickEvents>,
    pub shear_block_events: Option<ShearBlockEvents>,
    pub egg_hatch_events: Option<EggHatchEvents>,
    /// Optional first callback for water bottles hitting a block. Its
    /// water decision is applied before the regular splash callback,
    /// whose potion decision then sees the changed terrain. Other impacts
    /// and hosts without this hook retain the combined callback.
    pub water_bottle_events: Option<PotionSplashEvents>,
    pub potion_splash_events: Option<PotionSplashEvents>,
    pub cloud_apply_events: Option<CloudApplyEvents>,
    pub xp_bottle_events: Option<XpBottleEvents>,
    pub fishing_events: Option<FishingEvents>,
    pub advancement_events: Option<AdvancementEvents>,
    pub statistic_events: Option<StatisticEvents>,
    pub horse_events: Option<HorseEvents>,
    pub leash_events: Option<LeashEvents>,
    pub knot_events: Option<KnotEvents>,
    pub block_from_to_events: Option<BlockFromToEvents>,
    pub food_level_change_events: Option<FoodLevelChangeEvents>,
    pub fluid_level_change_events: Option<BlockLevelEvents>,
    pub moisture_change_events: Option<BlockLevelEvents>,
    pub sponge_absorb_events: Option<SpongeAbsorbEvents>,
    pub block_damage_events: Option<BlockDamageEvents>,
    pub block_damage_abort_events: Option<BlockDamageAbortEvents>,
    pub item_lifecycle_events: Option<ItemLifecycleEvents>,
    pub player_action_events: Option<PlayerActionEvents>,
    pub player_notice_events: Option<PlayerNoticeEvents>,
    pub entity_notice_events: Option<EntityNoticeEvents>,
    pub air_change_events: Option<AirChangeEvents>,
    pub toggle_swim_events: Option<ToggleSwimEvents>,
    pub entity_jump_events: Option<EntityJumpEvents>,
    pub entity_damage_item_events: Option<EntityDamageItemEvents>,
    pub knockback_events: Option<KnockbackEvents>,
    pub resources_reloaded_events: Option<ResourcesReloadedEvents>,

    pub mob_damage_events: Option<MobDamageEvents>,
    pub server_list_ping_events: Option<ServerListPingEvents>,
    pub chunk_lifecycle_events: Option<ChunkLifecycleEvents>,
    pub player_chunk_events: Option<PlayerChunkEvents>,
    pub world_save_events: Option<WorldSaveEvents>,
    pub container_events: Option<ContainerEvents>,
    pub mob_death_events: Option<MobDeathEvents>,
    pub armor_stand_events: Option<ArmorStandEvents>,
    pub wolf_events: Option<WolfEvents>,
    pub wolf_sit_events: Option<WolfSitEvents>,
    pub piston_events: Option<PistonEvents>,
    pub piston_break_events: Option<PistonBreakEvents>,
    pub plate_events: Option<PlateEvents>,
    pub game_events: Option<GameEvents>,
    pub geyser_events: Option<GeyserEvents>,
    pub tnt_events: Option<TntEvents>,
    pub raid_events: Option<RaidEvents>,
    pub trial_spawn_events: Option<TrialSpawnEvents>,
    pub vault_events: Option<VaultEvents>,
    pub sculk_bloom_events: Option<SculkBloomEvents>,
    pub lightning_events: Option<LightningEvents>,
    pub skeleton_trap_events: Option<SkeletonTrapEvents>,
    pub ground_damage_events: Option<GroundDamageEvents>,
    pub gateway_events: Option<GatewayEvents>,
    pub projectile_hit_events: Option<ProjectileHitEvents>,
    pub firework_events: Option<FireworkEvents>,
    pub arrow_events: Option<ArrowEvents>,
    pub wind_launch_events: Option<WindLaunchEvents>,
    pub wind_prime_events: Option<WindPrimeEvents>,
    pub arrow_pickup_events: Option<ArrowPickupEvents>,
    pub small_fireball_events: Option<SmallFireballEvents>,
    pub fireball_prime_events: Option<FireballPrimeEvents>,
    pub bell_events: Option<BellEvents>,
    pub target_hit_events: Option<TargetHitEvents>,
    pub breed_events: Option<BreedEvents>,
    pub fertilize_events: Option<FertilizeEvents>,
    pub turtle_events: Option<TurtleEvents>,
    pub bat_events: Option<BatEvents>,
    pub piglin_barter_events: Option<PiglinBarterEvents>,
    pub phantom_events: Option<PhantomEvents>,
    pub career_events: Option<CareerEvents>,
    pub village_defense_events: Option<VillageDefenseEvents>,
    pub villager_item_events: Option<VillagerItemEvents>,
    pub trade_events: Option<crate::play::TradeEvents>,
    pub enter_hive_events: Option<EnterHiveEvents>,
    pub regain_events: Option<MobRegainEvents>,
    pub golem_events: Option<GolemEvents>,
    pub copper_sort_events: Option<CopperSortEvents>,
    pub shear_entity_events: Option<ShearEntityEvents>,
    pub cure_effect_events: Option<CureEffectEvents>,
    pub love_events: Option<LoveEvents>,
    pub ride_events: Option<RideEvents>,
    pub map_filled_events: Option<MapFilledEvents>,
    pub map_initialize: Option<crate::maps::InitializeMap>,
    pub map_render: Option<crate::maps::RenderMap>,
    pub cauldron_events: Option<CauldronEvents>,
    pub decay_events: Option<DecayEvents>,
    pub fire_events: Option<FireEvents>,
    pub form_events: Option<FormEvents>,
    pub block_destroy_events: Option<BlockDestroyEvents>,
    pub block_explode_events: Option<BlockExplodeEvents>,
    pub crystal_hit_events: Option<CrystalHitEvents>,
    pub crystal_place_events: Option<CrystalPlaceEvents>,
    pub boat_place_events: Option<BoatPlaceEvents>,
    pub item_frame_events: Option<ItemFrameEvents>,
    pub cushion_events: Option<CushionEvents>,
    pub name_entity_events: Option<NameEntityEvents>,
    pub decoration_events: Option<DecorationEvents>,
    pub boat_damage_events: Option<BoatDamageEvents>,
    pub vehicle_events: Option<VehicleEvents>,
    pub entity_explode_events: Option<EntityExplodeEvents>,
    pub entity_change_block_events: Option<EntityChangeBlockEvents>,
    pub creature_spawn_events: Option<CreatureSpawnEvents>,
    pub pre_spawner_spawn_events: Option<PreSpawnerSpawnEvents>,
    pub spawner_spawn_events: Option<SpawnerSpawnEvents>,
    pub mob_move_events: Option<MobMoveEvents>,
    pub mob_resurrect_events: Option<MobResurrectEvents>,
    pub mob_portal_events: Option<MobPortalEvents>,
    pub spell_events: Option<SpellEvents>,
    pub fang_spawn_events: Option<FangSpawnEvents>,
    pub compost_events: Option<CompostEvents>,
    pub enderman_attack_events: Option<EndermanAttackPlayerEvents>,
    pub pig_zombie_anger_events: Option<PigZombieAngerEvents>,
    pub warden_anger: Option<WardenAngerEvents>,
    pub witch_events: Option<WitchEvents>,
    pub enderman_escape_events: Option<EndermanEscapeEvents>,
    pub creeper_prime_events: Option<CreeperPrimeEvents>,
    pub entity_teleport_events: Option<EntityTeleportEvents>,
    pub shulker_duplicate_events: Option<ShulkerDuplicateEvents>,
    pub growth_events: Option<GrowthEvents>,
    pub harvest_events: Option<HarvestEvents>,
    pub dispense_events: Option<DispenseEvents>,
    pub inventory_move_events: Option<InventoryMoveEvents>,
    pub inventory_search_events: Option<InventorySearchEvents>,
    pub inventory_prepare_events: Option<InventoryPrepareEvents>,
    pub inventory_pickup_events: Option<InventoryPickupEvents>,
    /// Join and quit are delivered on the current player region.
    pub player_events: Option<PlayerEvents>,
    pub rust_plugins_enabled: bool,
    pub plugin_commands: Option<PluginCommands>,
    pub chat_events: Option<ChatEvents>,
    pub game_rule_events: Option<GameRuleEvents>,
    pub dimension_rule_events: Option<DimensionRuleEvents>,
    pub difficulty_events: Option<DifficultyEvents>,
    pub clock_time_skip_events: Option<ClockTimeSkipEvents>,
    pub weather_events: Option<WeatherEvents>,
    pub border_events: Option<BorderEvents>,
    pub controls: Option<PlayerControls>,
    pub configure_events: Option<ConfigureEvents>,
    pub paper_events: PaperEvents,
    /// Publish read-only inventory, vitals and experience snapshots.
    pub player_details: bool,
    pub chat_spam_threshold_seconds: i32,
    pub command_spam_threshold_seconds: i32,
    pub autosave_players: bool,
}
impl Default for PlaySettings {
    fn default() -> Self {
        Self {
            function_permission_level: 2,
            initial_datapacks: None,
            verifier: None,
            profile_key_verifier: None,
            effective_online_mode: false,
            proxy_forwarding: ProxyForwarding::None,
            operators: None,
            threshold: 256,
            brand: "Rustolia".into(),
            display_world_load_screen_for_cross_region_transfers: true,
            initial_spawn_events: None,
            configuration_tasks: ConfigurationTasks::default(),
            config_root: None,
            paper: None,
            purpur_containers: Default::default(),
            disable_chest_cat_detection: false,
            hopper_settings: Default::default(),
            tnt_settings: Default::default(),
            chests_can_open_with_full_block_above: false,
            player_permissions: None,
            filter_velocity_packet: false,
            flush_location_while_knockback: false,
            strip_lore_from_entity_items: false,
            entity_broadcast_range_percentage: 100,
            alternative_keepalive: false,
            alternative_player_list_tick: false,
            player_info_send_interval: 600,
            disable_chat_reporting: false,
            disable_chat_verification_order: false,
            enforce_secure_profile: true,
            max_world_size: 29_999_984,
            player_idle_timeout: 0,
            allow_flight: false,
            moved_too_quickly_multiplier: 10.,
            moved_wrongly_threshold: 0.0625,
            optimize_suffocation: false,
            combat: Default::default(),
            ranged_attack_mob_uncertainty_base_value: 14,
            projectiles: Default::default(),
            villagers: Default::default(),
            spawner: Default::default(),
            sleeping: Default::default(),
            enchant_command: Default::default(),
            farming: Default::default(),
            cactus_check_survival_before_growth: false,
            disable_grass_light_checks: false,
            disable_criterion_trigger: false,
            disable_snow_light_checks: false,
            disable_locator_bar_in_all_worlds: false,
            waypoint_update_scale: 4000.,
            region_bars: Default::default(),
            optimize_treasure_map_locating: false,
            fluid_post_processing_algorithm: crate::config::FluidPostProcessingMode::Vanilla,
            visuals: Default::default(),
            entity_collision_mode: crate::config::EntityCollisionMode::Vanilla,
            vanilla_fixes: Default::default(),
            mc30391: false,
            mc136249: false,
            mc227337: false,
            prevent_excessive_velocity_move_out_of_region: false,
            mc245394: false,
            rate: TickRate::default(),
            scheduler_policy: SchedulerPolicy::default(),
            affinity_tuning: AffinityTuning::default(),
            guard_severity: crate::config::GuardSeverity::Throw,
            overloaded_log_millis: crate::tick::DEFAULT_OVERLOADED_LOG_MILLIS,
            blacklist_non_player_entities_from_entering_nether_portals: false,
            blacklist_non_player_entities_from_entering_end_portals: false,
            blacklist_non_player_entities_from_entering_gateway_portals: false,
            log_ender_pearl_rewrite_actions: true,
            dev_commands: crate::commands::debug_commands(),
            datapack_management: std::env::var("RUSTOLIA_DATAPACK_MANAGEMENT")
                .is_ok_and(|value| value.eq_ignore_ascii_case("true")),
            automatic_function_tags: false,
            default_mode: GameMode::Creative,
            difficulty: crate::properties::Difficulty::Easy,
            force_mode: false,
            terrain_seed: None,
            loot: None,
            trading: None,
            advancements: None,
            recipes: None,
            map_colors: None,
            consumables: None,
            brewing: None,
            furnaces: None,
            grindstones: None,
            smithing: None,
            stonecutters: None,
            anvils: None,
            enchanting: None,
            full_chiseled_bookshelves: false,
            chain_end_crystal_explosions: false,
            disable_signals: false,
            max_chained_neighbor_updates: 1_000_000,
            redstone_events: None,
            block_physics_events: None,
            dragon_fireball_events: None,
            fluids: None,
            targeting: None,
            armor: None,
            drop_settings: Default::default(),
            map_settings: Default::default(),
            portal_settings: Default::default(),
            tracking: Default::default(),
            chunk_delivery: Default::default(),
            statistics: Default::default(),
            thunder_chance: 100_000,
            skeleton_horse_chance: 0.01,
            baby_zombie_movement_modifier: 0.5,
            wandering_trader: Default::default(),
            pillager_patrols: Default::default(),
            hanging_tick_frequency: 100,
            zombie_villager_infection_chance: None,
            zombie_aggressive_towards_villager: true,
            enable_zombie_pigmen_portal_spawns: true,
            nerf_pigmen_from_nether_portals: false,
            mob_spawn_range: 8,
            monster_spawn_max_light_level: None,
            disable_creeper_lingering_effect: false,
            zombies_target_turtle_eggs: true,
            piglins_guard_chests: true,
            parrots_are_unaffected_by_player_movement: false,
            phantoms: Default::default(),
            orb_settings: Default::default(),
            block_events: None,
            break_events: None,
            block_drop_events: None,
            block_multi_place_events: None,
            bucket_events: None,
            beacon_events: None,
            anvil_damage_events: None,
            grindstone_events: None,
            note_events: None,
            target_events: None,
            pathfind_events: None,
            crystal_prime_events: None,
            crafter_events: None,
            flower_pot_events: None,
            campfire_events: None,
            fish_bucket_events: None,
            puffer_state_events: None,
            sign_change_events: None,
            portal_create_events: None,
            structures_locate_events: None,
            dragon_egg_form_events: None,
            conversion_events: None,
            slime_split_events: None,
            slime_spawn_events: None,
            creeper_events: None,
            lectern_events: None,
            lectern_insert_events: None,
            block_interact_events: None,
            pick_events: None,
            shear_block_events: None,
            egg_hatch_events: None,
            water_bottle_events: None,
            potion_splash_events: None,
            cloud_apply_events: None,
            xp_bottle_events: None,
            fishing_events: None,
            advancement_events: None,
            statistic_events: None,
            horse_events: None,
            leash_events: None,
            knot_events: None,
            block_from_to_events: None,
            food_level_change_events: None,
            fluid_level_change_events: None,
            moisture_change_events: None,
            sponge_absorb_events: None,
            block_damage_events: None,
            block_damage_abort_events: None,
            item_lifecycle_events: None,
            player_action_events: None,
            player_notice_events: None,
            entity_notice_events: None,
            air_change_events: None,
            toggle_swim_events: None,
            entity_jump_events: None,
            entity_damage_item_events: None,
            knockback_events: None,
            resources_reloaded_events: None,

            mob_damage_events: None,
            server_list_ping_events: None,
            chunk_lifecycle_events: None,
            player_chunk_events: None,
            world_save_events: None,
            container_events: None,
            mob_death_events: None,
            armor_stand_events: None,
            wolf_events: None,
            wolf_sit_events: None,
            piston_events: None,
            piston_break_events: None,
            plate_events: None,
            game_events: None,
            geyser_events: None,
            tnt_events: None,
            raid_events: None,
            trial_spawn_events: None,
            vault_events: None,
            sculk_bloom_events: None,
            lightning_events: None,
            skeleton_trap_events: None,
            ground_damage_events: None,
            gateway_events: None,
            projectile_hit_events: None,
            firework_events: None,
            arrow_events: None,
            wind_launch_events: None,
            wind_prime_events: None,
            arrow_pickup_events: None,
            small_fireball_events: None,
            fireball_prime_events: None,
            bell_events: None,
            target_hit_events: None,
            breed_events: None,
            fertilize_events: None,
            turtle_events: None,
            bat_events: None,
            piglin_barter_events: None,
            phantom_events: None,
            career_events: None,
            village_defense_events: None,
            villager_item_events: None,
            trade_events: None,
            enter_hive_events: None,
            regain_events: None,
            golem_events: None,
            copper_sort_events: None,
            shear_entity_events: None,
            cure_effect_events: None,
            love_events: None,
            ride_events: None,
            map_filled_events: None,
            map_initialize: None,
            map_render: None,
            cauldron_events: None,
            decay_events: None,
            fire_events: None,
            form_events: None,
            block_destroy_events: None,
            block_explode_events: None,
            crystal_hit_events: None,
            crystal_place_events: None,
            boat_place_events: None,
            item_frame_events: None,
            cushion_events: None,
            name_entity_events: None,
            decoration_events: None,
            boat_damage_events: None,
            vehicle_events: None,
            entity_explode_events: None,
            entity_change_block_events: None,
            creature_spawn_events: None,
            pre_spawner_spawn_events: None,
            spawner_spawn_events: None,
            mob_move_events: None,
            mob_resurrect_events: None,
            mob_portal_events: None,
            spell_events: None,
            fang_spawn_events: None,
            compost_events: None,
            enderman_attack_events: None,
            pig_zombie_anger_events: None,
            warden_anger: None,
            witch_events: None,
            enderman_escape_events: None,
            creeper_prime_events: None,
            entity_teleport_events: None,
            shulker_duplicate_events: None,
            growth_events: None,
            harvest_events: None,
            dispense_events: None,
            inventory_move_events: None,
            inventory_search_events: None,
            inventory_prepare_events: None,
            inventory_pickup_events: None,
            player_events: None,
            rust_plugins_enabled: true,
            plugin_commands: None,
            chat_events: None,
            game_rule_events: None,
            dimension_rule_events: None,
            difficulty_events: None,
            clock_time_skip_events: None,
            weather_events: None,
            border_events: None,
            controls: None,
            configure_events: None,
            paper_events: PaperEvents::default(),
            player_details: false,
            chat_spam_threshold_seconds: 10,
            command_spam_threshold_seconds: 10,
            autosave_players: true,
        }
    }
}

fn movement_setting(root: &Path, key: &str) -> io::Result<Option<f64>> {
    let source = match std::fs::read_to_string(root.join("spigot.yml")) {
        Ok(source) => source,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let source = source.trim_start_matches('\u{feff}');
    if source
        .lines()
        .map(str::trim)
        .all(|line| line.is_empty() || line.starts_with('#'))
    {
        return Ok(None);
    }
    let options = serde_saphyr::options! {
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
        strict_booleans: true,
    };
    let yaml: serde_json::Value =
        serde_saphyr::from_str_with_options(source, options).map_err(io::Error::other)?;
    Ok(yaml["settings"][key].as_f64().filter(|n| n.is_finite()))
}

impl PlaySettings {
    fn anti_xray_for_world(
        &self,
        directory: &Path,
        dimension: crate::level::BuiltinDimension,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Arc<ChunkPacketBlockControllerAntiXray>>> {
        use crate::paper_config_runtime::configuration::{WORLD_CONFIG_FILE, WorldContext};
        let defaults;
        let paper = match self.paper.as_deref() {
            Some(paper) => paper,
            None if directory.join(WORLD_CONFIG_FILE).try_exists()? => {
                defaults = crate::config::PaperConfig::default();
                &defaults
            }
            None => return Ok(None),
        };
        let context = WorldContext {
            directory: directory.to_owned(),
            key: dimension
                .id()
                .parse()
                .expect("built-in dimension identifier"),
            spigot: Default::default(),
        };
        Ok(paper
            .anti_xray_for_world(&context)?
            .registry_controller(registry)?
            .map(Arc::new))
    }

    fn rule_events(&self, id: crate::level::BuiltinDimension) -> Option<GameRuleEvents> {
        self.dimension_rule_events
            .as_ref()
            .map(|factory| factory(id))
            .or_else(|| self.game_rule_events.clone())
    }

    fn secure_profile_enforcement(&self) -> impl Fn() -> bool + use<> {
        let authority = self
            .profile_key_verifier
            .as_ref()
            .filter(|_| self.enforce_secure_profile && self.effective_online_mode)
            .cloned();
        move || {
            authority
                .as_ref()
                .is_some_and(|verifier| verifier.can_validate_profile_keys())
        }
    }

    pub fn from_config(
        properties: &ServerProperties,
        config: &crate::config::CanvasConfig,
    ) -> io::Result<Self> {
        Self::from_config_at(properties, config, Path::new("."))
    }

    /// Resolve optional configuration files relative to the server settings.
    pub fn from_config_at(
        properties: &ServerProperties,
        config: &crate::config::CanvasConfig,
        root: &Path,
    ) -> io::Result<Self> {
        let proxy_forwarding = ProxyForwarding::load(root)?;
        let verifier: Arc<dyn SessionVerifier + Send + Sync> =
            Arc::new(crate::protocol::online::MinecraftSessionVerifier::new(
                properties.prevent_proxy_connections,
            ));
        let mut settings = Self {
            initial_spawn_events: None,
            configuration_tasks: ConfigurationTasks::load(properties, root)?,
            paper: Some(Arc::new(config.paper.clone())),
            operators: Some(Arc::new(Operators::empty(properties.op_permission_level))),
            threshold: properties.network_compression_threshold,
            purpur_containers: config.server.purpur_containers.clone(),
            player_permissions: None,
            default_mode: properties.game_mode,
            difficulty: properties.difficulty,
            force_mode: properties.force_gamemode,
            terrain_seed: None,
            loot: None,
            trading: None,
            advancements: None,
            recipes: None,
            map_colors: None,
            consumables: None,
            brewing: None,
            furnaces: None,
            grindstones: None,
            smithing: None,
            stonecutters: None,
            anvils: None,
            enchanting: None,
            fluids: None,
            targeting: None,
            armor: None,
            block_events: None,
            break_events: None,
            block_drop_events: None,
            block_multi_place_events: None,
            bucket_events: None,
            beacon_events: None,
            anvil_damage_events: None,
            grindstone_events: None,
            note_events: None,
            target_events: None,
            pathfind_events: None,
            crystal_prime_events: None,
            crafter_events: None,
            flower_pot_events: None,
            campfire_events: None,
            fish_bucket_events: None,
            puffer_state_events: None,
            sign_change_events: None,
            portal_create_events: None,
            structures_locate_events: None,
            dragon_egg_form_events: None,
            conversion_events: None,
            slime_split_events: None,
            slime_spawn_events: None,
            creeper_events: None,
            lectern_events: None,
            lectern_insert_events: None,
            block_interact_events: None,
            pick_events: None,
            shear_block_events: None,
            egg_hatch_events: None,
            water_bottle_events: None,
            potion_splash_events: None,
            cloud_apply_events: None,
            xp_bottle_events: None,
            fishing_events: None,
            advancement_events: None,
            statistic_events: None,
            horse_events: None,
            leash_events: None,
            knot_events: None,
            block_from_to_events: None,
            food_level_change_events: None,
            fluid_level_change_events: None,
            moisture_change_events: None,
            sponge_absorb_events: None,
            block_damage_events: None,
            block_damage_abort_events: None,
            item_lifecycle_events: None,
            player_action_events: None,
            player_notice_events: None,
            entity_notice_events: None,
            air_change_events: None,
            toggle_swim_events: None,
            entity_jump_events: None,
            entity_damage_item_events: None,
            knockback_events: None,
            resources_reloaded_events: None,

            mob_damage_events: None,
            server_list_ping_events: None,
            chunk_lifecycle_events: None,
            player_chunk_events: None,
            world_save_events: None,
            container_events: None,
            mob_death_events: None,
            armor_stand_events: None,
            wolf_events: None,
            wolf_sit_events: None,
            piston_events: None,
            piston_break_events: None,
            plate_events: None,
            game_events: None,
            geyser_events: None,
            tnt_events: None,
            raid_events: None,
            trial_spawn_events: None,
            vault_events: None,
            sculk_bloom_events: None,
            lightning_events: None,
            skeleton_trap_events: None,
            ground_damage_events: None,
            gateway_events: None,
            projectile_hit_events: None,
            firework_events: None,
            arrow_events: None,
            wind_launch_events: None,
            wind_prime_events: None,
            arrow_pickup_events: None,
            small_fireball_events: None,
            fireball_prime_events: None,
            bell_events: None,
            target_hit_events: None,
            breed_events: None,
            fertilize_events: None,
            turtle_events: None,
            bat_events: None,
            piglin_barter_events: None,
            phantom_events: None,
            career_events: None,
            village_defense_events: None,
            villager_item_events: None,
            trade_events: None,
            enter_hive_events: None,
            regain_events: None,
            golem_events: None,
            copper_sort_events: None,
            shear_entity_events: None,
            cure_effect_events: None,
            love_events: None,
            ride_events: None,
            map_filled_events: None,
            map_initialize: None,
            map_render: None,
            cauldron_events: None,
            decay_events: None,
            fire_events: None,
            form_events: None,
            block_destroy_events: None,
            block_explode_events: None,
            crystal_hit_events: None,
            crystal_place_events: None,
            boat_place_events: None,
            item_frame_events: None,
            cushion_events: None,
            name_entity_events: None,
            decoration_events: None,
            boat_damage_events: None,
            vehicle_events: None,
            entity_explode_events: None,
            entity_change_block_events: None,
            creature_spawn_events: None,
            pre_spawner_spawn_events: None,
            spawner_spawn_events: None,
            mob_move_events: None,
            mob_resurrect_events: None,
            mob_portal_events: None,
            spell_events: None,
            fang_spawn_events: None,
            compost_events: None,
            enderman_attack_events: None,
            pig_zombie_anger_events: None,
            warden_anger: None,
            witch_events: None,
            enderman_escape_events: None,
            creeper_prime_events: None,
            entity_teleport_events: None,
            shulker_duplicate_events: None,
            growth_events: None,
            harvest_events: None,
            dispense_events: None,
            inventory_move_events: None,
            inventory_search_events: None,
            inventory_prepare_events: None,
            inventory_pickup_events: None,
            player_events: None,
            rust_plugins_enabled: true,
            plugin_commands: None,
            chat_events: None,
            game_rule_events: None,
            dimension_rule_events: None,
            difficulty_events: None,
            clock_time_skip_events: None,
            weather_events: None,
            border_events: None,
            controls: None,
            configure_events: None,
            paper_events: PaperEvents::default(),
            player_details: false,
            chat_spam_threshold_seconds: properties.chat_spam_threshold_seconds,
            command_spam_threshold_seconds: properties.command_spam_threshold_seconds,
            autosave_players: config.server.autosave.autosave_players,
            rate: TickRate::from_config(config.server.region_scheduler.default_tick_rate)
                .map_err(io::Error::other)?,
            scheduler_policy: SchedulerPolicy::from_config(config)?,
            affinity_tuning: AffinityTuning::from_config(config),
            guard_severity: config.server.region_scheduler.guard_severity,
            overloaded_log_millis: config.server.region_scheduler.overloaded_log_millis,
            blacklist_non_player_entities_from_entering_nether_portals: config
                .server
                .blacklist_non_player_entities_from_entering_nether_portals,
            blacklist_non_player_entities_from_entering_end_portals: config
                .server
                .blacklist_non_player_entities_from_entering_end_portals,
            blacklist_non_player_entities_from_entering_gateway_portals: config
                .server
                .blacklist_non_player_entities_from_entering_gateway_portals,
            log_ender_pearl_rewrite_actions: config.server.logs.log_ender_pearl_rewrite_actions,
            brand: {
                let name = &config.server.server_mod_name;
                if name.eq_ignore_ascii_case("Canvas") || name.eq_ignore_ascii_case("CanvasMC") {
                    "Rustolia".into()
                } else {
                    name.clone()
                }
            },
            display_world_load_screen_for_cross_region_transfers: config
                .server
                .display_world_load_screen_for_cross_region_transfers,
            max_chained_neighbor_updates: properties.max_chained_neighbor_updates,
            redstone_events: None,
            block_physics_events: None,
            dragon_fireball_events: None,
            enchant_command: config.server.enchant_command.clone(),
            disable_locator_bar_in_all_worlds: config.server.disable_locator_bar_in_all_worlds,
            optimize_treasure_map_locating: config
                .server
                .chunk_system
                .optimize_treasure_map_locating,
            fluid_post_processing_algorithm: config
                .server
                .chunk_system
                .fluid_post_processing_algorithm,
            vanilla_fixes: config.server.vanilla_fixes.clone(),
            mc30391: config.server.vanilla_fixes.mc30391,
            mc136249: config.server.vanilla_fixes.mc136249,
            mc227337: config.server.vanilla_fixes.mc227337,
            prevent_excessive_velocity_move_out_of_region: config
                .server
                .region_scheduler
                .prevent_excessive_velocity_move_out_of_region,
            mc245394: config.server.vanilla_fixes.mc245394,
            filter_velocity_packet: config.server.networking.filter_velocity_packet,
            flush_location_while_knockback: config.server.networking.flush_location_while_knockback,
            strip_lore_from_entity_items: config.server.networking.strip_lore_from_entity_items,
            entity_broadcast_range_percentage: properties.entity_broadcast_range_percentage,
            alternative_keepalive: config.server.networking.purpur_alternative_keepalive,
            alternative_player_list_tick: config.server.networking.alternative_player_list_tick,
            player_info_send_interval: config.server.networking.player_info_send_interval,
            disable_chat_reporting: config.server.chat.disable_chat_reporting,
            disable_chat_verification_order: config.server.chat.disable_chat_verification_order,
            max_world_size: properties.max_world_size,
            player_idle_timeout: properties.player_idle_timeout,
            allow_flight: properties.allow_flight,
            moved_too_quickly_multiplier: movement_setting(root, "moved-too-quickly-multiplier")?
                .unwrap_or(10.),
            moved_wrongly_threshold: movement_setting(root, "moved-wrongly-threshold")?
                .unwrap_or(0.0625),
            effective_online_mode: properties.online_mode || proxy_forwarding.online_mode(root)?,
            proxy_forwarding,
            verifier: properties.online_mode.then(|| verifier.clone()),
            profile_key_verifier: Some(verifier),
            enforce_secure_profile: properties.enforce_secure_profile,
            ..Default::default()
        };
        settings.drop_settings.mc206922 = config.server.vanilla_fixes.mc206922;
        settings.apply_world(&config.worlds);
        Ok(settings)
    }

    pub fn apply_overworld_settings(
        &mut self,
        root: &Path,
        directory: &Path,
        name: &str,
    ) -> io::Result<()> {
        let level = self
            .drop_settings
            .for_level(root, directory, "minecraft:overworld", name)?;
        self.drop_settings = level.drops;
        self.map_settings = level.maps;
        self.portal_settings = level.portals;
        self.tracking = level.tracking;
        self.thunder_chance = level.thunder_chance;
        self.skeleton_horse_chance = level.skeleton_horse_chance;
        self.baby_zombie_movement_modifier = level.baby_zombie_movement_modifier;
        self.wandering_trader = level.wandering_trader;
        self.pillager_patrols = level.pillager_patrols;
        self.hanging_tick_frequency = level.hanging_tick_frequency;
        self.zombie_villager_infection_chance = level.zombie_villager_infection_chance;
        self.zombie_aggressive_towards_villager = level.zombie_aggressive_towards_villager;
        self.enable_zombie_pigmen_portal_spawns = level.enable_zombie_pigmen_portal_spawns;
        self.nerf_pigmen_from_nether_portals = level.nerf_pigmen_from_nether_portals;
        self.mob_spawn_range = level.mob_spawn_range;
        self.monster_spawn_max_light_level = level.monster_spawn_max_light_level;
        self.disable_chest_cat_detection = level.disable_chest_cat_detection;
        self.hopper_settings = level.hoppers;
        self.tnt_settings = level.tnt;
        self.disable_creeper_lingering_effect = level.disable_creeper_lingering_effect;
        self.zombies_target_turtle_eggs = level.zombies_target_turtle_eggs;
        self.piglins_guard_chests = level.piglins_guard_chests;
        self.parrots_are_unaffected_by_player_movement =
            level.parrots_are_unaffected_by_player_movement;
        self.phantoms = level.phantoms;
        Ok(())
    }

    /// Apply the effective Canvas world settings after resolving its patch.
    pub fn apply_world(&mut self, world: &crate::config::WorldConfig) {
        self.chests_can_open_with_full_block_above =
            world.blocks.chests_can_open_with_full_block_above;
        self.chain_end_crystal_explosions = world.chain_end_crystal_explosions;
        self.full_chiseled_bookshelves = world
            .blocks
            .full_chiseled_book_shelves_count_as_valid_enchant_power_sources;
        self.orb_settings.explosion_immune = world.entities.experience_orbs_immune_to_explosions;
        self.orb_settings.fast_orbs = world.entities.fast_orbs;
        self.orb_settings.fire_resistant = world.entities.experience_orbs_are_fire_resistant;
        self.drop_settings.lightning_immune = world
            .entities
            .item_entities
            .item_entities_immune_to_lightning;
        self.drop_settings.explosion_immune = world
            .entities
            .item_entities
            .item_entities_immune_to_explosions;
        self.drop_settings.death_velocity_factor = world
            .entities
            .item_entities
            .item_entity_velocity_on_death_factor;
        self.drop_settings.always_wait_for_merge = world
            .entities
            .item_entities
            .item_entities_wait_two_seconds_for_merge_check_always;
        self.disable_signals = world.redstone.disable_signals;
        self.optimize_suffocation = world.enable_suffocation_optimization;
        self.combat = world.combat.clone();
        self.ranged_attack_mob_uncertainty_base_value =
            world.entities.ranged_attack_mob_uncertainty_base_value;
        self.projectiles = world.entities.projectiles.clone();
        self.villagers = world.entities.villagers.clone();
        self.spawner = world.blocks.spawner.clone();
        self.sleeping = world.sleeping.clone();
        self.farming = world.farming.clone();
        self.cactus_check_survival_before_growth = world.cactus_check_survival_before_growth;
        self.disable_grass_light_checks = world.disable_grass_light_checks;
        self.disable_criterion_trigger = world.disable_criterion_trigger;
        self.disable_snow_light_checks = world.disable_snow_light_checks;
        self.waypoint_update_scale = world.waypoint_update_scale;
        self.region_bars = world.region_bars.clone();
        self.visuals = world.visuals.clone();
        self.entity_collision_mode = world.entities.entity_collision_mode;
    }
}

use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread::JoinHandle,
};

pub(in crate::play) struct FunctionWorker {
    worker: Option<JoinHandle<()>>,
    ticker: crate::task::TaskHandle,
    wake: std::sync::mpsc::SyncSender<()>,
    stop: Arc<AtomicBool>,
    commands: Arc<game::command::vanilla::Runtime>,
}

impl FunctionWorker {
    pub(in crate::play) fn start(
        worlds: &Arc<crate::play::dimensions::Worlds>,
        roster: &crate::play::Roster,
        time: &time::Time,
        commands: Arc<game::command::vanilla::Runtime>,
        automatic_tags: bool,
    ) -> io::Result<Self> {
        use crate::server_services::functions::{LOAD_FUNCTION_TAG, TICK_FUNCTION_TAG};
        let world = worlds.primary();
        let initial_tick = time.game_time().max(0) as u64;
        commands.advance(initial_tick, time.global_tick());
        world.bind_schedule_runtime(&commands);
        if automatic_tags {
            LocalServer::run_world_function_tag(
                worlds,
                roster,
                time,
                &world.function_library().for_worker(&commands),
                LOAD_FUNCTION_TAG,
                None,
            );
        }
        let (wake, receiver) = std::sync::mpsc::sync_channel(1);
        let weak_worlds = Arc::downgrade(worlds);
        let stop = Arc::new(AtomicBool::new(false));
        let ticks_due = Arc::new(AtomicU64::new(0));
        let ticker = {
            let wake = wake.clone();
            let ticks_due = ticks_due.clone();
            let commands = commands.clone();
            let time = time.clone();
            let mut game_tick = initial_tick;
            world
                .live
                .schedule_global(1, Some(1), move |_, tick| {
                    if tick.runs_game_elements {
                        game_tick += 1;
                    }
                    commands.advance(game_tick, time.global_tick());
                    if tick.runs_game_elements {
                        ticks_due.fetch_add(1, Ordering::Release);
                        let _ = wake.try_send(());
                    }
                })
                .map_err(io::Error::other)?
        };
        let roster = roster.clone();
        let time = time.clone();
        let stopped = stop.clone();
        let notify = wake.clone();
        let scheduled = commands.clone();
        let worker = std::thread::Builder::new()
            .name("datapack-functions".into())
            .spawn(move || {
                let mut game_tick = initial_tick;
                while receiver.recv().is_ok() && !stopped.load(Ordering::Acquire) {
                    let Some(worlds) = weak_worlds.upgrade() else {
                        break;
                    };
                    let world = worlds.primary();
                    let tick = ticks_due
                        .try_update(Ordering::AcqRel, Ordering::Acquire, |due| {
                            due.checked_sub(1)
                        })
                        .is_ok();
                    let (library, loading) = world.function_work();
                    let library = library.for_worker(&scheduled);
                    if automatic_tags {
                        for generation in loading {
                            LocalServer::run_world_function_tag(
                                &worlds,
                                &roster,
                                &time,
                                &generation.for_worker(&scheduled),
                                LOAD_FUNCTION_TAG,
                                Some(stopped.clone()),
                            );
                        }
                    }
                    if tick {
                        time::run_cart_commands(&worlds, &roster, &time);
                        game_tick += 1;
                        if automatic_tags {
                            LocalServer::run_world_function_tag(
                                &worlds,
                                &roster,
                                &time,
                                &library,
                                TICK_FUNCTION_TAG,
                                Some(stopped.clone()),
                            );
                        }
                        for call in scheduled.ready(game_tick) {
                            if stopped.load(Ordering::Acquire) || scheduled.stopped() {
                                break;
                            }
                            let id = call.id.to_string();
                            if call.tag {
                                LocalServer::run_world_function_tag(
                                    &worlds,
                                    &roster,
                                    &time,
                                    &library,
                                    &id,
                                    Some(stopped.clone()),
                                );
                            } else if let Ok(key) = id.parse() {
                                let single = library.single_as_tag(key);
                                LocalServer::run_world_function_tag(
                                    &worlds,
                                    &roster,
                                    &time,
                                    &single,
                                    &id,
                                    Some(stopped.clone()),
                                );
                            }
                        }
                    }
                    if ticks_due.load(Ordering::Acquire) != 0 {
                        let _ = notify.try_send(());
                    }
                }
            });
        match worker {
            Ok(worker) => {
                world.attach_function_worker(wake.clone());
                Ok(Self {
                    worker: Some(worker),
                    ticker,
                    wake,
                    stop,
                    commands,
                })
            }
            Err(error) => {
                ticker.cancel();
                Err(error)
            }
        }
    }

    pub(in crate::play) fn stop(&mut self) -> io::Result<()> {
        self.stop.store(true, Ordering::Release);
        self.ticker.cancel();
        let _ = self.wake.try_send(());
        self.worker.take().map_or(Ok(()), |worker| {
            worker
                .join()
                .map_err(|_| io::Error::other("datapack function worker panicked"))
        })
    }
}

impl Drop for FunctionWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.ticker.cancel();
        let _ = self.wake.try_send(());
    }
}

struct ServerWatchdog {
    stop: Arc<(Mutex<bool>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl ServerWatchdog {
    fn start(worlds: Arc<dimensions::Worlds>, roster: Roster) -> io::Result<Self> {
        use crate::moonrise_paper::runtime::FoliaWatchdogThread;

        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let signal = stop.clone();
        let worker = std::thread::Builder::new()
            .name("rustolia-watchdog".into())
            .spawn(move || {
                let (stopped, wake) = &*signal;
                let mut gen_wait_streak = std::collections::HashMap::<&'static str, u32>::new();
                let mut last_world_warn = std::collections::HashMap::<&'static str, Instant>::new();
                let mut last_player_warn = std::collections::HashMap::<String, Instant>::new();
                loop {
                    let guard = stopped.lock().unwrap_or_else(|e| e.into_inner());
                    if *guard {
                        break;
                    }
                    let (guard, timeout) = wake
                        .wait_timeout(guard, Duration::from_secs(2))
                        .unwrap_or_else(|e| e.into_inner());
                    if *guard {
                        break;
                    }
                    drop(guard);
                    if !timeout.timed_out() {
                        continue;
                    }
                    let now = Instant::now();
                    for alert in Self::poll(&worlds, now) {
                        let thread = &alert.tick.thread;
                        crate::util_runtime::eventlog::log_warn(&format!(
                            "{}\n{}\nCurrent Thread: {}\n\tPID: {:?}",
                            alert.message(),
                            FoliaWatchdogThread::BREAK_LINE,
                            thread.name().unwrap_or("<unnamed>"),
                            thread.id(),
                        ));
                    }
                    for level in worlds.active_levels() {
                        let diag = level.world.diagnostics();
                        let gen_waiters = diag.gen_fg_waiters + diag.gen_bg_waiters;
                        let streak = gen_wait_streak.entry(diag.dimension).or_default();
                        if gen_waiters > 0 {
                            *streak = streak.saturating_add(1);
                        } else {
                            *streak = 0;
                        }
                        let dispatch_stalled =
                            diag.dispatch_queue > 16 || diag.dispatch_oldest_ms >= 2_000;
                        let stream_backed_up = diag.stream_queue >= 128;
                        let gen_stalled = *streak >= 3;
                        let save_slow = diag.autosave_active_ms.is_some_and(|ms| ms >= 2_000);
                        if (dispatch_stalled || stream_backed_up || gen_stalled || save_slow)
                            && last_world_warn
                                .get(diag.dimension)
                                .is_none_or(|prev| now.duration_since(*prev) >= Duration::from_secs(10))
                        {
                            last_world_warn.insert(diag.dimension, now);
                            crate::util_runtime::eventlog::log_warn(&format!(
                                "World stall alert dim={} dispatch={}(oldest={}ms) stream_q={}(workers={}) gen={}/fg_w={}/bg_w={} dirty={} autosave={}ms chunks={} tiles={}",
                                diag.dimension,
                                diag.dispatch_queue,
                                diag.dispatch_oldest_ms,
                                diag.stream_queue,
                                diag.stream_workers,
                                diag.gen_workers,
                                diag.gen_fg_waiters,
                                diag.gen_bg_waiters,
                                diag.dirty_chunks,
                                diag.autosave_active_ms.unwrap_or(0),
                                diag.indexed_chunks,
                                diag.active_tiles,
                            ));
                        }
                    }
                    for (name, dim, stream) in roster.player_stream_diagnostics() {
                        if stream.blocked_secs >= 5
                            && last_player_warn
                                .get(&name)
                                .is_none_or(|prev| now.duration_since(*prev) >= Duration::from_secs(10))
                        {
                            last_player_warn.insert(name.clone(), now);
                            crate::util_runtime::eventlog::log_warn(&format!(
                                "Player chunk stream stalled: player={} dim={} chunk=({},{}) batch={}/{} blocked={}s ready={} waiting={} jobs={} sent={} failed={}",
                                name,
                                dim.id(),
                                stream.chunk_x,
                                stream.chunk_z,
                                stream.pending,
                                stream.limit,
                                stream.blocked_secs,
                                stream.ready,
                                stream.waiting,
                                stream.jobs,
                                stream.sent,
                                stream.failed,
                            ));
                        }
                    }
                }
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }

    fn poll(
        worlds: &dimensions::Worlds,
        now: Instant,
    ) -> Vec<crate::moonrise_paper::runtime::WatchdogReport> {
        worlds
            .executors()
            .filter_map(|executor| Some(executor.as_ref()?.poll_watchdog(now)))
            .flatten()
            .collect()
    }

    fn stop(&mut self) -> io::Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let (stopped, wake) = &*self.stop;
        *stopped.lock().unwrap_or_else(|e| e.into_inner()) = true;
        wake.notify_one();
        worker
            .join()
            .map_err(|_| io::Error::other("watchdog failed"))
    }
}

impl Drop for ServerWatchdog {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Live scheduler health for the mounted levels and the published player roster.
pub struct LiveHealthSnapshot {
    pub worlds: Vec<WorldHealthSnapshot>,
    pub players: Vec<PlayerSnapshot>,
    pub phases: crate::scheduler::profiler::TickPhaseSnapshot,
    pub stream_q_fg: usize,
    pub stream_q_bg: usize,
    pub gen_fg: usize,
    pub gen_bg: usize,
}

pub struct WorldHealthSnapshot {
    pub name: String,
    pub dimension: crate::level::BuiltinDimension,
    pub scheduler: crate::scheduler::profiler::SparkSnapshot,
}

pub type HealthReporter = Arc<dyn Fn() -> Option<LiveHealthSnapshot> + Send + Sync>;

type GameConnections =
    Arc<Mutex<std::collections::HashMap<i32, Arc<Mutex<paper_connection::Connection>>>>>;

#[must_use]
pub struct LocalServer {
    // Fields drop in declaration order. Join before releasing any server resources.
    watchdog: ServerWatchdog,
    started_at: Instant,
    world: Arc<World>,
    directory: std::path::PathBuf,
    command_storage: command_storage::Storage,
    rust_plugins: Option<Arc<crate::rust_plugins::WasmPluginManager>>,
    time: time::Time,
    roster: Roster,
    admission: Option<Arc<Admission>>,
    _admission_mount: admission::AdmissionMount,
    network: StatusService,
    game_connections: GameConnections,
    worlds: Arc<dimensions::Worlds>,
    // Fence asynchronous checkpoints before writing the final shutdown save.
    region_save_io: Arc<Mutex<()>>,
    functions: FunctionWorker,
    live_config: Mutex<crate::config::LiveServerConfig>,
}

/// Receives progress and errors for an asynchronous operator checkpoint.
/// Callbacks run on the save thread, or on the caller if the thread fails to start.
pub trait SaveAllSink {
    fn message(&mut self, message: &str);
    fn failure(&mut self, message: &str, error: &io::Error);
}

#[must_use]
pub struct SaveAllHandle(std::sync::mpsc::Receiver<io::Result<()>>);

impl SaveAllHandle {
    /// Take the result if the checkpoint has finished, without blocking.
    pub fn try_wait(&self) -> Option<io::Result<()>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(error) => Some(Err(io::Error::other(error))),
        }
    }

    /// Dropping the handle leaves the checkpoint running.
    pub fn wait(self) -> io::Result<()> {
        if crate::scheduler::TickWorld::is_worker() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "cannot wait for save-all on a tick worker",
            ));
        }
        self.0.recv().map_err(io::Error::other)?
    }
}

pub type ConsoleCommandRunner = Arc<dyn Fn(&str) -> Option<Vec<String>> + Send + Sync>;

impl LocalServer {
    pub fn start(
        directory: impl AsRef<Path>,
        port: u16,
        registry: Arc<RegistrySnapshot>,
    ) -> io::Result<Self> {
        Self::with_settings(directory, port, registry, PlaySettings::default())
    }

    pub fn with_settings(
        directory: impl AsRef<Path>,
        port: u16,
        registry: Arc<RegistrySnapshot>,
        settings: PlaySettings,
    ) -> io::Result<Self> {
        let properties = ServerProperties::from_bytes(
            format!("max-players={MAX_PLAYERS}\nmotd=Rustolia | Local test world\n").as_bytes(),
        )?;
        Self::listen(
            directory,
            port,
            registry,
            settings,
            &properties,
            None,
            None,
            false,
            false,
        )
    }

    /// Start a dedicated world. Its parent holds ops.json, whitelist.json and
    /// banned-players.json. Never inherit the lab's unrestricted permissions.
    pub fn with_properties(
        world: DedicatedWorld<'_>,
        registry: Arc<RegistrySnapshot>,
        mut settings: PlaySettings,
    ) -> io::Result<Self> {
        let DedicatedWorld {
            root,
            properties,
            directory,
            seed,
            java,
        } = world;
        let port = properties.port()?;
        settings.terrain_seed = seed;
        settings.function_permission_level = properties.function_permission_level as u8;
        if settings.proxy_forwarding == ProxyForwarding::None
            && properties.online_mode != settings.verifier.is_some()
        {
            return Err(invalid("session verifier does not match online-mode"));
        }
        settings.effective_online_mode = properties.online_mode
            || settings
                .proxy_forwarding
                .online_mode(settings.config_root.as_deref().unwrap_or(root))?;
        if settings.profile_key_verifier.is_none() {
            settings.profile_key_verifier = Some(Arc::new(
                crate::protocol::online::MinecraftSessionVerifier::new(
                    properties.prevent_proxy_connections,
                ),
            ));
        }
        settings.enforce_secure_profile = properties.enforce_secure_profile;
        settings.allow_flight = properties.allow_flight;
        let config_root = settings.config_root.as_deref().unwrap_or(root);
        if let Some(multiplier) = movement_setting(config_root, "moved-too-quickly-multiplier")? {
            settings.moved_too_quickly_multiplier = multiplier;
        }
        if let Some(threshold) = movement_setting(config_root, "moved-wrongly-threshold")? {
            settings.moved_wrongly_threshold = threshold;
        }
        settings.operators = Some(Arc::new(Operators::load(
            root,
            properties.op_permission_level,
        )?));
        let admission = Arc::new(
            Admission::load(root, properties.white_list)?
                .with_enforcement(properties.enforce_whitelist),
        );
        settings.chunk_delivery =
            crate::config::ChunkDelivery::load(settings.config_root.as_deref().unwrap_or(root))?;
        settings.statistics = Arc::new(crate::config::StatSettings::load(
            settings.config_root.as_deref().unwrap_or(root),
        )?);
        let shared_time = crate::config::time_affects_all_worlds(
            settings.config_root.as_deref().unwrap_or(root),
        )?;
        Self::listen(
            directory,
            port,
            registry,
            settings,
            properties,
            Some(admission),
            Some(root),
            shared_time,
            java,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep independent operation inputs explicit in the existing interface"
    )]
    fn listen(
        directory: impl AsRef<Path>,
        port: u16,
        registry: Arc<RegistrySnapshot>,
        mut settings: PlaySettings,
        properties: &ServerProperties,
        admission: Option<Arc<Admission>>,
        root: Option<&Path>,
        shared_time: bool,
        java: bool,
    ) -> io::Result<Self> {
        let dedicated = admission.is_some();
        settings.initial_datapacks = dedicated.then(|| properties.initial_datapacks());
        let max_players = usize::try_from(properties.max_players)
            .map_err(|_| invalid("max-players must be nonnegative"))?;
        if registry.protocol_version() != VERSION
            || registry.data_version() != crate::chunk::DATA_VERSION as u32
        {
            return Err(invalid("registry version does not match the server"));
        }
        if !(1..=6).contains(&settings.purpur_containers.barrel_rows) {
            return Err(invalid("barrel rows must be between one and six"));
        }
        if settings.paper.is_none()
            && let Some(config_root) = settings.config_root.as_deref().or(root)
        {
            settings.paper = Some(Arc::new(crate::config::PaperConfig::load(
                &config_root.join("config"),
            )?));
        }
        let java = java
            .then(|| crate::level::MountedJava::primary(directory.as_ref()))
            .transpose()?;
        let listener = if !properties.server_ip.is_empty() {
            TcpListener::bind((properties.server_ip.as_str(), port))?
        } else if dedicated {
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?
        } else {
            TcpListener::bind((Ipv4Addr::LOCALHOST, port))?
        };
        let session = LoginRoute::new(&settings)?;
        let (mut world, executor) = match settings.terrain_seed {
            Some(seed) => {
                let superflat = dedicated
                    && matches!(properties.level_type.as_str(), "minecraft:flat" | "flat");
                let generator = crate::generation::Generator::load(
                    registry.clone(),
                    if dedicated && !superflat {
                        crate::generation::terrain_preset(&properties.level_type)?
                    } else {
                        crate::climate::BiomePreset::Overworld
                    },
                    seed,
                )?
                .with_initial_world_datapacks(directory.as_ref(), settings.initial_datapacks.as_ref())?;
                if dedicated {
                    let generator = if superflat {
                        generator.request_superflat(&properties.generator_settings)
                    } else {
                        generator
                    };
                    World::dedicated_terrain(
                        directory.as_ref(),
                        &settings,
                        generator,
                        &registry,
                        properties.generate_structures,
                    )?
                } else {
                    World::terrain(directory.as_ref(), &settings, generator)?
                }
            }
            None => match java {
                Some(mount) => World::start_java(mount, &settings, Some(&registry))?,
                None => World::configured(directory.as_ref(), &settings)?,
            },
        };
        let registry = world.configure_datapacks(registry, &mut settings)?;
        if world.in_place_java() {
            // A child may have a supported stem even if the primary is read-only.
            world.registry = Some(registry.clone());
        }
        if dedicated && let Some(operators) = settings.operators.clone() {
            world.protect_spawn(properties.spawn_protection, operators);
        }
        world.maps = Some(Arc::new(crate::maps::MapStore::open_with_events(
            directory.as_ref(),
            settings.map_initialize.clone(),
        )?));
        world.loom = Some(Arc::new(crate::loom::Patterns::load(&registry)?));
        world.difficulty = Some(Arc::new(
            crate::difficulty::SavedDifficulty::open_disposable(
                directory.as_ref(),
                world.difficulty(settings.difficulty),
                world.java_hardcore().unwrap_or(properties.hardcore),
            )?,
        ));
        world.shared_time = shared_time;
        let time = time::Time::start(
            directory.as_ref(),
            &registry,
            &world,
            settings.rule_events(world.dimension()),
        )?;
        time.configure_weather(world.dimension(), settings.weather_events.clone());
        time.configure_sleep(
            settings.sleeping.clone(),
            settings.clock_time_skip_events.clone(),
        );
        world.time = Some(time.clone());
        let directory = directory.as_ref().canonicalize()?;
        let mut roster = Roster::start(&world, &settings)?;
        roster.verified |= settings.effective_online_mode;
        roster.admission = admission.clone();
        let caps = settings
            .config_root
            .as_deref()
            .or(root)
            .map(crate::config::spawn_caps)
            .transpose()?
            .unwrap_or((
                crate::config::DEFAULT_SPAWN_CAPS,
                crate::config::DEFAULT_SPAWN_TICKS,
            ));
        let capacity = roster.configure_limit(max_players, root, caps);
        roster.limits.init_idle(settings.player_idle_timeout);
        let rust_plugins =
            crate::rust_plugins::PendingPlugins::install(root, &mut settings, || {
                let online = roster.clone();
                Arc::new(move || online.snapshots())
            })?;
        settings.install_food_controls(roster.entities());
        let vehicle_worlds = Arc::new(std::sync::OnceLock::new());
        events::install_vehicle_collisions(&mut settings, registry.clone(), vehicle_worlds.clone());
        let config_root = settings
            .config_root
            .as_deref()
            .or(root)
            .unwrap_or(&directory);
        // The primary world starts before adapters install their callbacks.
        // The interaction decoder also uses the controls gate.
        if settings.controls.is_none() && settings.player_action_events.is_some() {
            settings.controls = Some(Arc::new(|_, _| ControlReply::default()));
        }
        world.install_engine_events(&settings);
        roster.player_notice_events = settings.player_notice_events.clone();
        roster.entity_notice_events = settings.entity_notice_events.clone();
        let worlds = dimensions::Worlds::open(
            (world, executor),
            &directory,
            config_root,
            &registry,
            &settings,
            &roster,
            dedicated.then_some(properties),
        )?;
        let _ = vehicle_worlds.set(Arc::downgrade(&worlds));
        let live_config = crate::config::ConfigReloader::new(
            config_root,
            worlds.levels.iter().map(|mounted| {
                crate::paper_config_runtime::configuration::WorldContext {
                    directory: mounted.directory.clone(),
                    key: mounted
                        .world
                        .dimension_key()
                        .parse()
                        .expect("registered dimension key"),
                    spigot: Default::default(),
                }
            }),
            registry.clone(),
            properties.clone(),
        )
        .load()?;
        let service = worlds.primary().clone();
        for mounted in &worlds.levels {
            if !Arc::ptr_eq(&mounted.world, &service) {
                mounted.world.inherit_datapacks(&service);
            }
            let suffix = match mounted.world.dimension() {
                crate::level::BuiltinDimension::Overworld => "",
                crate::level::BuiltinDimension::Nether => "_nether",
                crate::level::BuiltinDimension::End => "_the_end",
            };
            let name = if mounted.world.builtin_dimension().is_some() {
                format!("{}{suffix}", properties.level_name)
            } else {
                mounted.world.dimension_key().to_owned()
            };
            mounted.world.live.name_watchdog_world(name);
            mounted
                .world
                .live_anti_xray
                .replace(mounted.world.anti_xray.clone());
            mounted
                .world
                .border
                .bind(&service, &mounted.world, settings.border_events.clone())?;
        }
        let region_save_io = Arc::default();
        let rust_plugins = rust_plugins
            .map(|pending| {
                pending.start(
                    roster.entities(),
                    settings.operators.clone(),
                    worlds.unload_access(roster.entities(), &region_save_io),
                    worlds
                        .active_levels()
                        .map(|mounted| {
                            let name = mounted
                                .directory
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            let world = &mounted.world;
                            let border = Arc::downgrade(world);
                            crate::rust_plugins::LiveWorld {
                                name,
                                access: world.access(),
                                rules: world.time.as_ref().unwrap_or(&time).access(world),
                                border: Box::new(move |tick| {
                                    Some(border.upgrade()?.border_at(tick))
                                }),
                            }
                        })
                        .collect(),
                )
            })
            .transpose()?;
        let destinations = worlds.clone();
        let limits = roster.limits.clone();
        let counts = roster.clone();
        let ping_events = settings.server_list_ping_events.clone();
        let status = StatusResponse::for_population(
            properties,
            capacity,
            Some(Arc::new(move |limit| {
                counts.status(if dedicated { limit } else { 0 })
            })),
            if dedicated { directory.parent() } else { None },
            settings.disable_chat_reporting,
            settings.secure_profile_enforcement(),
        )?;
        let admission_mount =
            admission::AdmissionMount::new(&service.access().scheduler(), &roster);
        let login_state = admission_mount.state.clone();
        let players = roster.clone();
        let rules = admission.clone();
        let datapacks = service.clone();
        let commands = Arc::new(game::command::vanilla::Runtime::default());
        let cache_directory = if dedicated {
            directory.parent().unwrap_or(&directory)
        } else {
            &directory
        };
        commands.load_profiles(&cache_directory.join("usercache.json"));
        let _ = roster.command_profiles.set(commands.clone());
        let command_runtime = commands.clone();
        let game_connections = GameConnections::default();
        let active = game_connections.clone();
        let login = move |stream: TcpStream, handshake: crate::status::Handshake| {
            let mut entered_play = false;
            let result = (|| {
                let extra = login_state.extra_events.get();
                let raw_remote = handshake.remote;
                let Some(AcceptedLogin {
                    mut conn,
                    mut profile,
                    handshake,
                    hostname,
                }) = session.accept(stream, handshake, extra)?
                else {
                    return Ok(());
                };
                let address = handshake.remote.ip().to_canonical();
                let mut whitelist = admission::WhitelistCheck::default();
                let denied = |profile: &Profile,
                              whitelist: &mut admission::WhitelistCheck,
                              waived: &[LoginDenial]| {
                    let operator = settings
                        .operators
                        .as_ref()
                        .and_then(|ops| ops.level(profile.id))
                        .is_some();
                    Admission::login_denial(
                        rules.as_deref(),
                        profile,
                        operator,
                        address,
                        extra,
                        whitelist,
                        waived,
                    )
                };
                let events = login_state.login_events.get();
                let mut pre_login = None;
                let mut waived = Vec::new();
                if let Some(events) = events {
                    let connection = ConnectionInfo::from(crate::status::Handshake {
                        host: handshake.host.clone(),
                        raw_host: String::new(),
                        ..handshake
                    });
                    let mut initial = denied(&profile, &mut whitelist, &waived)?
                        .or_else(|| players.login_denial(&profile));
                    let decision = events(LoginEvent {
                        profile: profile.clone(),
                        connection: connection.clone(),
                        raw_remote,
                        hostname: hostname.clone(),
                        player: None,
                        denial: initial.clone(),
                    })?;
                    if let Some(denial) = decision.denial {
                        return disconnect_admission(&mut conn, AdmissionPhase::Login, denial);
                    }
                    if let Some(edited) = decision.profile.filter(|edited| edited != &profile) {
                        conn.replace_login_profile(&edited)?;
                        if edited.id != profile.id || edited.name != profile.name {
                            // An override for the original identity cannot waive a
                            // separate admission decision for the replacement.
                            initial = None;
                            whitelist = admission::WhitelistCheck::default();
                        }
                        profile = edited;
                    }
                    waived.extend(initial);
                    pre_login = Some(connection);
                } else if let Some(denial) = denied(&profile, &mut whitelist, &waived)? {
                    return disconnect_admission(&mut conn, AdmissionPhase::Login, denial);
                }
                // The claim outlives the slot and its final save, including when
                // the old session is between play and configuration.
                let socket = conn.stream().socket().try_clone()?;
                let Some(claim) = destinations.pending_join(&profile, socket, &players) else {
                    return disconnect_admission(
                        &mut conn,
                        AdmissionPhase::Login,
                        reservation_denial(),
                    );
                };
                let mut previous = None;
                let mut runtime = None;
                let mut brand = None;
                loop {
                    let phase = if entered_play {
                        AdmissionPhase::Configuration
                    } else {
                        AdmissionPhase::Login
                    };
                    let saved = destinations.primary().players.load_login(
                        profile.id,
                        &profile.name,
                        matches!(conn.stream(), transport::Transport::Encrypted(_)),
                    )?;
                    let Some(destination) = destinations.for_player(saved.as_ref())? else {
                        return disconnect_admission(
                            &mut conn,
                            phase,
                            LoginDenial::text(
                                LoginDenialKind::Other,
                                "Saved dimension is not available",
                            ),
                        );
                    };
                    let world = &destination.world;
                    let settings = &destination.settings;
                    let Some((slot, full)) = claim.reserve(&players, || {
                        players.reserve_from(
                            world,
                            &profile,
                            Some(crate::status::Handshake {
                                host: handshake.host.clone(),
                                raw_host: handshake.raw_host.clone(),
                                ..handshake
                            }),
                            events.is_some(),
                        )
                    })?
                    else {
                        return disconnect_admission(&mut conn, phase, reservation_denial());
                    };
                    // Surface any new denial to the region-owner login listener.
                    let current = denied(&profile, &mut whitelist, &waived)?
                        .or_else(|| unwaived(full, &waived));
                    let denial = if let (Some(events), Some(connection)) = (events, pre_login.take())
                    {
                        let decision = slot.login(
                            world,
                            events.clone(),
                            LoginEvent {
                                profile: profile.clone(),
                                connection,
                                raw_remote,
                                hostname: hostname.clone(),
                                player: None,
                                denial: current.clone(),
                            },
                        )?;
                        if decision.is_none() {
                            waived.extend(current);
                        }
                        decision
                    } else {
                        current
                    };
                    if let Some(denial) = denial {
                        return disconnect_admission(&mut conn, phase, denial);
                    }
                    if !entered_play {
                        conn.resume_login()?;
                    }
                    if let Some(brand) = brand.take() {
                        slot.set_brand(brand);
                    }
                    let choose_spawn = if entered_play {
                        None
                    } else {
                        settings.initial_spawn_events.as_ref()
                    };
                    let prewarm = std::cell::RefCell::new(if choose_spawn.is_none() {
                        game::Prewarm::start(world, settings, &slot, saved.as_ref())
                    } else {
                        None
                    });
                    let login = settings
                        .configure_events
                        .as_ref()
                        .map(|events| configure::Login {
                            world,
                            slot: &slot,
                            profile: &profile,
                            events,
                        });
                    let packs = datapacks.datapack_configuration()?;
                    let selected = std::cell::Cell::new(None);
                    let saved = std::cell::RefCell::new(saved);
                    let mut handler = |request| {
                        if matches!(request, crate::protocol::ConfigurationRequest::PrepareSpawn)
                            && let Some(select) = choose_spawn
                        {
                            let saved = saved.borrow();
                            let (target, pose) = destinations.initial_spawn(
                                destination,
                                &slot,
                                saved.as_ref(),
                                &packs.registry,
                                select,
                            )?;
                            selected.set(Some((target, pose)));
                            *prewarm.borrow_mut() = game::Prewarm::start_at(
                                &target.world,
                                &target.settings,
                                &slot,
                                saved.as_ref(),
                                pose,
                            );
                        }
                        match &login {
                            Some(login) => login.handle(request),
                            None => Ok(slot.take_configuration_packets()),
                        }
                    };
                    let configuration = &packs.packets;
                    let mut client = configuration.configure_with_handler(
                        &mut conn,
                        &settings.configuration_tasks,
                        Some(transport::Transport::socket),
                        settings.alternative_keepalive,
                        if login.is_some() || choose_spawn.is_some() {
                            Some(&mut handler)
                        } else {
                            None
                        },
                        previous.take(),
                    )?;
                    // Finish Configuration acknowledges the switch to Play on the client.
                    let current = denied(
                        &profile,
                        &mut admission::WhitelistCheck::default(),
                        &waived,
                    )?
                    .or_else(|| claim.complete_configuration(&players, slot.id, &waived));
                    if let Some(denial) = current {
                        return disconnect_admission(
                            client.connection,
                            AdmissionPhase::Play,
                            denial,
                        );
                    }
                    if let Some(info) = &client.state.info {
                        slot.update_client_options(info);
                    }
                    let (destination, spawn) = selected.get().unwrap_or((destination, None));
                    if runtime.is_none() {
                        let authenticated =
                            crate::paper_server_runtime::profile::PaperPlayerProfile::new(
                                Some(profile.id),
                                Some(profile.name.clone()),
                            )
                            .map_err(|_| invalid("invalid game profile"))?;
                        let mut connection =
                            paper_connection::Connection::new(client.state.clicks.handle(), None);
                        connection
                            .begin_configuration(authenticated, false)
                            .map_err(|_| invalid("invalid login phase"))?;
                        runtime = Some(Arc::new(Mutex::new(connection)));
                    }
                    let connection = runtime.as_ref().unwrap();
                    connection
                        .lock()
                        .unwrap()
                        .enter_play()
                        .map_err(|_| invalid("configuration incomplete"))?;
                    active.lock().unwrap().insert(slot.id, connection.clone());
                    entered_play = true;
                    let result = game::run(
                        &mut client,
                        &profile,
                        destination,
                        &packs.registry,
                        &slot,
                        (&destinations, &command_runtime),
                        (saved.borrow_mut().take(), spawn),
                        prewarm.borrow_mut().take(),
                        connection,
                    );
                    active.lock().unwrap().remove(&slot.id);
                    if !result? {
                        return Ok(());
                    }
                    let mut state = client.state;
                    brand = connection.lock().unwrap().brand.take();
                    // Retire the world entity before publishing the terminal packet.
                    // The UUID claim spans the gap and all later configuration rounds.
                    drop(login);
                    drop(slot);
                    if !claim.clear_play_slot() {
                        return Ok(());
                    }
                    let ack =
                        state.start_reconfiguration(&mut conn, transport::Transport::socket)?;
                    game::acknowledge_configuration(&mut connection.lock().unwrap(), &ack)?;
                    previous = Some(state);
                }
            })();
            // The play loop handles a clean idle EOF at the socket peek.
            if let Err(error) = &result
                && (entered_play || error.kind() != io::ErrorKind::UnexpectedEof)
                && !matches!(
                    error.kind(),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                )
            {
                eprintln!("Local play session ended: {error}");
            }
            result
        };
        let functions = FunctionWorker::start(
            &worlds,
            &roster,
            &time,
            commands,
            settings.automatic_function_tags,
        )?;
        if let Some(plugins) = &rust_plugins {
            plugins.ready();
            plugins.serve_mixed_console()?;
        }
        let network = if dedicated {
            StatusService::with_sessions(
                listener,
                status,
                Arc::new(move || limits.capacity()),
                Arc::new(login),
                properties.accepts_transfers,
                ping_events,
            )?
        } else {
            StatusService::with_incoming(
                listener,
                status,
                NonZeroUsize::new(MAX_PLAYERS + 3).unwrap(),
                Arc::new(login),
                ping_events,
            )?
        };
        Ok(Self {
            watchdog: ServerWatchdog::start(worlds.clone(), roster.clone())?,
            started_at: Instant::now(),
            world: service,
            rust_plugins,
            directory,
            command_storage: worlds.command_storage.clone(),
            time,
            roster,
            admission,
            _admission_mount: admission_mount,
            network,
            game_connections,
            worlds,
            region_save_io,
            functions,
            live_config: Mutex::new(live_config),
        })
    }

    pub fn advancements(&self) -> Option<Arc<crate::advancements::Advancements>> {
        self.world.active_advancements()
    }

    pub fn rust_plugins(&self) -> Option<&crate::rust_plugins::WasmPluginManager> {
        self.rust_plugins.as_deref()
    }

    pub fn world_access(&self) -> WorldAccess {
        self.world.access()
    }

    /// Collect live watchdog alerts from every mounted dimension.
    pub fn poll_watchdog(
        &self,
        now: std::time::Instant,
    ) -> Vec<crate::moonrise_paper::runtime::WatchdogReport> {
        ServerWatchdog::poll(&self.worlds, now)
    }

    pub fn detailed_status(&self) -> String {
        Self::format_status(&self.worlds, &self.roster, self.started_at, self.address())
    }

    /// Host callbacks may outlive the server. Only hold the mounted worlds during dispatch.
    pub fn console_command_runner(&self) -> ConsoleCommandRunner {
        let worlds = Arc::downgrade(&self.worlds);
        let disk = Arc::downgrade(&self.region_save_io);
        let roster = self.roster.clone();
        let time = self.time.clone();
        let storage = self.command_storage.clone();
        let directory = self.directory.clone();
        let status = self.status_reporter();
        Arc::new(move |line| {
            let worlds = worlds.upgrade()?;
            if worlds.primary().live.is_stopped() || crate::scheduler::TickWorld::is_worker() {
                return None;
            }
            let line = line.trim();
            let line = line.strip_prefix('/').unwrap_or(line).trim_start();
            let line = line.strip_prefix("minecraft:").unwrap_or(line);
            let mut words = line.split_whitespace();
            let result = match words.next()? {
                "save-all" => (|| -> io::Result<String> {
                    let flush = match (words.next(), words.next()) {
                        (None, None) => false,
                        (Some("flush"), None) => true,
                        _ => return Ok("Usage: save-all [flush]".into()),
                    };
                    let disk = disk
                        .upgrade()
                        .ok_or_else(|| io::Error::other("Server stopped"))?;
                    let _disk = disk.lock().unwrap_or_else(|e| e.into_inner());
                    let _pause = roster.checkpoints.pause(Duration::from_secs(10))?;
                    worlds
                        .save(&time, PearlSave::All)
                        .and(storage.save(&directory))?;
                    if flush && cfg!(unix) {
                        worlds.flush_directories()?;
                    }
                    Ok("Saved the game".into())
                })(),
                "tick" => Self::execute_console_tick(&worlds, &words.collect::<Vec<_>>(), &*status),
                "save-on" | "save-off" | "op" | "deop" | "whitelist" | "ban" | "banlist"
                | "pardon" | "ban-ip" | "pardon-ip" | "kick" | "say" | "time" | "weather"
                | "gamerule" | "difficulty" | "gamemode" | "defaultgamemode" | "tp"
                | "teleport" | "give" | "clear" | "summon" | "kill" | "seed" | "effect"
                | "enchant" | "xp" | "experience" | "forceload" | "setworldspawn"
                | "spawnpoint" | "worldborder" | "datapack" | "reload" | "locate"
                | "scoreboard" | "team" | "bossbar" | "tag" | "title" | "tellraw" | "playsound"
                | "stopsound" | "particle" | "fill" | "setblock" | "clone" | "spreadplayers"
                | "transfer" | "setidletimeout" | "execute" | "function" | "data" => {
                    Self::execute_console_command(&worlds, &roster, &time, line)
                }
                _ => return None,
            };
            let output = result.unwrap_or_else(|error| format!("Command failed: {error}"));
            Some(output.lines().map(str::to_owned).collect())
        })
    }

    /// The host registration can outlive shutdown. Keep only a weak world reference.
    pub fn status_reporter(&self) -> Arc<dyn Fn() -> String + Send + Sync> {
        let worlds = Arc::downgrade(&self.worlds);
        let roster = self.roster.clone();
        let started_at = self.started_at;
        let address = self.address();
        Arc::new(move || {
            let Some(worlds) = worlds.upgrade() else {
                return String::new();
            };
            Self::format_status(&worlds, &roster, started_at, address)
        })
    }

    pub fn health_reporter(&self) -> HealthReporter {
        let worlds = Arc::downgrade(&self.worlds);
        let roster = self.roster.clone();
        Arc::new(move || {
            let worlds = worlds.upgrade()?;
            Self::collect_health(&worlds, &roster)
        })
    }

    fn collect_health(worlds: &dimensions::Worlds, roster: &Roster) -> Option<LiveHealthSnapshot> {
        let mut health = LiveHealthSnapshot {
            worlds: Vec::new(),
            players: roster.snapshots(),
            phases: Default::default(),
            stream_q_fg: 0,
            stream_q_bg: 0,
            gen_fg: 0,
            gen_bg: 0,
        };
        for level in &worlds.levels {
            let world = &level.world;
            if !world.mount.is_active() {
                continue;
            }
            let dimension = world.dimension();
            let live = &world.live;
            let scheduler = live.spark_snapshot()?;
            if scheduler.stopped {
                continue;
            }
            for player in health
                .players
                .iter_mut()
                .filter(|player| player.dimension == dimension)
            {
                let [x, _, z] = player.pos;
                let chunk =
                    crate::region::ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
                if let Some(owner) = live.owner(chunk) {
                    player.region = owner;
                }
            }
            health.worlds.push(WorldHealthSnapshot {
                name: live
                    .configured_world_name()
                    .unwrap_or(dimension.id())
                    .to_owned(),
                dimension,
                scheduler,
            });
            health.phases.merge(live.tick_phase_tracker().snapshot());
            let (stream_fg, stream_bg, gen_fg, gen_bg) = world.health_queues();
            health.stream_q_fg += stream_fg;
            health.stream_q_bg += stream_bg;
            health.gen_fg += gen_fg;
            health.gen_bg += gen_bg;
        }
        Some(health)
    }

    fn format_status(
        worlds: &dimensions::Worlds,
        roster: &Roster,
        started_at: Instant,
        address: SocketAddr,
    ) -> String {
        use std::fmt::Write;

        let players = roster.snapshots();
        let mut report = format!(
            "Rustolia status | uptime={}s | players={}/{} | addr={address}",
            started_at.elapsed().as_secs(),
            players.len(),
            roster.limits.maximum(),
        );
        // Pair slots before filtering so unloaded dimensions keep their indices.
        for (level, slot) in worlds.levels.iter().zip(&worlds.executors) {
            if !level.world.mount.is_active() {
                continue;
            }
            let dim = level.world.dimension().id();
            let runtime = slot
                .try_lock()
                .ok()
                .and_then(|slot| slot.as_ref()?.snapshot());
            let Some(runtime) = runtime else {
                let _ = write!(report, "\n  dim={dim} | scheduler busy or unavailable");
                continue;
            };
            let tps = runtime
                .global_tps
                .map_or_else(|| "warming up".into(), |rate| format!("{rate:.2}"));
            let mspt = runtime
                .global_mspt
                .map_or_else(|| "warming up".into(), |ms| format!("{ms:.2}"));
            let diag = level.world.diagnostics();
            let autosave = diag
                .autosave_active_ms
                .map_or_else(|| "idle".to_string(), |ms| format!("{ms}ms"));
            let _ = write!(
                report,
                "\n  dim={dim} | tps={tps} | regions={} | workers={} | pending_tasks={} | stopped={} | chunks={} tiles={} win={} dirty={} | dispatch={}({}ms) stream_q={}/{} gen={}(fg={},bg={}) autosave={autosave} | mspt={mspt}",
                runtime.regions,
                runtime.workers,
                runtime.pending,
                runtime.stopped,
                diag.indexed_chunks,
                diag.active_tiles,
                diag.active_windows,
                diag.dirty_chunks,
                diag.dispatch_queue,
                diag.dispatch_oldest_ms,
                diag.stream_queue,
                diag.stream_workers,
                diag.gen_workers,
                diag.gen_fg_waiters,
                diag.gen_bg_waiters,
            );
        }
        let entities = roster.entities();
        let streams: std::collections::HashMap<_, _> = roster
            .player_stream_diagnostics()
            .into_iter()
            .map(|(name, _, stream)| (name, stream))
            .collect();
        for player in players {
            let [x, y, z] = player.pos;
            let ping = entities.ping(player.id).unwrap_or_default();
            if let Some(s) = streams.get(&player.name) {
                let _ = write!(
                    report,
                    "\n  player={} dim={} pos=({x:.1}, {y:.1}, {z:.1}) chunk=({}, {}) ping={ping}ms | sent={} wait={} jobs={} ready={} batch={}/{} blocked={}s failed={}",
                    player.name,
                    player.dimension.id(),
                    x.floor() as i32 >> 4,
                    z.floor() as i32 >> 4,
                    s.sent,
                    s.waiting,
                    s.jobs,
                    s.ready,
                    s.pending,
                    s.limit,
                    s.blocked_secs,
                    s.failed,
                );
            } else {
                let _ = write!(
                    report,
                    "\n  player={} dim={} pos=({x:.1}, {y:.1}, {z:.1}) chunk=({}, {}) ping={ping}ms",
                    player.name,
                    player.dimension.id(),
                    x.floor() as i32 >> 4,
                    z.floor() as i32 >> 4,
                );
            }
        }
        report
    }

    pub fn reload_config(&self) -> io::Result<crate::config::ConfigReloadReport> {
        let config = self.live_config.lock().unwrap();
        self.check_health()?;
        let report = config.reload()?;
        let rate = report
            .default_tick_rate
            .map(|change| TickRate::new(change.current).expect("validated tick rate"));
        for mounted in self.worlds.active_levels() {
            let world = &mounted.world;
            if let Some(rate) = rate {
                world.live.set_rate(rate).map_err(io::Error::other)?;
            }
            if let Some(change) = report.overloaded_log_millis {
                world
                    .live
                    .set_overloaded_log_millis(change.current as u64)
                    .map_err(io::Error::other)?;
            }
            let next = &report.snapshot.dimensions[world.dimension().id()];
            world.live_anti_xray.replace(next.anti_xray.clone());
            world.set_guard_severity(
                report
                    .snapshot
                    .config
                    .server
                    .region_scheduler
                    .guard_severity,
            );
        }
        Ok(report)
    }

    pub fn datapack_list(&self) -> String {
        self.world.datapack_list()
    }

    pub fn reload_datapacks(&self) -> io::Result<String> {
        self.world.reload_datapacks(|_| Ok(None))
    }

    /// Request a switch on the owning connection thread. The old entity ID
    /// expires when Play is released, even if the same UUID rejoins.
    pub fn reenter_configuration(&self, player_id: i32) -> Result<(), paper_connection::Error> {
        let active = self.game_connections.lock().unwrap();
        let connection = active
            .get(&player_id)
            .ok_or(paper_connection::Error::InvalidPhase)?;
        connection.lock().unwrap().reenter_configuration()
    }

    pub fn player_entities(&self) -> PlayerEntities {
        self.roster.entities()
    }

    pub fn game_rule_access(&self) -> GameRuleAccess {
        self.time.access(&self.world)
    }

    /// Each level's rules are distinct. Bukkit edits and command events run
    /// on the same server-wide global owner used by the plugin scheduler.
    pub fn game_rule_access_for(
        &self,
        id: crate::level::BuiltinDimension,
    ) -> Option<GameRuleAccess> {
        Some(
            self.worlds
                .get(id)?
                .world
                .time
                .as_ref()?
                .access(&self.world),
        )
    }

    pub fn game_rules(&self) -> crate::gamerules::GameRules {
        self.time.rules()
    }

    pub fn players(&self) -> Vec<PlayerSnapshot> {
        self.roster.snapshots()
    }

    pub fn has_admission(&self) -> bool {
        self.admission.is_some()
    }

    pub fn max_players(&self) -> usize {
        self.roster.limits.maximum()
    }

    pub fn address(&self) -> SocketAddr {
        self.network.address()
    }

    /// Synchronous operator checkpoint for the host thread. This is never
    /// dispatched by a client command, plugin callback or scheduler worker.
    /// Ticks continue. Each file is independently saved. A newer chunk
    /// revision stays dirty for the next pass.
    pub fn save_all(&self, flush: bool) -> io::Result<()> {
        self.save_with_pearls(flush, PearlSave::All)
    }

    /// SaveAllCommand forces the global save interval but still checks
    /// autosavePearls when selecting suspended pearls for persistence.
    pub fn save_all_console(&self, flush: bool, autosave_pearls: bool) -> io::Result<()> {
        self.save_with_pearls(flush, PearlSave::selected(autosave_pearls))
    }

    fn save_with_pearls(&self, flush: bool, pearls: PearlSave) -> io::Result<()> {
        if crate::scheduler::TickWorld::is_worker() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "cannot save-all on a tick worker",
            ));
        }
        let _disk = self
            .region_save_io
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _pause = self
            .roster
            .checkpoints
            .pause(std::time::Duration::from_secs(10))?;
        self.worlds
            .save(&self.time, pearls)
            .and(self.command_storage.save(&self.directory))?;
        // Store writes already wait for their file syncs. Also commit the
        // directory entries under the disposable root where supported.
        if flush && cfg!(unix) {
            self.worlds.flush_directories()?;
        }
        drop(_pause);
        drop(_disk);
        self.worlds.notify_world_save();
        Ok(())
    }

    pub fn shutdown_requested(&self) -> bool {
        self.functions.commands.stopped()
    }

    pub fn shutdown(self) -> io::Result<()> {
        self.shutdown_with(|| {})
    }

    /// Give the plugin host a final synchronous shutdown context after all
    /// region workers stop, while held worlds are still available for saving.
    pub fn shutdown_with(mut self, after_workers: impl FnOnce()) -> io::Result<()> {
        let watchdog = self.watchdog.stop();
        let functions = self.functions.stop();
        let unloads = self.worlds.start_shutdown();
        let mut result = self
            .network
            .shutdown()
            .and(dimensions::Worlds::join_unloads(unloads))
            .and(functions)
            .and(watchdog);
        result = result.and(self.functions.commands.save_profiles());
        result = result.and(self.worlds.stop_transfers());
        // Gateway pairing can still be waiting on either region's owner.
        for level in self.worlds.active_levels() {
            result = result.and(level.world.finish_gateway_searches());
            result = result.and(level.world.stop_forced_chunks());
            result = result.and(level.world.stop_simulation());
            result = result.and(level.world.stop_streaming());
        }
        for slot in &self.worlds.executors {
            let Some(executor) = slot.lock().unwrap().take() else {
                continue;
            };
            result = result.and(
                executor
                    .shutdown()
                    .map(|_| ())
                    .map_err(|_| io::Error::other("world executor failed")),
            );
        }
        crate::scheduler::TickGuard::with_shutdown(|| {
            if let Some(plugins) = &self.rust_plugins {
                plugins.shutdown();
            }
            after_workers();
            let _save = self
                .region_save_io
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            result
                .and(self.worlds.save(&self.time, PearlSave::All))
                .and(self.worlds.retry_retirement_saves())
                .and(self.command_storage.save(&self.directory))
        })
    }
}

const RESERVATION_DENIED: &str = "World full or name already connected";

enum LoginRoute {
    Direct(transport::Route),
    Forwarded(ForwardedSession, ProxyForwarding),
}

struct AcceptedLogin {
    conn: Connection<transport::Transport>,
    profile: Profile,
    handshake: crate::status::Handshake,
    hostname: String,
}

impl LoginRoute {
    fn new(settings: &PlaySettings) -> io::Result<Self> {
        Ok(match &settings.proxy_forwarding {
            ProxyForwarding::None => Self::Direct(transport::Route::new(settings)?),
            forwarding => Self::Forwarded(
                ForwardedSession::new(settings.threshold)?,
                forwarding.clone(),
            ),
        })
    }

    fn accept(
        &self,
        stream: TcpStream,
        handshake: crate::status::Handshake,
        events: Option<&admission::Listeners>,
    ) -> io::Result<Option<AcceptedLogin>> {
        crate::protocol::online::LoginCookies::during_admission(|| {
            self.authenticate(stream, handshake, events)
        })
    }

    fn authenticate(
        &self,
        stream: TcpStream,
        mut handshake: crate::status::Handshake,
        events: Option<&admission::Listeners>,
    ) -> io::Result<Option<AcceptedLogin>> {
        use crate::protocol::online::HandshakeDecision;
        let bungee = matches!(self, Self::Forwarded(_, ProxyForwarding::BungeeCord));
        let decision = match events {
            Some(events) => (events.handshake)(
                &handshake.raw_host,
                handshake.remote.ip().to_canonical(),
                !bungee,
            )?,
            None => HandshakeDecision::Default,
        };
        let mut hostname = format!("{}:{}", handshake.raw_host, handshake.port);
        let replacement = match decision {
            HandshakeDecision::Default => None,
            HandshakeDecision::Reject(json) => {
                crate::status::send_json(&stream, &json)?;
                return Ok(None);
            }
            HandshakeDecision::Handled(mut replacement) => {
                if let Some(host) = replacement.hostname.take() {
                    // Canvas prepares the virtual host before firing the event.
                    hostname.clone_from(&host);
                    handshake.raw_host = host;
                }
                if let Some(address) = replacement.address {
                    handshake.remote.set_ip(address.to_canonical());
                }
                Some(replacement)
            }
        };
        if (!bungee || replacement.is_some()) && handshake.has_legacy_forwarding() {
            crate::status::send_json(
                &stream,
                r#"{"text":"Unknown data in login hostname, did you forget to enable BungeeCord in spigot.yml?"}"#,
            )?;
            return Ok(None);
        }
        // A handled event replaces legacy parsing only. Never bypass
        // session verification or Velocity's signed query.
        let (connection, profile) = match (self, replacement) {
            (Self::Direct(transport::Route::Local(session)), Some(identity)) => {
                let (connection, profile) = session.accept_handled(stream, identity)?;
                (connection.map_stream(transport::Transport::Local), profile)
            }
            (Self::Direct(transport::Route::Verified(session, verifier)), Some(_)) => {
                let (connection, profile) =
                    session.accept_from(stream, verifier.as_ref(), handshake.remote.ip())?;
                (
                    connection.map_stream(transport::Transport::Encrypted),
                    profile,
                )
            }
            (Self::Direct(route), None) => route.accept(stream)?,
            (Self::Forwarded(session, ProxyForwarding::BungeeCord), Some(identity)) => {
                let (connection, profile) = session.accept_handled(stream, identity)?;
                (connection.map_stream(transport::Transport::Local), profile)
            }
            (Self::Forwarded(session, forwarding), _) => {
                let server_address = match forwarding {
                    ProxyForwarding::BungeeCord => handshake.raw_host.as_str(),
                    _ => handshake.host.as_str(),
                };
                let (connection, forwarded) = session.accept(stream, forwarding, server_address)?;
                handshake.remote.set_ip(forwarded.address.to_canonical());
                if bungee {
                    hostname = forwarded.hostname;
                }
                (
                    connection.map_stream(transport::Transport::Local),
                    forwarded.profile,
                )
            }
        };
        Ok(Some(AcceptedLogin {
            conn: connection,
            profile,
            handshake,
            hostname,
        }))
    }
}

#[derive(Clone, Copy)]
enum AdmissionPhase {
    Login,
    Configuration,
    Play,
}

fn reservation_denial() -> LoginDenial {
    LoginDenial::text(LoginDenialKind::Full, RESERVATION_DENIED)
}

fn unwaived(current: Option<LoginDenial>, waived: &[LoginDenial]) -> Option<LoginDenial> {
    current.filter(|denial| !waived.contains(denial))
}

fn disconnect_admission(
    conn: &mut Connection<transport::Transport>,
    phase: AdmissionPhase,
    denial: LoginDenial,
) -> io::Result<()> {
    if matches!(phase, AdmissionPhase::Login) {
        use crate::chat::serialization::ComponentSerialization;
        let json = match denial.message {
            LoginMessage::Text(reason) => serde_json::json!({ "text": reason }),
            LoginMessage::Component(bytes) => {
                let tag = crate::nbt::read_network(&bytes, Default::default())
                    .map_err(io::Error::other)?;
                let component = ComponentSerialization::from_nbt(&tag).map_err(io::Error::other)?;
                ComponentSerialization::to_json(&component).map_err(io::Error::other)?
            }
        };
        return conn.reject_login(&json.to_string());
    }
    let message = match denial.message {
        LoginMessage::Text(reason) => {
            crate::nbt::write_network(&crate::nbt::Tag::String(reason.into()))
                .map_err(io::Error::other)?
        }
        LoginMessage::Component(bytes) => bytes,
    };
    let packet = match phase {
        AdmissionPhase::Login => unreachable!(),
        AdmissionPhase::Configuration => 2,
        AdmissionPhase::Play => 32,
    };
    conn.send(packet, &message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listener_checks_capacity_before_success_and_after_finish_configuration() -> io::Result<()> {
        use crate::protocol::{put_string, put_varint};

        let directory = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let server = LocalServer::with_settings(
            directory.path(),
            0,
            registry,
            PlaySettings {
                threshold: 64,
                ..Default::default()
            },
        )?;
        let connect = || -> io::Result<Connection<TcpStream>> {
            let socket = TcpStream::connect(server.address())?;
            socket.set_read_timeout(Some(Duration::from_secs(10)))?;
            let mut client = Connection::new(socket);
            let mut handshake = Vec::new();
            put_varint(&mut handshake, VERSION as usize);
            put_string(&mut handshake, "localhost");
            handshake.extend(server.address().port().to_be_bytes());
            put_varint(&mut handshake, 2);
            client.send(0, &handshake)?;
            let mut hello = Vec::new();
            put_string(&mut hello, "AdmissionProbe");
            hello.extend([0; 16]);
            client.send(0, &hello)?;
            Ok(client)
        };

        server.roster.limits.set_maximum(0, false)?;
        let mut denied = connect()?;
        let packet = denied.receive()?;
        assert_eq!(packet.id, 0);
        let json = crate::protocol::read_string(&mut packet.payload.as_slice(), 32767)?;
        let component: serde_json::Value = serde_json::from_str(json).map_err(io::Error::other)?;
        assert_eq!(component["text"], RESERVATION_DENIED);
        drop(denied);

        server.roster.limits.set_maximum(1, false)?;
        let mut client = connect()?;
        assert_eq!(client.receive()?.id, 3);
        client.set_compression(64);
        assert_eq!(client.receive()?.id, 2);
        client.send(3, &[])?;
        loop {
            if client.receive()?.id == 15 {
                break;
            }
        }
        client.send(7, &[0])?;
        loop {
            let packet = client.receive()?;
            match packet.id {
                3 => break,
                4 => client.send(4, &packet.payload)?,
                _ => {}
            }
        }
        server.roster.limits.set_maximum(0, false)?;
        client.send(3, &[])?;
        let packet = client.receive()?;
        assert_eq!(packet.id, 32);
        assert_eq!(
            crate::nbt::read_network(&packet.payload, Default::default()).map_err(io::Error::other)?,
            crate::nbt::Tag::String(RESERVATION_DENIED.into()),
        );
        drop(client);
        server.shutdown()
    }

    #[test]
    fn movement_settings_use_properties_and_spigot_thresholds() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let config = crate::config::CanvasConfig::default();
        let properties = ServerProperties::from_bytes(b"online-mode=false\nallow-flight=true\n")?;
        let load = || PlaySettings::from_config_at(&properties, &config, root.path());
        assert_eq!(load()?.moved_too_quickly_multiplier, 10.);
        assert_eq!(load()?.moved_wrongly_threshold, 0.0625);
        std::fs::write(
            root.path().join("spigot.yml"),
            "settings:\n  moved-too-quickly-multiplier: 3.5\n  moved-wrongly-threshold: 0.125\n",
        )?;
        let settings = load()?;
        assert!(settings.allow_flight);
        assert_eq!(settings.moved_too_quickly_multiplier, 3.5);
        assert_eq!(settings.moved_wrongly_threshold, 0.125);
        Ok(())
    }

    #[test]
    fn configured_login_selects_rustolia_brand_for_canvas_defaults() {
        use crate::config::CanvasConfig;

        let properties = ServerProperties::from_bytes(b"").unwrap();
        let defaults = CanvasConfig::default();
        assert_eq!(
            PlaySettings::from_config(&properties, &defaults)
                .unwrap()
                .brand,
            "Rustolia"
        );
        for name in ["Canvas", "CanvasMC", "cAnVaS", "cAnVaSmC"] {
            let config =
                CanvasConfig::from_yaml(&format!("server-mod-name: {name}\n"), "").unwrap();
            assert_eq!(
                PlaySettings::from_config(&properties, &config)
                    .unwrap()
                    .brand,
                "Rustolia"
            );
        }
    }

    #[test]
    fn configured_login_selects_verification_compression_brand_tick_rate_and_keepalive() {
        let config = crate::config::CanvasConfig::from_yaml(
            "server-mod-name: RustoliaTest
logs:
  log-ender-pearl-rewrite-actions: false
vanilla-fixes:
  mc30391: true
region-scheduler:
  default-tick-rate: 30
  overloaded-log-millis: 37
networking:
  filter-velocity-packet: true
  purpur-alternative-keepalive: true
  alternative-player-list-tick: true
  player-info-send-interval: 17
chat:
  disable-chat-reporting: true
",
            "blocks:
  chests-can-open-with-full-block-above: true
  spawner:
    min-spawn-delay: 11
    max-spawn-delay: 22
    spawn-count: 2
    max-nearby-entities: 3
    required-player-range: 8
    spawn-range: 2
    disable-max-nearby-entities-check: true
    spawned-entities-have-no-collision: true
sleeping:
  sleep-skipping-night: ''
  sleeping-players-percent: '<count> of <total>'
  sleep-not-possible: 'No skip'
  sleep-ignores-nearby-mobs: true
  rain-stops-after-sleep: false
  thunder-stops-after-sleep: false
farming:
  farmland-always-moist: true
  disable-farmland-trampling: true
  disable-leaf-decay: true
  crops-ignore-light-check: true
  sugar-cane-bonemealable: true
  nether-wart-bonemealable: true
cactus-check-survival-before-growth: true
disable-grass-light-checks: true
disable-snow-light-checks: true
redstone:
  disable-signals: true
combat:
  remove-red-death-animation: true
  restore-old-attack-delay-mechanics: true
  critical-hit-multiplier: 1.75
visuals:
  particles:
    disable-new-combat-particles: true
entities:
  entity-collision-mode: NO_COLLISIONS
  item-entities:
    item-entities-immune-to-explosions: true
  experience-orbs-immune-to-explosions: true
  projectiles:
    max-projectile-chunk-loads-per-tick: 7
    max-projectile-chunk-loads-per-projectile-before-removal: 9
    load-chunks: [minecraft:egg]
",
        )
        .unwrap();
        let properties = ServerProperties::from_bytes(
            b"network-compression-threshold=42\nmax-chained-neighbor-updates=17\n",
        )
        .unwrap();
        let settings = PlaySettings::from_config(&properties, &config).unwrap();
        assert!(settings.verifier.is_some());
        assert!(settings.drop_settings.explosion_immune);
        assert!(settings.orb_settings.explosion_immune);
        assert_eq!(settings.threshold, 42);
        assert_eq!(settings.brand, "RustoliaTest");
        assert_eq!(settings.rate.tps(), 30.);
        assert_eq!(settings.overloaded_log_millis, 37);
        assert!(!settings.log_ender_pearl_rewrite_actions);
        assert!(PlaySettings::default().log_ender_pearl_rewrite_actions);
        assert!(settings.filter_velocity_packet);
        assert!(settings.mc30391);
        assert_eq!(settings.projectiles.max_projectile_chunk_loads_per_tick, 7);
        assert_eq!(
            settings
                .projectiles
                .max_projectile_chunk_loads_per_projectile_before_removal,
            9
        );
        assert_eq!(settings.projectiles.load_chunks, ["minecraft:egg"]);
        assert!(settings.combat.remove_red_death_animation);
        assert!(settings.combat.restore_old_attack_delay_mechanics);
        assert_eq!(settings.combat.critical_hit_multiplier, 1.75);
        assert!(settings.visuals.particles.disable_new_combat_particles);
        assert_eq!(
            settings.entity_collision_mode,
            crate::config::EntityCollisionMode::NoCollisions
        );
        assert!(settings.chests_can_open_with_full_block_above);
        assert_eq!(settings.sleeping, config.worlds.sleeping);
        assert_eq!(settings.spawner, config.worlds.blocks.spawner);
        assert_eq!(settings.spawner.min_spawn_delay, 11);
        assert!(settings.spawner.spawned_entities_have_no_collision);
        assert!(settings.spawner.disable_max_nearby_entities_check);
        assert_eq!(settings.farming, config.worlds.farming);
        assert!(settings.farming.farmland_always_moist);
        assert!(settings.farming.disable_farmland_trampling);
        assert!(settings.farming.crops_ignore_light_check);
        assert!(settings.farming.sugar_cane_bonemealable);
        assert!(settings.farming.nether_wart_bonemealable);
        assert!(settings.cactus_check_survival_before_growth);
        assert!(settings.disable_grass_light_checks);
        assert!(settings.disable_snow_light_checks);
        assert!(settings.farming.disable_leaf_decay);
        assert!(settings.disable_signals);
        assert_eq!(settings.max_chained_neighbor_updates, 17);
        assert!(settings.alternative_keepalive);
        assert!(settings.alternative_player_list_tick);
        assert_eq!(settings.player_info_send_interval, 17);
        assert!(settings.disable_chat_reporting);
        let status = StatusResponse::for_population(
            &properties,
            0,
            None,
            None,
            settings.disable_chat_reporting,
            || false,
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_str(status.json().unwrap()).unwrap();
        assert_eq!(json["preventsChatReports"], true);
        assert_eq!(json["enforcesSecureChat"], false);
        assert!(
            !StatusResponse::from_properties(&properties)
                .unwrap()
                .json()
                .unwrap()
                .contains("preventsChatReports")
        );
        let offline = properties
            .with_overrides([("online-mode", "false")])
            .unwrap();
        assert!(
            PlaySettings::from_config(&offline, &config)
                .unwrap()
                .verifier
                .is_none()
        );
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn datapack_milestone_c_live_reload() -> io::Result<()> {
    use crate::datapack::tests::write_pack;
    use crate::player_data::Item;
    use crate::protocol_game::{PacketReader, PositionedAdvancement, WireCodec};
    use std::time::{Duration, Instant};

    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let files = [
        (
            "demo/tags/item/input.json",
            r#"{"values":["minecraft:stick"]}"#,
        ),
        (
            "minecraft/recipe/torch.json",
            r##"{"type":"minecraft:crafting_shaped","pattern":["X"],"key":{"X":"#demo:input"},"result":{"id":"minecraft:apple","count":2}}"##,
        ),
        (
            "demo/recipe/cook.json",
            r##"{"type":"minecraft:smelting","ingredient":"#demo:input","result":{"id":"minecraft:diamond"},"cookingtime":20,"experience":0.5}"##,
        ),
        (
            "demo/recipe/campfire.json",
            r#"{"type":"minecraft:campfire_cooking","ingredient":"minecraft:stick","result":{"id":"minecraft:diamond"},"cookingtime":20}"#,
        ),
        (
            "demo/recipe/cut.json",
            r##"{"type":"minecraft:stonecutting","ingredient":"#demo:input","result":{"id":"minecraft:diamond"}}"##,
        ),
        (
            "demo/recipe/upgrade.json",
            r##"{"type":"minecraft:smithing_transform","template":"minecraft:netherite_upgrade_smithing_template","base":"minecraft:diamond_sword","addition":"#demo:input","result":{"id":"minecraft:iron_sword"}}"##,
        ),
        (
            "demo/predicate/always.json",
            r#"{"condition":"minecraft:random_chance","chance":1}"#,
        ),
        (
            "demo/item_modifier/count.json",
            r#"[{"function":"minecraft:set_count","count":3}]"#,
        ),
        (
            "demo/loot_table/nested/drops.json",
            r#"{"pools":[{"rolls":1,"conditions":[{"condition":"minecraft:reference","name":"demo:always"}],"entries":[{"type":"minecraft:item","name":"minecraft:apple","functions":[{"function":"minecraft:reference","name":"demo:count"}]}]}]}"#,
        ),
        (
            "demo/advancement/nested/task.json",
            r#"{"display":{"title":{"text":"Packed"},"description":"A custom task","icon":{"id":"minecraft:apple"}},"criteria":{"test":{"trigger":"minecraft:impossible"}},"rewards":{"experience":3,"loot":["demo:nested/drops"],"recipes":["minecraft:torch"],"function":"demo:reward"}}"#,
        ),
        (
            "demo/function/load.mcfunction",
            "data merge storage demo:state {loaded:1, args:{value:4}}\nscoreboard objectives add pack_ticks dummy\n",
        ),
        (
            "demo/function/tick.mcfunction",
            "scoreboard players add #clock pack_ticks 1\n",
        ),
        (
            "demo/function/macro.mcfunction",
            "$data merge storage demo:state {macro:$(value)}\n",
        ),
        (
            "demo/function/reward.mcfunction",
            "data merge storage demo:state {rewarded:1}\n",
        ),
        (
            "minecraft/tags/function/load.json",
            r#"{"values":["demo:load"]}"#,
        ),
        (
            "minecraft/tags/function/tick.json",
            r#"{"values":["demo:tick"]}"#,
        ),
    ];
    write_pack(root, "milestone", None, &files)?;
    let mut settings = PlaySettings {
        datapack_management: true,
        automatic_function_tags: true,
        ..PlaySettings::default()
    };
    assets::load(&mut settings, &registry, true)?;
    let server = LocalServer::with_settings(root, 0, registry.clone(), settings)?;
    let state = || server.storage_command("data get storage demo:state");
    assert!(state()?.contains("loaded: 1"));
    server.world_command("function demo:macro with storage demo:state args")?;
    assert!(state()?.contains("macro: 4"));
    server.world_command("function demo:macro with {value:7}")?;
    assert!(state()?.contains("macro: 7"));
    assert!(
        server
            .world_command("function demo:macro with {other:7}")
            .is_err()
    );

    let tables = server.world.recipes.as_deref().unwrap();
    let grid = [Some(Item::new("stick", 1)?), None, None, None];
    let craft = tables.resolve(&grid, &registry)?.unwrap();
    assert_eq!(craft.recipe, "minecraft:torch");
    assert_eq!(craft.result, Item::new("apple", 2)?);
    let input = grid[0].as_ref().unwrap();
    let furnaces = server.world.furnaces().unwrap();
    assert_eq!(
        furnaces
            .recipe(crate::furnace::FurnaceKind::Furnace, input)
            .unwrap()
            .ticks,
        20
    );
    assert_eq!(
        furnaces.campfire_recipe(input).unwrap().output.id,
        "minecraft:diamond"
    );
    assert_eq!(
        server.world.stonecutters.as_ref().unwrap().options(input)[0]
            .result
            .id,
        "minecraft:diamond"
    );
    assert_eq!(
        server
            .world
            .smithing
            .as_ref()
            .unwrap()
            .resolve(
                &Item::new("netherite_upgrade_smithing_template", 1)?,
                &Item::new("diamond_sword", 1)?,
                input,
                &registry,
            )?
            .unwrap()
            .id,
        "minecraft:iron_sword"
    );
    assert_eq!(
        server
            .world
            .roll_datapack_loot("demo:nested/drops")
            .unwrap()?,
        [Item::new("apple", 3)?]
    );
    let advancements = server.advancements().unwrap();
    let definition = advancements.get("demo:nested/task").unwrap();
    let mut reader = PacketReader::new(definition.wire_definition(), None)?;
    let packet = PositionedAdvancement::read(&mut reader)?;
    reader.finish()?;
    assert_eq!(packet.id.as_str(), "demo:nested/task");
    assert_eq!(packet.advancement.requirements, [vec!["test".to_owned()]]);
    assert_eq!(
        definition.function.as_ref().unwrap().to_string(),
        "demo:reward"
    );

    fn wait(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !predicate() {
            assert!(Instant::now() < deadline, "datapack function did not run");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    wait(|| {
        server
            .world_command("scoreboard players get #clock pack_ticks")
            .is_ok()
    });
    write_pack(
        root,
        "milestone",
        None,
        &[
            (
                "demo/function/load.mcfunction",
                "data merge storage demo:state {loaded:2}\n",
            ),
            (
                "minecraft/recipe/torch.json",
                r##"{"type":"minecraft:crafting_shapeless","ingredients":["#demo:input"],"result":{"id":"minecraft:diamond"}}"##,
            ),
        ],
    )?;
    server.world_command("reload")?;
    assert_eq!(
        tables.resolve(&grid, &registry)?.unwrap().result.id,
        "minecraft:diamond"
    );
    wait(|| state().is_ok_and(|text| text.contains("loaded: 2")));
    server.world_command("datapack disable file/milestone")?;
    assert!(tables.resolve(&grid, &registry)?.is_none());
    assert!(
        server
            .advancements()
            .unwrap()
            .get("demo:nested/task")
            .is_none()
    );
    assert!(
        server
            .world
            .roll_datapack_loot("demo:nested/drops")
            .is_none()
    );
    server.shutdown()
}


#[test]
fn canvas_skips_automatic_function_tags_at_start_and_reload() -> io::Result<()> {
    use crate::datapack::tests::write_pack;
    use crate::nbt::Tag;
    use std::time::{Duration, Instant};

    let root = tempfile::tempdir()?;
    write_pack(
        root.path(),
        "lifecycle",
        None,
        &[
            ("demo/function/load.mcfunction", "data merge storage demo:lifecycle {load:1}\n"),
            ("demo/function/tick.mcfunction", "data merge storage demo:lifecycle {tick:1}\n"),
            ("demo/function/manual.mcfunction", "data merge storage demo:lifecycle {manual:1}\n"),
            ("demo/function/scheduled.mcfunction", "data merge storage demo:lifecycle {scheduled:1}\n"),
            ("minecraft/tags/function/load.json", r#"{"values":["demo:load"]}"#),
            ("minecraft/tags/function/tick.json", r#"{"values":["demo:tick"]}"#),
        ],
    )?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings {
        datapack_management: true,
        ..PlaySettings::default()
    };
    let server = LocalServer::with_settings(root.path(), 0, registry, settings)?;
    assert!(server.command_storage("demo:lifecycle")?.get("load").is_none());
    server.world_command("function demo:manual")?;
    server.world_command("reload")?;
    server.world_command("schedule function demo:scheduled 2t")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let values = server.command_storage("demo:lifecycle")?;
        if values.get("scheduled") == Some(&Tag::Int(1)) {
            assert_eq!(values.get("manual"), Some(&Tag::Int(1)));
            assert!(values.get("load").is_none());
            assert!(values.get("tick").is_none());
            break;
        }
        assert!(Instant::now() < deadline, "scheduled function did not run");
        std::thread::sleep(Duration::from_millis(10));
    }
    server.shutdown()
}
