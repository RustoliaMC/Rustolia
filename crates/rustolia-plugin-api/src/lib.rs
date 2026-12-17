// SPDX-License-Identifier: GPL-3.0-only
#![forbid(unsafe_code)]
//! Shared plugin lifecycle. Each bridge is scoped to a single plugin instance.
pub mod commands;
pub mod entity;
pub mod events;
pub mod inventory;
pub mod pdc;
pub mod permissions;
pub mod player;
pub mod scheduler;
pub mod server;
pub mod text;
pub mod world;

#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
pub mod wasm;

use commands::CommandBuilder;
use events::EventRegistry;
use scheduler::{Schedule, Task, TaskHandle};
use std::sync::Arc;
use text::Component;

pub type Result<T = ()> = std::result::Result<T, String>;
pub type Uuid = (u64, u64);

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
    fn has_permission(&self, player: Uuid, node: &str) -> bool;
    fn get_block(&self, world: Uuid, pos: world::BlockPos) -> Result<world::BlockState>;
    fn set_block(&self, _world: Uuid, _state: world::BlockState, _physics: bool) -> Result {
        Err("block edits unavailable".into())
    }
    fn player_data(&self, player: Uuid, key: &pdc::NamespacedKey) -> Result<Option<pdc::Value>>;
    fn set_player_data(&self, player: Uuid, key: &pdc::NamespacedKey, value: pdc::Value) -> Result;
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
    pub fn server(&self) -> server::Server<'_> {
        server::Server(self.0.as_ref())
    }
    pub fn register_command(&self, command: CommandBuilder) -> Result {
        self.0.register_command(command)
    }
    pub fn register_events(&self, events: EventRegistry) -> Result {
        self.0.register_events(events)
    }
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
