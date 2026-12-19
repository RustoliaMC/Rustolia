// SPDX-License-Identifier: GPL-3.0-only
pub use crate::PotionEffect;
use crate::{PluginContext, Result, Uuid, text::Component, world::Location};
#[derive(Clone, Debug)]
pub struct Player {
    pub id: Uuid,
    pub name: String,
    pub location: Location,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}
/// Point-in-time view of an online player. `inventory` is an inventory handle.
#[derive(Clone, Debug)]
pub struct PlayerSnapshot {
    pub name: String,
    pub id: Uuid,
    pub mode: GameMode,
    pub health: f32,
    pub food: u32,
    pub saturation: f32,
    pub exp: f32,
    pub exp_level: u32,
    pub total_exp: u32,
    pub inventory: u64,
    pub ping: u32,
    pub permissions: Vec<String>,
}
impl Player {
    pub fn scheduler<'a>(
        &self,
        ctx: &'a PluginContext,
    ) -> crate::scheduler::BoundEntityScheduler<'a> {
        crate::scheduler::BoundEntityScheduler(ctx.entity(), self.id)
    }

    pub fn is_owned_by_current_region(&self, ctx: &PluginContext) -> Result<bool> {
        ctx.is_owned_by_current_entity_region(self.id)
    }

    pub fn send_message(&self, ctx: &PluginContext, message: Component) -> Result {
        ctx.0.send_message(self.id, message)
    }
    pub fn send_action_bar(&self, ctx: &PluginContext, message: Component) -> Result {
        ctx.send_action_bar(self.id, message)
    }
    pub fn send_title(&self, ctx: &PluginContext, title: Component, subtitle: Component) -> Result {
        ctx.send_title(self.id, title, subtitle)
    }
    pub fn kick(&self, ctx: &PluginContext, reason: Component) -> Result {
        ctx.kick_player(self.id, reason)
    }
    pub fn kill_player(&self, ctx: &PluginContext, source: &str) -> Result {
        ctx.kill_player(self.id, source)
    }
    pub fn set_listed(&self, ctx: &PluginContext, target: Uuid, listed: bool) -> Result {
        ctx.set_listed(self.id, target, listed)
    }
    pub fn teleport_async(
        &self,
        ctx: &PluginContext,
        target: Location,
        on_complete: Option<crate::scheduler::Task>,
    ) -> Result {
        ctx.teleport_player_async(self.id, target, on_complete)
    }
    pub fn snapshot(&self, ctx: &PluginContext) -> Result<PlayerSnapshot> {
        ctx.inspect_player(self.id)
    }
}

impl Player {
    /// Snapshot selected keys while executing on this player's owner.
    pub fn data(
        &self,
        ctx: &PluginContext,
        keys: &[crate::pdc::NamespacedKey],
    ) -> Result<crate::pdc::PersistentDataContainer> {
        let mut values = Vec::new();
        for key in keys {
            if let Some(value) = ctx.0.player_data(self.id, key)? {
                values.push((key.clone(), value));
            }
        }
        Ok(crate::pdc::PersistentDataContainer::from_entries(values))
    }

    /// Upsert the supplied entries. Omitted keys retain their existing values.
    pub fn update_data(
        &self,
        ctx: &PluginContext,
        data: crate::pdc::PersistentDataContainer,
    ) -> Result {
        for (key, value) in data {
            ctx.0.set_player_data(self.id, &key, value)?;
        }
        Ok(())
    }
}
