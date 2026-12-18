use super::util::{Color, Component, WeakCollection};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RenderType {
    #[default]
    Integer,
    Hearts,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TeamColor {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
}

impl TeamColor {
    const ALL: [Self; 16] = [
        Self::Black,
        Self::DarkBlue,
        Self::DarkGreen,
        Self::DarkAqua,
        Self::DarkRed,
        Self::DarkPurple,
        Self::Gold,
        Self::Gray,
        Self::DarkGray,
        Self::Blue,
        Self::Green,
        Self::Aqua,
        Self::Red,
        Self::LightPurple,
        Self::Yellow,
        Self::White,
    ];

    fn name(self) -> &'static str {
        [
            "black",
            "dark_blue",
            "dark_green",
            "dark_aqua",
            "dark_red",
            "dark_purple",
            "gold",
            "gray",
            "dark_gray",
            "blue",
            "green",
            "aqua",
            "red",
            "light_purple",
            "yellow",
            "white",
        ][self as usize]
    }

    pub fn from_legacy(code: char) -> Option<Self> {
        Self::ALL.get(code.to_digit(16)? as usize).copied()
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DisplaySlot {
    List,
    Sidebar,
    BelowName,
    TeamSidebar(TeamColor),
}

pub struct CraftScoreboardTranslations;

impl CraftScoreboardTranslations {
    pub fn slot_name(slot: DisplaySlot) -> String {
        match slot {
            DisplaySlot::List => "list".into(),
            DisplaySlot::Sidebar => "sidebar".into(),
            DisplaySlot::BelowName => "below_name".into(),
            DisplaySlot::TeamSidebar(color) => format!("sidebar.team.{}", color.name()),
        }
    }
    pub fn from_slot_name(name: &str) -> Option<DisplaySlot> {
        match name {
            "list" => Some(DisplaySlot::List),
            "sidebar" => Some(DisplaySlot::Sidebar),
            "below_name" => Some(DisplaySlot::BelowName),
            _ => {
                let name = name.strip_prefix("sidebar.team.")?;
                TeamColor::ALL
                    .into_iter()
                    .find(|color| color.name() == name)
                    .map(DisplaySlot::TeamSidebar)
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftCriteria {
    pub name: String,
    internal: String,
    pub read_only: bool,
    pub default_render: RenderType,
}

impl CraftCriteria {
    pub fn from_bukkit(name: &str) -> Self {
        for row in include_str!("data/criteria.tsv").lines() {
            let mut fields = row.split('\t');
            if fields.next() == Some(name) {
                let read_only = fields.next() == Some("true");
                let default_render = if fields.next() == Some("HEARTS") {
                    RenderType::Hearts
                } else {
                    RenderType::Integer
                };
                return Self {
                    name: name.into(),
                    internal: name.into(),
                    read_only,
                    default_render,
                };
            }
        }
        let dynamic = name.split_once(':').is_some_and(|(category, target)| {
            use super::util::CraftMagicNumbers;
            let target = target.replacen('.', ":", 1);
            match category {
                "minecraft.mined" => CraftMagicNumbers::block_id(&target).is_some(),
                "minecraft.crafted"
                | "minecraft.used"
                | "minecraft.broken"
                | "minecraft.picked_up"
                | "minecraft.dropped" => CraftMagicNumbers::item_id(&target).is_some(),
                "minecraft.killed" | "minecraft.killed_by" => {
                    CraftMagicNumbers::entity_id(&target).is_some()
                }
                _ => false,
            }
        });
        Self {
            name: name.into(),
            internal: if dynamic { name } else { "dummy" }.into(),
            read_only: false,
            default_render: RenderType::Integer,
        }
    }

    pub fn internal_name(&self) -> &str {
        &self.internal
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NumberFormat {
    Blank,
    Fixed(Component),
    Styled(super::util::Style),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScoreboardError {
    NameTooLong,
    EntryTooLong,
    Duplicate,
    Unregistered,
    ReadOnly,
    NotATrigger,
    InvalidColor,
    WrongThread,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftScoreboardComponent {
    name: String,
    identity: u64,
}

impl CraftScoreboardComponent {
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftObjective {
    pub component: CraftScoreboardComponent,
    pub criteria: CraftCriteria,
    pub display_name: Component,
    pub render_type: RenderType,
    pub display_auto_update: bool,
    pub number_format: Option<NumberFormat>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftScore {
    pub value: i32,
    pub custom_name: Option<Component>,
    pub number_format: Option<NumberFormat>,
    pub locked: bool,
}

impl Default for CraftScore {
    fn default() -> Self {
        Self {
            value: 0,
            custom_name: None,
            number_format: None,
            locked: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TeamOptionStatus {
    #[default]
    Always,
    Never,
    ForOtherTeams,
    ForOwnTeam,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftTeam {
    pub component: CraftScoreboardComponent,
    pub display_name: Component,
    pub prefix: Component,
    pub suffix: Component,
    pub color: Option<TeamColor>,
    pub friendly_fire: bool,
    pub see_friendly_invisibles: bool,
    pub name_tag_visibility: TeamOptionStatus,
    pub death_message_visibility: TeamOptionStatus,
    pub collision_rule: TeamOptionStatus,
    entries: BTreeSet<String>,
}

impl CraftTeam {
    pub fn entries(&self) -> &BTreeSet<String> {
        &self.entries
    }
    pub fn set_color(&mut self, color: Option<Color>) -> Result<(), ScoreboardError> {
        self.color = match color {
            Some(Color::Legacy(code)) => {
                Some(TeamColor::from_legacy(code).ok_or(ScoreboardError::InvalidColor)?)
            }
            Some(Color::Rgb(_)) => return Err(ScoreboardError::InvalidColor),
            None => None,
        };
        Ok(())
    }
}

pub struct CraftScoreboard {
    owner: ThreadId,
    objectives: BTreeMap<String, CraftObjective>,
    slots: BTreeMap<DisplaySlot, String>,
    scores: BTreeMap<String, BTreeMap<String, CraftScore>>,
    teams: BTreeMap<String, CraftTeam>,
    membership: BTreeMap<String, String>,
    registered_globally: bool,
}

impl Default for CraftScoreboard {
    fn default() -> Self {
        Self {
            owner: thread::current().id(),
            objectives: BTreeMap::new(),
            slots: BTreeMap::new(),
            scores: BTreeMap::new(),
            teams: BTreeMap::new(),
            membership: BTreeMap::new(),
            registered_globally: false,
        }
    }
}

fn component(name: &str) -> CraftScoreboardComponent {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    CraftScoreboardComponent {
        name: name.into(),
        identity: NEXT.fetch_add(1, Ordering::Relaxed),
    }
}

fn check_len(name: &str, error: ScoreboardError) -> Result<(), ScoreboardError> {
    if name.encode_utf16().count() > i16::MAX as usize {
        Err(error)
    } else {
        Ok(())
    }
}

impl CraftScoreboard {
    pub fn check_thread(&self) -> Result<(), ScoreboardError> {
        if self.owner == thread::current().id() {
            Ok(())
        } else {
            Err(ScoreboardError::WrongThread)
        }
    }

    pub fn register_objective(
        &mut self,
        name: &str,
        criteria: CraftCriteria,
        display_name: Component,
        render_type: Option<RenderType>,
    ) -> Result<CraftScoreboardComponent, ScoreboardError> {
        check_len(name, ScoreboardError::NameTooLong)?;
        if self.objectives.contains_key(name) {
            return Err(ScoreboardError::Duplicate);
        }
        self.check_thread()?;
        let handle = component(name);
        let render_type = render_type.unwrap_or(criteria.default_render);
        let criteria = if criteria.name != criteria.internal {
            CraftCriteria::from_bukkit(criteria.internal_name())
        } else {
            criteria
        };
        self.registered_globally |= criteria.internal_name() != "dummy";
        self.objectives.insert(
            name.into(),
            CraftObjective {
                component: handle.clone(),
                criteria,
                display_name,
                render_type,
                display_auto_update: true,
                number_format: None,
            },
        );
        Ok(handle)
    }

    pub fn registered_globally(&self) -> bool {
        self.registered_globally
    }
    pub fn objective(&self, name: &str) -> Option<&CraftObjective> {
        self.objectives.get(name)
    }
    pub fn objectives(&self) -> impl Iterator<Item = &CraftObjective> {
        self.objectives.values()
    }
    pub fn objectives_by_criteria<'a>(
        &'a self,
        criteria: &'a CraftCriteria,
    ) -> impl Iterator<Item = &'a CraftObjective> {
        self.objectives
            .values()
            .filter(move |objective| objective.criteria.name == criteria.name)
    }

    fn checked_objective(
        &self,
        handle: &CraftScoreboardComponent,
    ) -> Result<&CraftObjective, ScoreboardError> {
        self.objectives
            .get(handle.name())
            .filter(|objective| objective.component == *handle)
            .ok_or(ScoreboardError::Unregistered)
    }

    pub fn objective_mut(
        &mut self,
        handle: &CraftScoreboardComponent,
    ) -> Result<&mut CraftObjective, ScoreboardError> {
        self.objectives
            .get_mut(handle.name())
            .filter(|objective| objective.component == *handle)
            .ok_or(ScoreboardError::Unregistered)
    }

    pub fn unregister_objective(
        &mut self,
        handle: &CraftScoreboardComponent,
    ) -> Result<(), ScoreboardError> {
        self.checked_objective(handle)?;
        self.check_thread()?;
        self.objectives.remove(handle.name());
        self.slots.retain(|_, name| name != handle.name());
        self.scores.retain(|_, values| {
            values.remove(handle.name());
            !values.is_empty()
        });
        Ok(())
    }

    pub fn set_display_slot(
        &mut self,
        handle: &CraftScoreboardComponent,
        slot: Option<DisplaySlot>,
    ) -> Result<(), ScoreboardError> {
        self.checked_objective(handle)?;
        self.check_thread()?;
        self.slots.retain(|_, name| name != handle.name());
        if let Some(slot) = slot {
            self.slots.insert(slot, handle.name.clone());
        }
        Ok(())
    }
    pub fn display_slot(
        &self,
        handle: &CraftScoreboardComponent,
    ) -> Result<Option<DisplaySlot>, ScoreboardError> {
        self.checked_objective(handle)?;
        Ok(self
            .slots
            .iter()
            .find_map(|(slot, name)| (name == handle.name()).then_some(*slot)))
    }
    pub fn objective_in_slot(&self, slot: DisplaySlot) -> Option<&CraftObjective> {
        self.objective(self.slots.get(&slot)?)
    }
    pub fn clear_slot(&mut self, slot: DisplaySlot) -> Result<(), ScoreboardError> {
        self.check_thread()?;
        self.slots.remove(&slot);
        Ok(())
    }

    pub fn score(
        &self,
        handle: &CraftScoreboardComponent,
        entry: &str,
    ) -> Result<Option<&CraftScore>, ScoreboardError> {
        check_len(entry, ScoreboardError::EntryTooLong)?;
        self.checked_objective(handle)?;
        Ok(self
            .scores
            .get(entry)
            .and_then(|scores| scores.get(handle.name())))
    }
    pub fn score_value(
        &self,
        handle: &CraftScoreboardComponent,
        entry: &str,
    ) -> Result<i32, ScoreboardError> {
        Ok(self.score(handle, entry)?.map_or(0, |score| score.value))
    }
    fn score_mut(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
    ) -> Result<&mut CraftScore, ScoreboardError> {
        self.score(handle, entry)?;
        Ok(self
            .scores
            .entry(entry.into())
            .or_default()
            .entry(handle.name.clone())
            .or_default())
    }
    pub fn set_score(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
        value: i32,
    ) -> Result<(), ScoreboardError> {
        let read_only = self.checked_objective(handle)?.criteria.read_only;
        let score = self.score_mut(handle, entry)?;
        if read_only {
            return Err(ScoreboardError::ReadOnly);
        }
        score.value = value;
        Ok(())
    }

    fn apply_criterion(
        &mut self,
        criteria: &CraftCriteria,
        entry: &str,
        update: &mut impl FnMut(&mut CraftScore),
    ) {
        let scores = self.scores.entry(entry.into()).or_default();
        let mut modified = false;
        for (name, objective) in &self.objectives {
            if objective.criteria.internal == criteria.internal {
                update(scores.entry(name.clone()).or_default());
                modified = true;
            }
        }
        if !modified && scores.is_empty() {
            self.scores.remove(entry);
        }
    }

    pub fn set_score_format(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
        format: Option<NumberFormat>,
    ) -> Result<(), ScoreboardError> {
        self.score_mut(handle, entry)?.number_format = format;
        Ok(())
    }
    pub fn set_score_name(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
        name: Option<Component>,
    ) -> Result<(), ScoreboardError> {
        self.score_mut(handle, entry)?.custom_name = name;
        Ok(())
    }
    pub fn is_triggerable(
        &self,
        handle: &CraftScoreboardComponent,
        entry: &str,
    ) -> Result<bool, ScoreboardError> {
        Ok(
            self.checked_objective(handle)?.criteria.internal == "trigger"
                && self
                    .score(handle, entry)?
                    .is_some_and(|score| !score.locked),
        )
    }
    pub fn set_triggerable(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
        enabled: bool,
    ) -> Result<(), ScoreboardError> {
        if self.checked_objective(handle)?.criteria.internal != "trigger" {
            return Err(ScoreboardError::NotATrigger);
        }
        self.score_mut(handle, entry)?.locked = !enabled;
        Ok(())
    }
    pub fn reset_score(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
    ) -> Result<(), ScoreboardError> {
        self.score(handle, entry)?;
        if let Some(scores) = self.scores.get_mut(entry) {
            scores.remove(handle.name());
            if scores.is_empty() {
                self.scores.remove(entry);
            }
        }
        Ok(())
    }
    pub fn reset_scores(&mut self, entry: &str) {
        self.scores.remove(entry);
    }
    pub fn entries(&self) -> impl Iterator<Item = &str> {
        self.scores.keys().map(String::as_str)
    }

    pub fn register_team(
        &mut self,
        name: &str,
    ) -> Result<CraftScoreboardComponent, ScoreboardError> {
        check_len(name, ScoreboardError::NameTooLong)?;
        if self.teams.contains_key(name) {
            return Err(ScoreboardError::Duplicate);
        }
        self.check_thread()?;
        let handle = component(name);
        let display_name =
            super::util::CraftChatMessage::from_string(Some(name), true, true).remove(0);
        self.teams.insert(
            name.into(),
            CraftTeam {
                component: handle.clone(),
                display_name,
                prefix: Vec::new(),
                suffix: Vec::new(),
                color: None,
                friendly_fire: true,
                see_friendly_invisibles: true,
                name_tag_visibility: TeamOptionStatus::Always,
                death_message_visibility: TeamOptionStatus::Always,
                collision_rule: TeamOptionStatus::Always,
                entries: BTreeSet::new(),
            },
        );
        Ok(handle)
    }
    pub fn team(&self, name: &str) -> Option<&CraftTeam> {
        self.teams.get(name)
    }
    pub fn teams(&self) -> impl Iterator<Item = &CraftTeam> {
        self.teams.values()
    }
    pub fn entry_team(&self, entry: &str) -> Option<&CraftTeam> {
        self.team(self.membership.get(entry)?)
    }
    fn checked_team(
        &self,
        handle: &CraftScoreboardComponent,
    ) -> Result<&CraftTeam, ScoreboardError> {
        self.team(handle.name())
            .filter(|team| team.component == *handle)
            .ok_or(ScoreboardError::Unregistered)
    }
    pub fn team_mut(
        &mut self,
        handle: &CraftScoreboardComponent,
    ) -> Result<&mut CraftTeam, ScoreboardError> {
        self.teams
            .get_mut(handle.name())
            .filter(|team| team.component == *handle)
            .ok_or(ScoreboardError::Unregistered)
    }
    pub fn add_entry(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
    ) -> Result<(), ScoreboardError> {
        self.checked_team(handle)?;
        self.check_thread()?;
        if let Some(old) = self.membership.insert(entry.into(), handle.name.clone())
            && let Some(team) = self.teams.get_mut(&old)
        {
            team.entries.remove(entry);
        }
        self.team_mut(handle)?.entries.insert(entry.into());
        Ok(())
    }
    pub fn remove_entry(
        &mut self,
        handle: &CraftScoreboardComponent,
        entry: &str,
    ) -> Result<bool, ScoreboardError> {
        self.check_thread()?;
        let removed = self.team_mut(handle)?.entries.remove(entry);
        if removed {
            self.membership.remove(entry);
        }
        Ok(removed)
    }
    pub fn unregister_team(
        &mut self,
        handle: &CraftScoreboardComponent,
    ) -> Result<(), ScoreboardError> {
        self.checked_team(handle)?;
        self.check_thread()?;
        self.teams.remove(handle.name());
        self.membership.retain(|_, team| team != handle.name());
        Ok(())
    }
}

pub type SharedScoreboard = Arc<Mutex<CraftScoreboard>>;

/// Changes for a host to send when a player switches between scoreboards.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PlayerBoardChange {
    pub removed_objectives: Vec<String>,
    pub removed_teams: Vec<String>,
    pub added_objectives: Vec<CraftObjective>,
    pub added_teams: Vec<CraftTeam>,
    pub display_slots: BTreeMap<DisplaySlot, String>,
    pub scores: BTreeMap<String, BTreeMap<String, CraftScore>>,
}

pub struct CraftScoreboardManager {
    main: SharedScoreboard,
    boards: WeakCollection<Mutex<CraftScoreboard>>,
    players: BTreeMap<u128, SharedScoreboard>,
    track_plugin_scoreboards: bool,
}

impl CraftScoreboardManager {
    pub fn new(track_plugin_scoreboards: bool) -> Self {
        let main = Arc::new(Mutex::new(CraftScoreboard {
            registered_globally: true,
            ..CraftScoreboard::default()
        }));
        let mut boards = WeakCollection::default();
        boards.add(&main);
        Self {
            main,
            boards,
            players: BTreeMap::new(),
            track_plugin_scoreboards,
        }
    }
    pub fn main_scoreboard(&self) -> SharedScoreboard {
        self.main.clone()
    }
    pub fn new_scoreboard(&mut self) -> Result<SharedScoreboard, ScoreboardError> {
        self.main
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .check_thread()?;
        let board = Arc::new(Mutex::new(CraftScoreboard {
            registered_globally: self.track_plugin_scoreboards,
            ..CraftScoreboard::default()
        }));
        self.boards.retain_live();
        self.boards.add(&board);
        Ok(board)
    }
    pub fn player_board(&self, player: u128) -> SharedScoreboard {
        self.players.get(&player).unwrap_or(&self.main).clone()
    }
    pub fn set_player_board(
        &mut self,
        player: u128,
        board: SharedScoreboard,
        player_tick: ThreadId,
    ) -> Result<(), ScoreboardError> {
        self.switch_player_board(player, board, player_tick)
            .map(|_| ())
    }

    pub fn switch_player_board(
        &mut self,
        player: u128,
        board: SharedScoreboard,
        player_tick: ThreadId,
    ) -> Result<Option<PlayerBoardChange>, ScoreboardError> {
        if player_tick != thread::current().id() {
            return Err(ScoreboardError::WrongThread);
        }
        let previous = self.player_board(player);
        if Arc::ptr_eq(&previous, &board) {
            return Ok(None);
        }
        let (removed_objectives, removed_teams) = {
            let old = previous.lock().unwrap_or_else(|error| error.into_inner());
            let mut seen = BTreeSet::new();
            let removed_objectives = old
                .slots
                .values()
                .filter(|name| seen.insert(*name))
                .cloned()
                .collect();
            (removed_objectives, old.teams.keys().cloned().collect())
        };
        let change = {
            let next = board.lock().unwrap_or_else(|error| error.into_inner());
            let displayed: BTreeSet<_> = next.slots.values().collect();
            PlayerBoardChange {
                removed_objectives,
                removed_teams,
                added_objectives: displayed
                    .iter()
                    .filter_map(|name| next.objectives.get(*name))
                    .cloned()
                    .collect(),
                added_teams: next.teams.values().cloned().collect(),
                display_slots: next.slots.clone(),
                scores: next
                    .scores
                    .iter()
                    .filter_map(|(entry, scores)| {
                        let visible: BTreeMap<_, _> = scores
                            .iter()
                            .filter(|(name, _)| displayed.contains(name))
                            .map(|(name, score)| (name.clone(), score.clone()))
                            .collect();
                        (!visible.is_empty()).then(|| (entry.clone(), visible))
                    })
                    .collect(),
            }
        };
        if Arc::ptr_eq(&board, &self.main) {
            self.players.remove(&player);
        } else {
            self.players.insert(player, board);
        }
        Ok(Some(change))
    }

    pub fn for_all_objectives(
        &self,
        criteria: &CraftCriteria,
        entry: &str,
        mut update: impl FnMut(&mut CraftScore),
    ) {
        for board in self.boards.iter() {
            let mut board = board.lock().unwrap_or_else(|error| error.into_inner());
            if board.registered_globally {
                board.apply_criterion(criteria, entry, &mut update);
            }
        }
    }

    pub fn remove_player(&mut self, player: u128) {
        self.players.remove(&player);
    }
    pub fn tracked_boards(&self) -> impl Iterator<Item = SharedScoreboard> + '_ {
        self.boards.iter().filter(|board| {
            board
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .registered_globally()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn criteria_score_and_slot_rules() {
        let mut board = CraftScoreboard::default();
        let health = CraftCriteria::from_bukkit("health");
        assert!(health.read_only);
        assert_eq!(health.default_render, RenderType::Hearts);
        let objective = board
            .register_objective("hp", health, vec![], None)
            .unwrap();
        assert_eq!(
            board.set_score(&objective, "p", 1),
            Err(ScoreboardError::ReadOnly)
        );
        let trigger = board
            .register_objective("open", CraftCriteria::from_bukkit("trigger"), vec![], None)
            .unwrap();
        assert_eq!(board.score_value(&trigger, "p"), Ok(0));
        assert!(!board.is_triggerable(&trigger, "p").unwrap());
        board.set_triggerable(&trigger, "p", true).unwrap();
        assert!(board.is_triggerable(&trigger, "p").unwrap());
        board
            .set_display_slot(&objective, Some(DisplaySlot::List))
            .unwrap();
        board
            .set_display_slot(&objective, Some(DisplaySlot::BelowName))
            .unwrap();
        assert!(board.objective_in_slot(DisplaySlot::List).is_none());
        board.unregister_objective(&objective).unwrap();
        assert_eq!(
            board.score(&objective, "p"),
            Err(ScoreboardError::Unregistered)
        );
    }

    #[test]
    fn manager_projects_board_switches_and_updates_vanilla_criteria() {
        let mut manager = CraftScoreboardManager::new(false);
        let main = manager.main_scoreboard();
        {
            let mut board = main.lock().unwrap();
            board.register_team("main").unwrap();
        }
        let plugin = manager.new_scoreboard().unwrap();
        let health = CraftCriteria::from_bukkit("health");
        let objective = {
            let mut board = plugin.lock().unwrap();
            let objective = board
                .register_objective("hp", health.clone(), vec![], None)
                .unwrap();
            board
                .set_display_slot(&objective, Some(DisplaySlot::BelowName))
                .unwrap();
            objective
        };
        manager.for_all_objectives(&health, "Alex", |score| score.value = 20);
        let change = manager
            .switch_player_board(10, plugin.clone(), thread::current().id())
            .unwrap()
            .unwrap();
        assert_eq!(change.removed_teams, ["main"]);
        assert_eq!(change.added_objectives[0].component, objective);
        assert_eq!(change.scores["Alex"]["hp"].value, 20);
        assert_eq!(
            manager.switch_player_board(10, plugin, thread::current().id()),
            Ok(None)
        );
    }

    #[test]
    fn teams_transfer_members_and_enforce_utf16_name_limit() {
        let mut board = CraftScoreboard::default();
        let red = board.register_team("red").unwrap();
        let blue = board.register_team("blue").unwrap();
        assert_eq!(board.register_team("red"), Err(ScoreboardError::Duplicate));
        assert_eq!(
            board.register_team(&"🦀".repeat(16_384)),
            Err(ScoreboardError::NameTooLong)
        );
        board.add_entry(&red, "Alex").unwrap();
        board.add_entry(&blue, "Alex").unwrap();
        assert!(!board.team("red").unwrap().entries().contains("Alex"));
        assert_eq!(board.entry_team("Alex").unwrap().component, blue);
        assert_eq!(
            board
                .team_mut(&blue)
                .unwrap()
                .set_color(Some(Color::Legacy('l'))),
            Err(ScoreboardError::InvalidColor)
        );
        board.unregister_team(&blue).unwrap();
        assert!(board.entry_team("Alex").is_none());
    }
}
