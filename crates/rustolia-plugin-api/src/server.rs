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
