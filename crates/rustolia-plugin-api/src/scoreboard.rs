// SPDX-License-Identifier: GPL-3.0-only
use crate::{PluginContext, Result, Uuid, text::Component};
#[derive(Clone, Debug)]
pub struct TeamOptions {
    pub color: Option<String>,
    pub prefix: Option<Component>,
    pub suffix: Option<Component>,
    pub friendly_fire: bool,
    pub see_friendly_invisibles: bool,
    pub nametag_visibility: String,
    pub collision_rule: String,
}
impl Default for TeamOptions {
    fn default() -> Self {
        Self {
            color: None,
            prefix: None,
            suffix: None,
            friendly_fire: true,
            see_friendly_invisibles: false,
            nametag_visibility: "always".into(),
            collision_rule: "always".into(),
        }
    }
}
/// A named scoreboard owned by this plugin.
pub struct Scoreboard<'a> {
    ctx: &'a PluginContext,
    pub name: String,
}
impl PluginContext {
    pub fn scoreboard(&self, name: impl Into<String>) -> Scoreboard<'_> {
        Scoreboard {
            ctx: self,
            name: name.into(),
        }
    }
}
impl Scoreboard<'_> {
    pub fn assign(&self, player: Uuid) -> Result {
        self.ctx.assign_scoreboard(player, &self.name)
    }
    pub fn objective(&self, name: &str, title: Component) -> Result {
        self.ctx.set_scoreboard_objective(&self.name, name, title)
    }
    pub fn display_slot(&self, objective: &str, slot: &str) -> Result {
        self.ctx
            .set_scoreboard_display_slot(&self.name, objective, slot)
    }
    pub fn set_score(&self, objective: &str, entry: &str, score: i32) -> Result {
        self.ctx.set_score(&self.name, objective, entry, score)
    }
    pub fn reset_score(&self, objective: &str, entry: &str) -> Result {
        self.ctx.reset_score(&self.name, objective, entry)
    }
    pub fn clear_objective(&self, objective: &str) -> Result {
        self.ctx.clear_objective(&self.name, objective)
    }
    pub fn team(&self, name: &str, members: &[String]) -> Result {
        self.ctx.set_scoreboard_team(&self.name, name, members)
    }
    pub fn configure_team(&self, name: &str, options: &TeamOptions, members: &[String]) -> Result {
        self.ctx
            .configure_scoreboard_team(&self.name, name, options, members)
    }
    pub fn remove(&self) -> Result {
        self.ctx.remove_scoreboard(&self.name)
    }
}
