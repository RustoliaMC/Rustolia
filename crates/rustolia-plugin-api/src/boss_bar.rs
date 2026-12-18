// SPDX-License-Identifier: GPL-3.0-only
use crate::{PluginContext, Result, Uuid, text::Component};
/// A named boss bar owned by this plugin. The host defines the accepted
/// color and overlay names (for example `"red"` and `"progress"`).
pub struct BossBar<'a> {
    ctx: &'a PluginContext,
    pub id: String,
}
impl PluginContext {
    pub fn boss_bar(&self, id: impl Into<String>) -> BossBar<'_> {
        BossBar {
            ctx: self,
            id: id.into(),
        }
    }
}
impl BossBar<'_> {
    pub fn update(&self, title: Component, progress: f32, color: &str) -> Result {
        self.ctx.update_boss_bar(&self.id, title, progress, color)
    }
    pub fn update_styled(
        &self,
        title: Component,
        progress: f32,
        color: &str,
        overlay: &str,
    ) -> Result {
        self.ctx
            .update_boss_bar_styled(&self.id, title, progress, color, overlay)
    }
    pub fn show(&self, player: Uuid) -> Result {
        self.ctx.show_boss_bar(&self.id, player)
    }
    pub fn hide(&self, player: Uuid) -> Result {
        self.ctx.hide_boss_bar(&self.id, player)
    }
    pub fn remove(&self) -> Result {
        self.ctx.remove_boss_bar(&self.id)
    }
}
