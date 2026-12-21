// SPDX-License-Identifier: GPL-3.0-only
#![forbid(unsafe_code)]
//! Shared plugin lifecycle. Each bridge is scoped to a single plugin instance.
pub mod boss_bar;
pub mod commands;
pub mod entity;
pub mod events;
pub mod inventory;
pub mod pdc;
pub mod permissions;
pub mod player;
pub mod region;
pub mod scheduler;
pub mod scoreboard;
pub mod server;
pub mod services;
pub mod text;
#[doc(hidden)]
pub mod wire;
pub mod world;

#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
pub mod wasm;

#[cfg(any(test, all(feature = "wasm", target_arch = "wasm32")))]
#[path = "wasm/tasks.rs"]
mod wasm_tasks;

use commands::CommandBuilder;
use entity::{EntitySnapshot, EntityState};
use events::EventRegistry;
use inventory::{EquipmentSlot, InventoryView, ItemStack};
use pdc::{NamespacedKey, PdcTarget};
use permissions::PermissionDefault;
use player::{GameMode, PlayerSnapshot};
use player::{PlayerProfile, Workstation};
use region::{ChunkRegion, RegionTickSnapshot, RegionizerConfig, WorldUnloadCallback};
use scheduler::{Schedule, Task, TaskHandle};
use scoreboard::TeamOptions;
use server::{
    DatapackManager, MapView, Recipe, ResourcePack, SchedulerMetrics, ServerConfig, ServicesManager,
};
use std::sync::Arc;
use text::Component;
use world::SpawnCategory;
use world::{BlockPos, BlockState, Location, ParticleOptions, Vector3, WorldInfo};

