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
            see_friendly_invisibles: true,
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

#[derive(Clone, Debug)]
pub struct Objective {
    pub name: String,
    pub criteria: String,
    pub title: Component,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Team {
    pub name: String,
    pub members: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Score {
    pub objective: String,
    pub entry: String,
    pub value: i32,
}
#[derive(Clone, Debug, Default)]
pub struct BoardSnapshot {
    pub objectives: Vec<Objective>,
    pub teams: Vec<Team>,
    pub scores: Vec<Score>,
}
pub fn entity_entry((hi, lo): Uuid) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        hi >> 32,
        (hi >> 16) & 65535,
        hi & 65535,
        lo >> 48,
        lo & 0xffff_ffff_ffff
    )
}
impl Scoreboard<'_> {
    pub fn register_objective(
        &self,
        name: &str,
        criteria: &str,
        title: Component,
    ) -> Result<Objective> {
        let objective = Objective {
            name: name.into(),
            criteria: criteria.into(),
            title,
        };
        self.ctx
            .register_scoreboard_objective(&self.name, &objective)?;
        Ok(objective)
    }
    pub fn objectives(&self) -> Result<Vec<Objective>> {
        Ok(self.ctx.scoreboard_snapshot(&self.name)?.objectives)
    }
    pub fn get_objective(&self, name: &str) -> Result<Option<Objective>> {
        Ok(self.objectives()?.into_iter().find(|o| o.name == name))
    }
    pub fn objectives_by_criteria(&self, criteria: &str) -> Result<Vec<Objective>> {
        Ok(self
            .objectives()?
            .into_iter()
            .filter(|o| o.criteria == criteria)
            .collect())
    }
    pub fn clear_slot(&self, slot: &str) -> Result {
        self.ctx.clear_scoreboard_slot(&self.name, slot)
    }
    pub fn register_team(&self, name: &str) -> Result<Team> {
        self.ctx.register_scoreboard_team(&self.name, name)?;
        Ok(Team {
            name: name.into(),
            members: Vec::new(),
        })
    }
    pub fn teams(&self) -> Result<Vec<Team>> {
        Ok(self.ctx.scoreboard_snapshot(&self.name)?.teams)
    }
    pub fn get_team(&self, name: &str) -> Result<Option<Team>> {
        Ok(self.teams()?.into_iter().find(|t| t.name == name))
    }
    pub fn player_team(&self, name: &str) -> Result<Option<Team>> {
        Ok(self
            .teams()?
            .into_iter()
            .find(|t| t.members.iter().any(|m| m == name)))
    }
    pub fn entity_team(&self, id: Uuid) -> Result<Option<Team>> {
        self.player_team(&entity_entry(id))
    }
    pub fn scores(&self, entry: &str) -> Result<Vec<Score>> {
        Ok(self
            .ctx
            .scoreboard_snapshot(&self.name)?
            .scores
            .into_iter()
            .filter(|s| s.entry == entry)
            .collect())
    }
    pub fn scores_for(&self, id: Uuid) -> Result<Vec<Score>> {
        self.scores(&entity_entry(id))
    }
    pub fn reset_scores(&self, entry: &str) -> Result {
        self.ctx.reset_scoreboard_scores(&self.name, entry)
    }
    pub fn reset_scores_for(&self, id: Uuid) -> Result {
        self.reset_scores(&entity_entry(id))
    }
}
