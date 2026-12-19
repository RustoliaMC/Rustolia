// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    HostBridge, PluginMeta, Result, Uuid,
    region::{RegionThreadingTickManager, ServerShutdownHandler, WorldUnloadCallback},
    text::Component,
};
pub struct Server<'a>(pub &'a dyn HostBridge);
impl Server<'_> {
    pub fn broadcast(&self, message: Component) {
        self.0.broadcast(message)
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
    pub fn trace(&self, message: &str) {
        self.log_trace(message)
    }
    pub fn debug(&self, message: &str) {
        self.log_debug(message)
    }
    pub fn warn(&self, message: &str) {
        self.log_warn(message)
    }
    pub fn error(&self, message: &str) {
        self.log_error(message)
    }
    pub fn info(&self, message: &str) {
        self.0.log(message)
    }
    pub fn name(&self) -> Result<String> {
        self.0.server_name()
    }
    pub fn version(&self) -> Result<String> {
        self.0.server_version()
    }
    pub fn minecraft_version(&self) -> Result<String> {
        self.0.minecraft_version()
    }
    pub fn online_players(&self) -> Result<Vec<Uuid>> {
        self.0.online_players()
    }
    pub fn worlds(&self) -> Result<Vec<Uuid>> {
        self.0.worlds()
    }
    pub fn dispatch_command(&self, command: &str) -> Result<bool> {
        self.0.dispatch_command(command)
    }
    pub fn data_folder(&self) -> Result<String> {
        self.0.data_folder()
    }
    pub fn plugins(&self) -> Result<Vec<PluginMeta>> {
        self.0.plugin_list()
    }

    pub fn is_owned_by_current_region(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        self.0.is_owned_by_current_region(world, cx, cz)
    }

    pub fn is_owned_by_current_region_area(
        &self,
        world: Uuid,
        cx: i32,
        cz: i32,
        radius: u32,
    ) -> Result<bool> {
        self.0
            .is_owned_by_current_region_area(world, cx, cz, radius)
    }

    pub fn is_owned_by_current_entity_region(&self, entity: Uuid) -> Result<bool> {
        self.0.is_owned_by_current_entity_region(entity)
    }

    pub fn is_global_tick_thread(&self) -> Result<bool> {
        self.0.is_global_tick_thread()
    }

    pub fn region_tps(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<[f64; 5]>> {
        self.0.region_tps(world, cx, cz)
    }

    pub fn region_mspt(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<[f64; 5]>> {
        self.0.region_mspt(world, cx, cz)
    }

    pub fn global_tps(&self) -> Result<[f64; 5]> {
        self.0.global_tps()
    }

    pub fn current_tick(&self) -> Result<u64> {
        self.0.current_tick()
    }

    pub fn tick_manager(&self) -> RegionThreadingTickManager<'_> {
        RegionThreadingTickManager(self.0)
    }

    pub fn shutdown_handler(&self) -> ServerShutdownHandler<'_> {
        ServerShutdownHandler(self.0)
    }

    pub fn unload_world_async(
        &self,
        world: Uuid,
        save: bool,
        on_complete: WorldUnloadCallback,
    ) -> Result {
        self.0.unload_world_async(world, save, on_complete)
    }
}

use crate::{
    inventory::{Inventory, ItemStack},
    pdc::NamespacedKey,
    player::GameMode,
};
use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
    sync::{Arc, RwLock},
};

