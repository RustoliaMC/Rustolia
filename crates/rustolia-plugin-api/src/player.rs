// SPDX-License-Identifier: GPL-3.0-only
use crate::{PluginContext, Result, Uuid, text::Component, world::Location};
#[derive(Clone, Debug)]
pub struct Player {
    pub id: Uuid,
    pub name: String,
    pub location: Location,
}
impl Player {
    pub fn send_message(&self, ctx: &PluginContext, message: Component) -> Result {
        ctx.0.send_message(self.id, message)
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
