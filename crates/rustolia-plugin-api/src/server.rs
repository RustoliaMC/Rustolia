// SPDX-License-Identifier: GPL-3.0-only
use crate::{HostBridge, PluginMeta, Result, Uuid, text::Component};
pub struct Server<'a>(pub &'a dyn HostBridge);
impl Server<'_> {
    pub fn broadcast(&self, message: Component) {
        self.0.broadcast(message)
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
}