#[derive(Clone, Debug)]
pub struct Recipe {
    pub key: NamespacedKey,
    pub ingredients: Vec<NamespacedKey>,
    pub result: ItemStack,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapView {
    pub id: i32,
    pub world: Uuid,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourcePack {
    pub id: Uuid,
    pub url: String,
    pub hash: String,
    pub required: bool,
    pub prompt: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DatapackManager {
    pub enabled: Vec<String>,
    pub disabled: Vec<String>,
}
impl DatapackManager {
    pub fn enabled_packs(&self) -> &[String] {
        &self.enabled
    }
    pub fn disabled_packs(&self) -> &[String] {
        &self.disabled
    }
    pub fn available_packs(&self) -> Vec<String> {
        self.enabled.iter().chain(&self.disabled).cloned().collect()
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchedulerMetrics {
    pub active_tasks: u64,
    pub pending_tasks: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerVersionInfo {
    pub server_name: String,
    pub minecraft_version: String,
    pub bukkit_version: String,
}
/// Raw configuration text, preserving all YAML sections and nested keys.
pub type ServerConfig = String;

#[derive(Default)]
pub struct ServicesManager(RwLock<BTreeMap<TypeId, Arc<dyn Any + Send + Sync>>>);
impl ServicesManager {
    pub fn register<T: Any + Send + Sync>(&self, service: Arc<T>) -> Option<Arc<T>> {
        let previous = self.0.write().unwrap().insert(TypeId::of::<T>(), service);
        previous?.downcast().ok()
    }
    pub fn load<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.0
            .read()
            .unwrap()
            .get(&TypeId::of::<T>())?
            .clone()
            .downcast()
            .ok()
    }
    pub fn unregister<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.0
            .write()
            .unwrap()
            .remove(&TypeId::of::<T>())?
            .downcast()
            .ok()
    }
    pub fn clear(&self) {
        let removed = std::mem::take(&mut *self.0.write().unwrap());
        drop(removed);
    }
}

pub struct PluginMessenger<'a>(&'a dyn HostBridge);
impl PluginMessenger<'_> {
    pub fn register_incoming_plugin_channel(&self, channel: &str) -> Result {
        self.0.plugin_channel(channel, true, true)
    }
    pub fn register_outgoing_plugin_channel(&self, channel: &str) -> Result {
        self.0.plugin_channel(channel, false, true)
    }
    pub fn unregister_incoming_plugin_channel(&self, channel: &str) -> Result {
        self.0.plugin_channel(channel, true, false)
    }
    pub fn unregister_outgoing_plugin_channel(&self, channel: &str) -> Result {
        self.0.plugin_channel(channel, false, false)
    }
    pub fn send_plugin_message(&self, player: Uuid, channel: &str, data: &[u8]) -> Result {
        self.0.send_plugin_message(player, channel, data)
    }
}
impl Server<'_> {
    pub fn messenger(&self) -> PluginMessenger<'_> {
        PluginMessenger(self.0)
    }
    pub fn server_name(&self) -> Result<String> {
        self.name()
    }
    pub fn bukkit_version(&self) -> Result<String> {
        self.0.bukkit_version()
    }
    pub fn server_version_info(&self) -> Result<ServerVersionInfo> {
        Ok(ServerVersionInfo {
            server_name: self.name()?,
            minecraft_version: self.minecraft_version()?,
            bukkit_version: self.bukkit_version()?,
        })
    }
    pub fn broadcast_filtered(
        &self,
        message: Component,
        mut filter: impl FnMut(Uuid) -> bool,
    ) -> Result<usize> {
        let mut delivered = 0;
        for player in self.online_players()?.into_iter().filter(|p| filter(*p)) {
            self.0.send_message(player, message.clone())?;
            delivered += 1;
        }
        Ok(delivered)
    }
    pub fn broadcast_permission(&self, message: Component, permission: &str) -> Result<usize> {
        self.broadcast_filtered(message, |id| self.0.has_permission(id, permission))
    }
    pub fn create_inventory(&self, size: usize) -> Result<Inventory> {
        if !(9..=54).contains(&size) || !size.is_multiple_of(9) {
            return Err("inventory size must be 1 to 6 rows of 9".into());
        }
        Ok(Inventory(vec![None; size]))
    }
    pub fn active_tasks(&self) -> Result<u64> {
        Ok(self.scheduler_metrics()?.active_tasks)
    }
    pub fn pending_tasks(&self) -> Result<u64> {
        Ok(self.scheduler_metrics()?.pending_tasks)
    }
    pub fn resource_pack_url(&self) -> Result<Option<String>> {
        Ok(self.resource_pack()?.map(|p| p.url))
    }
    pub fn resource_pack_hash(&self) -> Result<Option<String>> {
        Ok(self.resource_pack()?.map(|p| p.hash))
    }
    pub fn resource_pack_prompt(&self) -> Result<Option<String>> {
        Ok(self.resource_pack()?.and_then(|p| p.prompt))
    }
    pub fn is_resource_pack_required(&self) -> Result<bool> {
        Ok(self.resource_pack()?.is_some_and(|p| p.required))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn services_are_typed_and_replaceable() {
        let services = ServicesManager::default();
        assert!(services.register(Arc::new(1u32)).is_none());
        assert_eq!(*services.register(Arc::new(2u32)).unwrap(), 1);
        assert!(services.load::<i32>().is_none());
        assert_eq!(*services.load::<u32>().unwrap(), 2);
        assert_eq!(*services.unregister::<u32>().unwrap(), 2);
        assert!(services.load::<u32>().is_none());
    }
}

macro_rules! server_methods {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*)=>{
        impl Server<'_> {
            $(pub fn $name(&self  $(, $arg:$ty)*)->Result<$ret>{
                self.0.$name($($arg),*)
            })*
        }
    }
}
server_methods! {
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
}
