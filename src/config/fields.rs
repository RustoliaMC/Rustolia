//! Field names and defaults from GlobalConfiguration and WorldConfig in
//! canvas-server/src/main/java/io/canvasmc/canvas. The Java differential
//! compares every serialized field, including fields with no validator.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GuardSeverity {
    Silent,
    Log,
    Throw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FluidPostProcessingMode {
    Vanilla,
    Disabled,
    Filtered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EntityCollisionMode {
    Vanilla,
    OnlyPushablePlayersLarge,
    OnlyPushablePlayersSmall,
    NoCollisions,
}

macro_rules! section {
    ($name:ident { $($field:ident: $ty:ty = $value:expr,)* }) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all="kebab-case")]
        pub struct $name {
            $(pub $field: $ty,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $value,)* }
            }
        }
    };
}

section!(ServerConfig {
    region_scheduler: RegionScheduler = RegionScheduler::default(),
    chunk_system: ChunkSystem = ChunkSystem::default(),
    vanilla_fixes: VanillaFixes = VanillaFixes::default(),
    networking: Networking = Networking::default(),
    server_mod_name: String = "Canvas".into(),
    display_world_load_screen_for_cross_region_transfers: bool = true,
    cache_minecraft2_bukkit_entity_type_conversion: bool = true,
    tile_entity_snapshot_creation: bool = false,
    purpur_containers: PurpurContainers = PurpurContainers::default(),
    blacklist_non_player_entities_from_entering_nether_portals: bool = false,
    blacklist_non_player_entities_from_entering_end_portals: bool = false,
    blacklist_non_player_entities_from_entering_gateway_portals: bool = false,
    chat: Chat = Chat::default(),
    logs: Logs = Logs::default(),
    enchant_command: EnchantCommand = EnchantCommand::default(),
    disable_locator_bar_in_all_worlds: bool = false,
    autosave: Autosave = Autosave::default(),
});

section!(RegionScheduler {
    affinity_scheduler: AffinityScheduler = AffinityScheduler::default(),
    overloaded_log_millis: i64 = 5000,
    default_tick_rate: f32 = 20.0,
    guard_severity: GuardSeverity = GuardSeverity::Throw,
    prevent_excessive_velocity_move_out_of_region: bool = false,
});

section!(AffinityScheduler {
    steal_threshold_millis: i64 = 3,
    run_tasks_buffer_millis: f64 = 0.08,
    tick_region_affinity: Vec<i32> = Vec::new(),
    enable_affinity_scheduler_cpu_affinity: bool = false,
});

section!(ChunkSystem {
    fluid_post_processing_algorithm: FluidPostProcessingMode = FluidPostProcessingMode::Vanilla,
    optimize_treasure_map_locating: bool = false,
});

section!(VanillaFixes {
    mc261810: bool = false,
    mc223153: bool = false,
    mc200418: bool = false,
    mc94054: bool = false,
    mc245394: bool = false,
    mc227337: bool = false,
    mc221257: bool = false,
    mc206922: bool = false,
    mc155509: bool = false,
    mc132878: bool = false,
    mc121706: bool = false,
    mc119754: bool = false,
    mc100991: bool = false,
    mc30391: bool = false,
    mc183990: bool = false,
    mc136249: bool = false,
});

section!(Networking {
    filter_velocity_packet: bool = false,
    strip_lore_from_entity_items: bool = false,
    alternative_player_list_tick: bool = false,
    player_info_send_interval: i32 = 600,
    purpur_alternative_keepalive: bool = false,
    flush_location_while_knockback: bool = false,
});

section!(PurpurContainers {
    barrel_rows: i32 = 3,
    ender_chest_six_rows: bool = false,
    ender_chest_permission_rows: bool = false,
    ender_chest_persist_hidden_rows: bool = true,
});

section!(Chat {
    disable_chat_reporting: bool = false,
    disable_chat_verification_order: bool = false,
});

section!(Logs {
    enable_log_cleaner: bool = false,
    cleaner_time_span: String = "30d".into(),
    log_ender_pearl_rewrite_actions: bool = true,
});

section!(EnchantCommand {
    uncap_max_level: bool = false,
    allow_enchants_on_unsupported_items: bool = false,
    allow_enchanting_with_incompatible_enchants: bool = false,
});

section!(Autosave {
    autosave_frequency: String = "5m".into(),
    autosave_scoreboards: bool = true,
    autosave_stopwatches: bool = true,
    autosave_pearls: bool = true,
    autosave_custom_boss_events: bool = true,
    autosave_time: bool = true,
    autosave_maps: bool = true,
    autosave_command_storage: bool = true,
    autosave_weather: bool = true,
    autosave_gamerules: bool = true,
    autosave_players: bool = true,
});