pub type Result<T = ()> = std::result::Result<T, String>;
pub type Uuid = (u64, u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PotionEffect {
    pub kind: NamespacedKey,
    pub duration_ticks: u32,
    pub amplifier: u8,
    pub ambient: bool,
    pub particles: bool,
    pub icon: bool,
}
impl PotionEffect {
    /// Visible effect with particles and an icon.
    pub fn new(kind: NamespacedKey, duration_ticks: u32, amplifier: u8) -> Self {
        Self {
            kind,
            duration_ticks,
            amplifier,
            ambient: false,
            particles: true,
            icon: true,
        }
    }
}

/// Error returned by `HostBridge` operations a host does not provide.
pub fn unavailable<T>(operation: &str) -> Result<T> {
    Err(format!("unavailable: {operation}"))
}

/// Host operations that default to `unavailable`, so small test bridges only
/// override what they exercise. Native extensions can be added independently
/// of the component ABI.
macro_rules! host_methods {
    ($callback:ident) => {
        $callback! {
            // Server
            create_world(name:&str) -> Uuid;
            reload_data() -> ();
            update_resources() -> ();
            save_players() -> ();
            recipes() -> Vec<Recipe>;
            add_recipe(recipe:Recipe) -> bool;
            remove_recipe(key:&NamespacedKey) -> bool;
            has_recipe(key:&NamespacedKey) -> bool;
            recipes_for(result:&NamespacedKey) -> Vec<Recipe>;
            clear_recipes() -> ();
            reset_recipes() -> ();
            get_map(id:i32) -> Option<MapView>;
            create_map(world:Uuid) -> MapView;
            services_manager() -> Arc<ServicesManager>;
            datapack_manager() -> DatapackManager;
            resource_pack() -> Option<ResourcePack>;
            scheduler_metrics() -> SchedulerMetrics;
            default_gamemode() -> GameMode;
            set_default_gamemode(mode:GameMode) -> ();
            idle_timeout() -> u32;
            set_idle_timeout(minutes:u32) -> ();
            spawn_radius() -> u32;
            set_spawn_radius(radius:u32) -> ();
            motd() -> Component;
            set_motd(message:Component) -> ();
            spigot_config() -> ServerConfig;
            paper_config() -> ServerConfig;
            bukkit_config() -> ServerConfig;
            server_name() -> String;
            bukkit_version() -> String;
            server_version() -> String;
            minecraft_version() -> String;
            online_players() -> Vec<Uuid>;
            worlds() -> Vec<Uuid>;
            dispatch_command(command: &str) -> bool;
            data_folder() -> String;
            plugin_list() -> Vec<PluginMeta>;
            is_owned_by_current_region(world: Uuid, cx: i32, cz: i32) -> bool;
            is_owned_by_current_region_area(world: Uuid, cx: i32, cz: i32, radius: u32) -> bool;
            is_owned_by_current_entity_region(entity: Uuid) -> bool;
            is_global_tick_thread() -> bool;
            region_tps(world: Uuid, cx: i32, cz: i32) -> Option<[f64; 5]>;
            region_mspt(world: Uuid, cx: i32, cz: i32) -> Option<[f64; 5]>;
            global_tps() -> [f64; 5];
            current_tick() -> u64;
            tick_rate() -> f32;
            set_tick_rate(rate: f32) -> ();
            is_frozen() -> bool;
            set_frozen(frozen: bool) -> ();
            step_ticks(ticks: u32) -> bool;
            sprint_ticks(ticks: u32) -> bool;
            run_shutdown_at(world: Uuid, cx: i32, cz: i32, task: Task) -> ();
            unload_world_async(world: Uuid, save: bool, on_complete: WorldUnloadCallback) -> ();
            // Text
            from_mini_message(input: &str) -> Component;
            to_mini_message(value: &Component) -> String;
            from_json(input: &str) -> Component;
            to_json(value: &Component) -> String;
            // Permissions
            is_op(player: Uuid) -> bool;
            register_permission(node: &str, default: PermissionDefault) -> ();
            // Player
            health_scale(player:Uuid) -> f64;
            set_health_scale(player:Uuid,scale:f64) -> ();
            is_health_scaled(player:Uuid) -> bool;
            set_health_scaled(player:Uuid,scaled:bool) -> ();
            send_health_update(player:Uuid) -> ();
            send_op_level(player:Uuid,level:u8) -> ();
            send_map(player:Uuid,map:i32) -> ();
            open_book(player:Uuid,book:&ItemStack) -> ();
            open_sign(player:Uuid,pos:BlockPos,front:bool) -> ();
            open_virtual_sign(player:Uuid,pos:BlockPos,front:bool) -> ();
            open_merchant(player:Uuid,merchant:Uuid,force:bool) -> Option<u64>;
            look_at(player:Uuid,target:Vector3) -> ();
            set_sneaking(player:Uuid,sneaking:bool) -> ();
            set_sprinting(player:Uuid,sprinting:bool) -> ();
            is_sleeping_ignored(player:Uuid) -> bool;
            set_sleeping_ignored(player:Uuid,ignored:bool) -> ();
            idle_duration(player:Uuid) -> std::time::Duration;
            reset_idle_duration(player:Uuid) -> ();
            reset_cooldown(player:Uuid) -> ();
            reset_flying_ticks(player:Uuid) -> ();
            flying_fall_damage(player:Uuid) -> bool;
            set_flying_fall_damage(player:Uuid,enabled:bool) -> ();
            has_seen_win_screen(player:Uuid) -> bool;
            set_has_seen_win_screen(player:Uuid,seen:bool) -> ();
            show_win_screen(player:Uuid) -> ();
            set_player_profile(player:Uuid,profile:PlayerProfile) -> ();
            save_data(player:Uuid) -> ();
            update_commands(player:Uuid) -> ();
            sent_chunks(player:Uuid) -> Vec<(i32,i32)>;
            attack_cooldown(player:Uuid) -> f32;
            can_critical_attack(player:Uuid,target:Uuid) -> bool;
            is_blocking(player:Uuid) -> bool;
            is_deeply_sleeping(player:Uuid) -> bool;
            bed_location(player:Uuid) -> Option<Location>;
            last_death_location(player:Uuid) -> Option<Location>;
            set_last_death_location(player:Uuid,location:Option<Location>) -> ();
            item_on_cursor(player:Uuid) -> Option<ItemStack>;
            set_item_on_cursor(player:Uuid,stack:Option<ItemStack>) -> ();
            starvation_rate(player:Uuid) -> i32;
            set_starvation_rate(player:Uuid,ticks:i32) -> ();
            arrows_stuck(player:Uuid) -> i32;
            set_arrows_stuck(player:Uuid,count:i32) -> ();
            play_hurt_animation(player:Uuid,yaw:f32) -> ();
            swing_hand(player:Uuid,hand:EquipmentSlot) -> ();
            inspect_player(player: Uuid) -> PlayerSnapshot;
            send_action_bar(player: Uuid, message: Component) -> ();
            send_title(player: Uuid, title: Component, subtitle: Component) -> ();
            send_title_times(player: Uuid, fade_in: u32, stay: u32, fade_out: u32) -> ();
            clear_title(player: Uuid) -> ();
            kick_player(player: Uuid, reason: Component) -> ();
            perform_command(player: Uuid, command: &str) -> bool;
            teleport_player_async(player: Uuid, target: Location, on_complete: Option<Task>) -> ();
            play_player_sound(player: Uuid, sound: &NamespacedKey, volume: f32, pitch: f32) -> ();
            play_player_sound_in(
                player: Uuid,
                sound: &NamespacedKey,
                category: &str,
                volume: f32,
                pitch: f32
            ) -> ();
            stop_player_sound(player: Uuid, sound: Option<&NamespacedKey>, category: Option<&str>) -> ();
            set_game_mode(player: Uuid, mode: GameMode) -> ();
            set_health(player: Uuid, health: f32) -> ();
            set_food(player: Uuid, food: u32, saturation: f32) -> ();
            set_exp(player: Uuid, level: u32, progress: f32, total: u32) -> ();
            add_potion_effect(player: Uuid, effect: &PotionEffect) -> ();
            remove_potion_effect(player: Uuid, kind: &NamespacedKey) -> ();
            clear_potion_effects(player: Uuid) -> ();
            set_allow_flight(player: Uuid, allow: bool) -> ();
            set_flying(player: Uuid, flying: bool) -> ();
            hide_player(viewer: Uuid, target: Uuid) -> ();
            show_player(viewer: Uuid, target: Uuid) -> ();
            get_item_cooldown(player: Uuid, item: &NamespacedKey) -> u32;
            set_item_cooldown(player: Uuid, item: &NamespacedKey, ticks: u32) -> ();
            set_compass_target(player: Uuid, world: Uuid, pos: BlockPos) -> ();
            kill_player(player: Uuid, source: &str) -> ();
            set_listed(viewer: Uuid, target: Uuid, listed: bool) -> ();
            damage_player(player: Uuid, amount: f32, source: &str) -> ();
            send_block_change(player: Uuid, state: &BlockState) -> ();
            send_multi_block_change(player: Uuid, states: &[BlockState]) -> ();
            // Inventory and menus
            inspect_inventory(inventory: u64) -> InventoryView;
            get_slot(inventory: u64, slot: u32) -> Option<ItemStack>;
            set_slot(inventory: u64, slot: u32, stack: Option<&ItemStack>) -> ();
            open_menu(player: Uuid, title: Component, rows: u8, items: &[(u32, ItemStack)]) -> u64;
            close_menu(player: Uuid) -> ();
            // World
            spawn_limit(world:Uuid,category:SpawnCategory) -> i32;
            set_spawn_limit(world:Uuid,category:SpawnCategory,value:i32) -> ();
            ticks_per_spawn(world:Uuid,category:SpawnCategory) -> i32;
            set_ticks_per_spawn(world:Uuid,category:SpawnCategory,value:i32) -> ();
            set_spawn_flags(world:Uuid,monsters:bool,animals:bool) -> ();
            set_allow_monster_spawning(world:Uuid,allow:bool) -> ();
            set_hardcore(world:Uuid,hardcore:bool) -> ();
            set_keep_spawn_in_memory(world:Uuid,keep:bool) -> ();
            is_chunk_in_use(world:Uuid,cx:i32,cz:i32) -> bool;
            refresh_chunk(world:Uuid,cx:i32,cz:i32) -> bool;
            unload_chunk_request(world:Uuid,cx:i32,cz:i32) -> bool;
            locate_nearest_structure(world:Uuid,origin:BlockPos,kind:&NamespacedKey,radius:u32,unexplored:bool) -> Option<BlockPos>;
            locate_nearest_biome(world:Uuid,origin:BlockPos,kind:&NamespacedKey,radius:u32) -> Option<BlockPos>;
            locate_nearest_poi(world:Uuid,origin:BlockPos,kind:&NamespacedKey,radius:u32) -> Option<BlockPos>;
            locate_nearest_raid(world:Uuid,origin:BlockPos,radius:u32) -> Option<BlockPos>;
            find_lightning_rod(world:Uuid,origin:BlockPos) -> Option<BlockPos>;
            find_lightning_target(world:Uuid,origin:BlockPos) -> Option<BlockPos>;
            spawn_arrow(world:Uuid,pos:Vector3,direction:Vector3,speed:f32,spread:f32) -> Uuid;
            spawn_falling_block(world:Uuid,pos:Vector3,block:&BlockState) -> Uuid;
            generate_tree(world:Uuid,pos:BlockPos,kind:&NamespacedKey) -> bool;
            world_border_set_warning_time(world:Uuid,seconds:i32) -> ();
            world_info(world: Uuid) -> WorldInfo;
            regionizer_config(world: Uuid) -> RegionizerConfig;
            region_at(world: Uuid, cx: i32, cz: i32) -> Option<RegionTickSnapshot>;
            all_regions(world: Uuid) -> Vec<RegionTickSnapshot>;
            chunk_region(world: Uuid, region_id: u64) -> Option<ChunkRegion>;
            propagate_save_all(world: Uuid, cx: i32, cz: i32, flush: bool) -> ();
            is_chunk_loaded(world: Uuid, cx: i32, cz: i32) -> bool;
            is_chunk_generated(world: Uuid, cx: i32, cz: i32) -> bool;
            is_slime_chunk(world: Uuid, cx: i32, cz: i32) -> bool;
            chunk_count(world: Uuid) -> usize;
            entity_count(world: Uuid) -> usize;
            save_world(world: Uuid) -> ();
            set_blocks(world: Uuid, states: &[BlockState], physics: bool) -> u32;
            get_highest_block_y(world: Uuid, x: i32, z: i32) -> i32;
            spawn_entity(world: Uuid, pos: Vector3, kind: &NamespacedKey) -> Uuid;
            drop_item(world: Uuid, pos: Vector3, stack: &ItemStack) -> Uuid;
            play_world_sound(
                world: Uuid,
                pos: Vector3,
                sound: &NamespacedKey,
                volume: f32,
                pitch: f32
            ) -> ();
            spawn_particle(world: Uuid, pos: Vector3, kind: &NamespacedKey, count: u32) -> ();
            spawn_particle_styled(world: Uuid, pos: Vector3, kind: &NamespacedKey, count: u32, options: &ParticleOptions) -> ();
            // Entity
            inspect_entity(entity: Uuid) -> EntitySnapshot;
            entity_state(entity: Uuid) -> EntityState;
            set_living_entity_health(entity: Uuid, health: f32) -> ();
            set_entity_velocity(entity: Uuid, velocity: Vector3) -> ();
            set_entity_custom_name(entity: Uuid, name: Option<Component>) -> ();
            teleport_entity_async(entity: Uuid, target: Location, on_complete: Option<Task>) -> ();
            remove_entity(entity: Uuid) -> ();
            // Boss bars
            update_boss_bar(id: &str, title: Component, progress: f32, color: &str) -> ();
            update_boss_bar_styled(
                id: &str,
                title: Component,
                progress: f32,
                color: &str,
                overlay: &str
            ) -> ();
            show_boss_bar(id: &str, player: Uuid) -> ();
            hide_boss_bar(id: &str, player: Uuid) -> ();
            remove_boss_bar(id: &str) -> ();
            // Scoreboards
            scoreboard_snapshot(board:&str) -> scoreboard::BoardSnapshot;
            register_scoreboard_objective(board:&str,objective:&scoreboard::Objective) -> ();
            register_scoreboard_team(board:&str,name:&str) -> ();
            clear_scoreboard_slot(board:&str,slot:&str) -> ();
            reset_scoreboard_scores(board:&str,entry:&str) -> ();
            plugin_channel(channel:&str,incoming:bool,register:bool) -> ();
            send_plugin_message(player:Uuid,channel:&str,data:&[u8]) -> ();
            open_workstation(player:Uuid,kind:Workstation,at:Option<Location>,force:bool) -> Option<u64>;
            player_permissions(player:Uuid) -> Arc<std::sync::Mutex<permissions::PermissibleBase>>;
            assign_scoreboard(player: Uuid, board: &str) -> ();
            set_scoreboard_objective(board: &str, name: &str, title: Component) -> ();
            set_scoreboard_display_slot(board: &str, objective: &str, slot: &str) -> ();
            set_score(board: &str, objective: &str, entry: &str, score: i32) -> ();
            reset_score(board: &str, objective: &str, entry: &str) -> ();
            clear_objective(board: &str, objective: &str) -> ();
            set_scoreboard_team(board: &str, name: &str, members: &[String]) -> ();
            configure_scoreboard_team(
                board: &str,
                name: &str,
                options: &TeamOptions,
                members: &[String]
            ) -> ();
            remove_scoreboard(board: &str) -> ();
        }
    };
}
macro_rules! unavailable_defaults {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(
            #[allow(unused_variables, clippy::wrong_self_convention)]
            fn $name(&self $(, $arg: $ty)*) -> Result<$ret> {
                unavailable(stringify!($name))
            }
        )*
    };
}
macro_rules! context_delegates {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(
            #[allow(clippy::wrong_self_convention)]
            pub fn $name(&self $(, $arg: $ty)*) -> Result<$ret> {
                self.0.$name($($arg),*)
            }
        )*
    };
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginMeta {
    pub name: String,
    pub version: String,
    pub api_version: String,
    pub authors: Vec<String>,
    pub description: String,
    pub depend: Vec<String>,
    pub soft_depend: Vec<String>,
    pub load_before: Vec<String>,
    pub folia_supported: bool,
}

