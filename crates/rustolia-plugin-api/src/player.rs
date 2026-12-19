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

use crate::{
    inventory::{EquipmentSlot, ItemStack},
    world::{BlockPos, Vector3},
};
#[derive(Clone, Debug)]
pub struct PlayerProfile {
    pub id: Uuid,
    pub name: String,
    pub properties: Vec<(String, String, Option<String>)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workstation {
    Workbench,
    Anvil,
    Enchanting,
    Grindstone,
    Loom,
    CartographyTable,
    SmithingTable,
    Stonecutter,
}
macro_rules! stations {
    ($($name:ident => $kind:ident),*)=>{
        impl Player {
            $(pub fn $name(&self,ctx:&PluginContext,at:Option<Location>,force:bool)->Result<Option<u64>> {
                ctx.open_workstation(self.id,Workstation::$kind,at,force)
            })*
        }
    }
}
stations!(open_workbench=>Workbench,open_anvil=>Anvil,open_enchanting=>Enchanting,open_grindstone=>Grindstone,open_loom=>Loom,open_cartography_table=>CartographyTable,open_smithing_table=>SmithingTable,open_stonecutter=>Stonecutter);
impl Player {
    pub fn is_chunk_sent(&self, ctx: &PluginContext, x: i32, z: i32) -> Result<bool> {
        Ok(self.sent_chunks(ctx)?.contains(&(x, z)))
    }
}

macro_rules! player_methods {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*)=>{
        impl Player {
            $(pub fn $name(&self ,ctx:&PluginContext $(, $arg:$ty)*)->Result<$ret>{
                ctx.$name(self.id $(, $arg)*)
            })*
        }
    }
}
player_methods! {
    health_scale() -> f64;
    set_health_scale(scale:f64) -> ();
    is_health_scaled() -> bool;
    set_health_scaled(scaled:bool) -> ();
    send_health_update() -> ();
    send_op_level(level:u8) -> ();
    send_map(map:i32) -> ();
    open_book(book:&ItemStack) -> ();
    open_sign(pos:BlockPos,front:bool) -> ();
    open_virtual_sign(pos:BlockPos,front:bool) -> ();
    open_merchant(merchant:Uuid,force:bool) -> Option<u64>;
    look_at(target:Vector3) -> ();
    set_sneaking(sneaking:bool) -> ();
    set_sprinting(sprinting:bool) -> ();
    is_sleeping_ignored() -> bool;
    set_sleeping_ignored(ignored:bool) -> ();
    idle_duration() -> std::time::Duration;
    reset_idle_duration() -> ();
    reset_cooldown() -> ();
    reset_flying_ticks() -> ();
    flying_fall_damage() -> bool;
    set_flying_fall_damage(enabled:bool) -> ();
    has_seen_win_screen() -> bool;
    set_has_seen_win_screen(seen:bool) -> ();
    show_win_screen() -> ();
    set_player_profile(profile:PlayerProfile) -> ();
    save_data() -> ();
    update_commands() -> ();
    sent_chunks() -> Vec<(i32,i32)>;
    attack_cooldown() -> f32;
    can_critical_attack(target:Uuid) -> bool;
    is_blocking() -> bool;
    is_deeply_sleeping() -> bool;
    bed_location() -> Option<Location>;
    last_death_location() -> Option<Location>;
    set_last_death_location(location:Option<Location>) -> ();
    item_on_cursor() -> Option<ItemStack>;
    set_item_on_cursor(stack:Option<ItemStack>) -> ();
    starvation_rate() -> i32;
    set_starvation_rate(ticks:i32) -> ();
    arrows_stuck() -> i32;
    set_arrows_stuck(count:i32) -> ();
    play_hurt_animation(yaw:f32) -> ();
    swing_hand(hand:EquipmentSlot) -> ();
}

impl Player {
    pub fn has_permission(&self, ctx: &PluginContext, node: &str) -> bool {
        ctx.has_permission(self.id, node)
    }
    pub fn is_permission_set(&self, ctx: &PluginContext, node: &str) -> Result<bool> {
        use crate::permissions::Permissible;
        Ok(ctx
            .player_permissions(self.id)?
            .lock()
            .map_err(|_| "permissions poisoned")?
            .is_permission_set(node))
    }
    pub fn add_attachment(
        &self,
        ctx: &PluginContext,
        attachment: crate::permissions::PermissionAttachment,
    ) -> Result<u64> {
        use crate::permissions::Permissible;
        ctx.player_permissions(self.id)?
            .lock()
            .map_err(|_| "permissions poisoned")?
            .add_attachment(attachment)
    }
    pub fn remove_attachment(&self, ctx: &PluginContext, id: u64) -> Result<bool> {
        use crate::permissions::Permissible;
        Ok(ctx
            .player_permissions(self.id)?
            .lock()
            .map_err(|_| "permissions poisoned")?
            .remove_attachment(id))
    }
    pub fn recalculate_permissions(&self, ctx: &PluginContext) -> Result {
        use crate::permissions::Permissible;
        ctx.player_permissions(self.id)?
            .lock()
            .map_err(|_| "permissions poisoned")?
            .recalculate_permissions();
        Ok(())
    }
    pub fn effective_permissions(
        &self,
        ctx: &PluginContext,
    ) -> Result<std::collections::BTreeMap<String, bool>> {
        use crate::permissions::Permissible;
        Ok(ctx
            .player_permissions(self.id)?
            .lock()
            .map_err(|_| "permissions poisoned")?
            .effective_permissions()
            .clone())
    }
}