section!(WorldConfig {
    region_bars: RegionBars = RegionBars::default(),
    visuals: Visuals = Visuals::default(),
    chain_end_crystal_explosions: bool = false,
    disable_snow_light_checks: bool = false,
    disable_grass_light_checks: bool = false,
    farming: Farming = Farming::default(),
    entities: Entities = Entities::default(),
    combat: Combat = Combat::default(),
    blocks: Blocks = Blocks::default(),
    waypoint_update_scale: f64 = 4000.0,
    disable_criterion_trigger: bool = false,
    cactus_check_survival_before_growth: bool = false,
    enable_suffocation_optimization: bool = false,
    redstone: Redstone = Redstone::default(),
    sleeping: Sleeping = Sleeping::default(),
});

section!(RegionBars {
    enable_tps_bar: bool = true,
    tps_bar_format: String = "<gradient:blue:aqua><b>TPS:</b></gradient> <tps>  <dark_gray>-</dark_gray>  <gradient:blue:aqua><b>MSPT:</b></gradient> <mspt>  <dark_gray>-</dark_gray>  <gradient:blue:aqua><b>Util:</b></gradient> <util>  <dark_gray>-</dark_gray>  <gradient:blue:aqua><b>Players:</b></gradient> <players>".into(),
    enable_ram_bar: bool = true,
    ram_bar_format: String = "<gradient:green:dark_green><b>RAM:</b></gradient> <used>/<xmx> <dark_gray>(</dark_gray><percent><dark_gray>%)</dark_gray>".into(),
});

section!(Visuals {
    hide_flames_on_entities_with_fire_resistance: bool = false,
    hide_flames_on_entities_with_invisibility: bool = false,
    particles: Particles = Particles::default(),
    dont_track_players_in_entity_tracking: bool = false,
});

section!(Particles {
    disable_sprint_particles: bool = false,
    disable_fall_particles: bool = false,
    disable_death_particles: bool = false,
    disable_effect_particles: bool = false,
    disable_water_splash_particles: bool = false,
    disable_bubble_column_particles: bool = false,
    disable_new_combat_particles: bool = false,
});

section!(Farming {
    farmland_always_moist: bool = false,
    disable_leaf_decay: bool = false,
    crops_ignore_light_check: bool = false,
    disable_farmland_trampling: bool = false,
    sugar_cane_bonemealable: bool = false,
    nether_wart_bonemealable: bool = false,
});

section!(Entities {
    fast_orbs: bool = false,
    item_entities: ItemEntities = ItemEntities::default(),
    entity_collision_mode: EntityCollisionMode = EntityCollisionMode::Vanilla,
    projectiles: Projectiles = Projectiles::default(),
    ranged_attack_mob_uncertainty_base_value: i32 = 14,
    villagers: Villagers = Villagers::default(),
    experience_orbs_are_fire_resistant: bool = false,
    experience_orbs_immune_to_explosions: bool = false,
});

section!(ItemEntities {
    item_entities_immune_to_explosions: bool = false,
    item_entities_immune_to_lightning: bool = false,
    item_entity_velocity_on_death_factor: f64 = 1.0,
    item_entities_wait_two_seconds_for_merge_check_always: bool = false,
});

section!(Projectiles {
    max_projectile_chunk_loads_per_tick: i32 = 10,
    max_projectile_chunk_loads_per_projectile_before_removal: i32 = 10,
    load_chunks: Vec<String> = Vec::new(),
    cross_region_redirectable_projectile_deflection: bool = false,
});

section!(Villagers {
    villager_acquire_poi_tasks_load_chunks: bool = true,
    reduce_job_site_poi_search_range: bool = false,
    reduce_home_poi_search_range: bool = false,
    reduce_meeting_point_poi_search_range: bool = false,
});

section!(Combat {
    restore_old_attack_delay_mechanics: bool = false,
    imitate_sword_blocking: bool = false,
    mace: Mace = Mace::default(),
    disable_sweeping_edge: bool = false,
    disable_crits_while_sprinting: bool = false,
    allow_fishing_rods_to_pull_entities: bool = true,
    critical_hit_multiplier: f32 = 1.5,
    remove_red_death_animation: bool = false,
    use_legacy_blast_protection: bool = false,
    snowball_can_knockback_players: bool = false,
    egg_can_knockback_players: bool = false,
});

section!(Mace {
    ignore_fall_distance: bool = false,
    fall_distance_limit: f64 = -1.0,
});

section!(Blocks {
    chests_can_open_with_full_block_above: bool = false,
    full_chiseled_book_shelves_count_as_valid_enchant_power_sources: bool = false,
    spawner: Spawner = Spawner::default(),
});

section!(Spawner {
    min_spawn_delay: i32 = 200,
    max_spawn_delay: i32 = 800,
    spawn_count: i32 = 4,
    max_nearby_entities: i32 = 6,
    required_player_range: i32 = 16,
    spawn_range: i32 = 4,
    disable_max_nearby_entities_check: bool = false,
    spawned_entities_have_no_collision: bool = false,
});

section!(Redstone {
    disable_signals: bool = false,
});

section!(Sleeping {
    sleep_skipping_night: String = "default".into(),
    sleeping_players_percent: String = "default".into(),
    sleep_not_possible: String = "default".into(),
    sleep_ignores_nearby_mobs: bool = false,
    rain_stops_after_sleep: bool = true,
    thunder_stops_after_sleep: bool = true,
});