pub trait RustoliaPlugin {
    fn metadata(&self) -> PluginMeta;
    fn on_load(&mut self, _ctx: &PluginContext) -> Result {
        Ok(())
    }
    fn on_enable(&mut self, _ctx: &PluginContext) -> Result {
        Ok(())
    }
    fn on_disable(&mut self, _ctx: &PluginContext) {}
}

/// Enqueue without invoking callbacks inline. Revoke registrations on unload.
/// World and player operations must check ownership on every call.
pub trait HostBridge: Send + Sync {
    fn schedule(&self, request: Schedule, task: Task, retired: Option<Task>) -> Result<TaskHandle>;
    fn register_command(&self, command: CommandBuilder) -> Result;
    fn register_events(&self, events: EventRegistry) -> Result;
    fn broadcast(&self, message: Component);
    fn send_message(&self, player: Uuid, message: Component) -> Result;
    fn log(&self, message: &str);
    fn log_trace(&self, message: &str) {
        self.log(message)
    }
    fn log_debug(&self, message: &str) {
        self.log(message)
    }
    fn log_warn(&self, message: &str) {
        self.log(message)
    }
    fn log_error(&self, message: &str) {
        self.log(message)
    }

    fn has_permission(&self, player: Uuid, node: &str) -> bool;
    fn get_block(&self, world: Uuid, pos: world::BlockPos) -> Result<world::BlockState>;
    fn set_block(&self, _world: Uuid, _state: world::BlockState, _physics: bool) -> Result {
        Err("block edits unavailable".into())
    }
    fn player_data(&self, player: Uuid, key: &pdc::NamespacedKey) -> Result<Option<pdc::Value>>;
    fn set_player_data(&self, player: Uuid, key: &pdc::NamespacedKey, value: pdc::Value) -> Result;

    /// Player targets fall back to `player_data`. Other targets need a host
    /// implementation.
    fn pdc_get(&self, target: &PdcTarget, key: &NamespacedKey) -> Result<Option<pdc::Value>> {
        match target {
            PdcTarget::Player(id) => self.player_data(*id, key),
            _ => unavailable("pdc_get"),
        }
    }
    fn pdc_set(&self, target: &PdcTarget, key: &NamespacedKey, value: pdc::Value) -> Result {
        match target {
            PdcTarget::Player(id) => self.set_player_data(*id, key, value),
            _ => unavailable("pdc_set"),
        }
    }
    fn pdc_has(&self, target: &PdcTarget, key: &NamespacedKey) -> Result<bool> {
        self.pdc_get(target, key).map(|value| value.is_some())
    }
    #[allow(unused_variables)]
    fn pdc_remove(&self, target: &PdcTarget, key: &NamespacedKey) -> Result {
        unavailable("pdc_remove")
    }
    #[allow(unused_variables)]
    fn pdc_keys(&self, target: &PdcTarget) -> Result<Vec<NamespacedKey>> {
        unavailable("pdc_keys")
    }

    host_methods!(unavailable_defaults);
}

#[derive(Clone)]
pub struct PluginContext(pub Arc<dyn HostBridge>);
impl PluginContext {
    pub fn global(&self) -> scheduler::GlobalRegionScheduler<'_> {
        scheduler::GlobalRegionScheduler(self.0.as_ref())
    }
    pub fn region(&self) -> scheduler::RegionScheduler<'_> {
        scheduler::RegionScheduler(self.0.as_ref())
    }
    pub fn entity(&self) -> scheduler::EntityScheduler<'_> {
        scheduler::EntityScheduler(self.0.as_ref())
    }
    pub fn asynchronous(&self) -> scheduler::AsyncScheduler<'_> {
        scheduler::AsyncScheduler(self.0.as_ref())
    }
    pub fn log_trace(&self, message: &str) {
        self.0.log_trace(message)
    }
    pub fn log_debug(&self, message: &str) {
        self.0.log_debug(message)
    }
    pub fn log_warn(&self, message: &str) {
        self.0.log_warn(message)
    }
    pub fn log_error(&self, message: &str) {
        self.0.log_error(message)
    }
    pub fn server(&self) -> server::Server<'_> {
        server::Server(self.0.as_ref())
    }
    pub fn register_command(&self, command: CommandBuilder) -> Result {
        self.0.register_command(command)
    }
    pub fn register_events(&self, events: EventRegistry) -> Result {
        self.0.register_events(events)
    }
    pub fn broadcast(&self, message: Component) {
        self.0.broadcast(message)
    }
    pub fn send_message(&self, player: Uuid, message: Component) -> Result {
        self.0.send_message(player, message)
    }
    pub fn has_permission(&self, player: Uuid, node: &str) -> bool {
        self.0.has_permission(player, node)
    }
    pub fn get_block(&self, world: Uuid, pos: BlockPos) -> Result<BlockState> {
        self.0.get_block(world, pos)
    }
    pub fn set_block(&self, world: Uuid, state: BlockState, physics: bool) -> Result {
        self.0.set_block(world, state, physics)
    }
    pub fn pdc_get(&self, target: &PdcTarget, key: &NamespacedKey) -> Result<Option<pdc::Value>> {
        self.0.pdc_get(target, key)
    }
    pub fn pdc_set(&self, target: &PdcTarget, key: &NamespacedKey, value: pdc::Value) -> Result {
        self.0.pdc_set(target, key, value)
    }
    pub fn pdc_has(&self, target: &PdcTarget, key: &NamespacedKey) -> Result<bool> {
        self.0.pdc_has(target, key)
    }
    pub fn pdc_remove(&self, target: &PdcTarget, key: &NamespacedKey) -> Result {
        self.0.pdc_remove(target, key)
    }
    pub fn pdc_keys(&self, target: &PdcTarget) -> Result<Vec<NamespacedKey>> {
        self.0.pdc_keys(target)
    }

    host_methods!(context_delegates);
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32")))]
#[macro_export]
macro_rules! register_plugin {
    ($plugin:ty) => {
        pub fn create_plugin() -> $plugin {
            <$plugin>::default()
        }
    };
}

#[cfg(test)]
mod bridge_tests;
