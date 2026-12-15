//! Scoreboard state and independent handles for objectives, scores, and teams.
//! Player and entity adapters pass the holder's scoreboard entry string.
mod criteria;
pub use criteria::{Criteria, Criterias, StatisticTarget};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

/// Adapter for a player or entity with a scoreboard entry (name or UUID).
pub trait ScoreHolder {
    fn scoreboard_entry(&self) -> &str;
}
impl ScoreHolder for str {
    fn scoreboard_entry(&self) -> &str {
        self
    }
}
impl ScoreHolder for String {
    fn scoreboard_entry(&self) -> &str {
        self
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RenderType {
    #[default]
    Integer,
    Hearts,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NumberFormat {
    Blank,
    Fixed(String),
    Styled(BTreeMap<String, String>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScoreboardError {
    NameTooLong,
    EntryTooLong,
    Duplicate,
    Unregistered,
    ReadOnly,
    NotATrigger,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Registration {
    name: String,
    id: u64,
}
impl Registration {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            name: name.into(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Objective(Registration);
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Team(Registration);
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Score {
    objective: Objective,
    entry: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum TeamOption {
    NameTagVisibility,
    DeathMessageVisibility,
    CollisionRule,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OptionStatus {
    #[default]
    Always,
    Never,
    ForOtherTeams,
    ForOwnTeam,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameTagVisibility {
    Always,
    Never,
    HideForOtherTeams,
    HideForOwnTeam,
}

struct ObjectiveData {
    handle: Objective,
    display_name: String,
    criteria: Criteria,
    render_type: RenderType,
    auto_update_display: bool,
    number_format: Option<NumberFormat>,
    scores: BTreeMap<String, ScoreData>,
}
#[derive(Default)]
struct ScoreData {
    value: i32,
    triggerable: bool,
    custom_name: Option<String>,
    number_format: Option<NumberFormat>,
}
struct TeamData {
    handle: Team,
    display_name: String,
    prefix: String,
    suffix: String,
    color: Option<TeamColor>,
    allow_friendly_fire: bool,
    see_friendly_invisibles: bool,
    options: BTreeMap<TeamOption, OptionStatus>,
    entries: BTreeSet<String>,
}

#[derive(Default)]
pub struct Scoreboard {
    objectives: BTreeMap<String, ObjectiveData>,
    slots: BTreeMap<DisplaySlot, Objective>,
    teams: BTreeMap<String, TeamData>,
    memberships: BTreeMap<String, String>,
}

fn check_length(value: &str, error: ScoreboardError) -> Result<(), ScoreboardError> {
    (value.encode_utf16().count() <= i16::MAX as usize)
        .then_some(())
        .ok_or(error)
}

impl Scoreboard {
    pub fn register_objective(
        &mut self,
        name: &str,
        criteria: Criteria,
        display_name: Option<&str>,
        render_type: RenderType,
    ) -> Result<Objective, ScoreboardError> {
        check_length(name, ScoreboardError::NameTooLong)?;
        if self.objectives.contains_key(name) {
            return Err(ScoreboardError::Duplicate);
        }
        let handle = Objective(Registration::new(name));
        self.objectives.insert(
            name.into(),
            ObjectiveData {
                handle: handle.clone(),
                criteria,
                display_name: display_name.unwrap_or_default().into(),
                render_type,
                auto_update_display: true,
                number_format: None,
                scores: BTreeMap::new(),
            },
        );
        Ok(handle)
    }
    pub fn register_new_objective(
        &mut self,
        name: &str,
        criteria: Criteria,
        display_name: Option<&str>,
    ) -> Result<Objective, ScoreboardError> {
        self.register_objective(name, criteria, display_name, RenderType::Integer)
    }
    pub fn objective(&self, name: &str) -> Option<Objective> {
        self.objectives
            .get(name)
            .map(|record| record.handle.clone())
    }
    pub fn objectives(&self) -> impl Iterator<Item = &Objective> {
        self.objectives.values().map(|record| &record.handle)
    }
    pub fn objectives_by_criteria<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a Objective> {
        self.objectives
            .values()
            .filter(move |record| record.criteria.name() == name)
            .map(|record| &record.handle)
    }
    pub fn objective_in_slot(&self, slot: DisplaySlot) -> Option<&Objective> {
        self.slots.get(&slot)
    }
    pub fn clear_slot(&mut self, slot: DisplaySlot) {
        self.slots.remove(&slot);
    }
    pub fn scores(&self, entry: &str) -> impl Iterator<Item = Score> + '_ {
        let entry = entry.to_owned();
        self.objectives().map(move |objective| Score {
            objective: objective.clone(),
            entry: entry.clone(),
        })
    }
    pub fn reset_scores(&mut self, entry: &str) {
        for objective in self.objectives.values_mut() {
            objective.scores.remove(entry);
        }
    }
    pub fn entries(&self) -> BTreeSet<&str> {
        self.objectives
            .values()
            .flat_map(|record| record.scores.keys().map(String::as_str))
            .collect()
    }
    pub fn scores_for(
        &self,
        holder: &(impl ScoreHolder + ?Sized),
    ) -> impl Iterator<Item = Score> + '_ {
        self.scores(holder.scoreboard_entry())
    }
    pub fn reset_scores_for(&mut self, holder: &(impl ScoreHolder + ?Sized)) {
        self.reset_scores(holder.scoreboard_entry());
    }
    pub fn team_for(&self, holder: &(impl ScoreHolder + ?Sized)) -> Option<Team> {
        self.entry_team(holder.scoreboard_entry())
    }
    /// Resolve scores' entry names through a host's offline-player lookup.
    pub fn players<T>(&self, mut resolve: impl FnMut(&str) -> Option<T>) -> Vec<T> {
        self.entries()
            .into_iter()
            .filter_map(&mut resolve)
            .collect()
    }
    /// Applies a host-tracked criterion value, including read-only criteria.
    pub fn update_criterion(
        &mut self,
        criteria: &Criteria,
        entry: &str,
        value: i32,
    ) -> Result<(), ScoreboardError> {
        check_length(entry, ScoreboardError::EntryTooLong)?;
        for record in self
            .objectives
            .values_mut()
            .filter(|record| record.criteria.name() == criteria.name())
        {
            record.scores.entry(entry.into()).or_default().value = value;
        }
        Ok(())
    }
    pub fn register_team(&mut self, name: &str) -> Result<Team, ScoreboardError> {
        check_length(name, ScoreboardError::NameTooLong)?;
        if self.teams.contains_key(name) {
            return Err(ScoreboardError::Duplicate);
        }
        let handle = Team(Registration::new(name));
        self.teams.insert(
            name.into(),
            TeamData {
                handle: handle.clone(),
                display_name: name.into(),
                prefix: String::new(),
                suffix: String::new(),
                color: None,
                allow_friendly_fire: true,
                see_friendly_invisibles: true,
                options: BTreeMap::new(),
                entries: BTreeSet::new(),
            },
        );
        Ok(handle)
    }
    pub fn team(&self, name: &str) -> Option<Team> {
        self.teams.get(name).map(|record| record.handle.clone())
    }
    pub fn teams(&self) -> impl Iterator<Item = &Team> {
        self.teams.values().map(|record| &record.handle)
    }
    pub fn entry_team(&self, entry: &str) -> Option<Team> {
        self.team(self.memberships.get(entry)?)
    }
}

impl Objective {
    fn stored_name(&self) -> &str {
        &self.0.name
    }
    pub fn name<'a>(&'a self, board: &Scoreboard) -> Result<&'a str, ScoreboardError> {
        self.get(board)?;
        Ok(self.stored_name())
    }
    fn get<'a>(&self, board: &'a Scoreboard) -> Result<&'a ObjectiveData, ScoreboardError> {
        board
            .objectives
            .get(self.stored_name())
            .filter(|record| record.handle == *self)
            .ok_or(ScoreboardError::Unregistered)
    }
    fn get_mut<'a>(
        &self,
        board: &'a mut Scoreboard,
    ) -> Result<&'a mut ObjectiveData, ScoreboardError> {
        board
            .objectives
            .get_mut(self.stored_name())
            .filter(|record| record.handle == *self)
            .ok_or(ScoreboardError::Unregistered)
    }
    pub fn scoreboard<'a>(&self, board: &'a Scoreboard) -> Option<&'a Scoreboard> {
        self.get(board).ok().map(|_| board)
    }
    pub fn unregister(&self, board: &mut Scoreboard) -> Result<(), ScoreboardError> {
        self.get(board)?;
        board.objectives.remove(self.stored_name());
        board.slots.retain(|_, objective| objective != self);
        Ok(())
    }
    pub fn criteria<'a>(&self, board: &'a Scoreboard) -> Result<&'a Criteria, ScoreboardError> {
        Ok(&self.get(board)?.criteria)
    }
    pub fn is_modifiable(&self, board: &Scoreboard) -> Result<bool, ScoreboardError> {
        Ok(!self.criteria(board)?.is_read_only())
    }
    pub fn set_display_slot(
        &self,
        board: &mut Scoreboard,
        slot: Option<DisplaySlot>,
    ) -> Result<(), ScoreboardError> {
        self.get(board)?;
        board.slots.retain(|_, objective| objective != self);
        if let Some(slot) = slot {
            board.slots.insert(slot, self.clone());
        }
        Ok(())
    }
    pub fn display_slot(&self, board: &Scoreboard) -> Result<Option<DisplaySlot>, ScoreboardError> {
        self.get(board)?;
        Ok(board
            .slots
            .iter()
            .find_map(|(&slot, objective)| (objective == self).then_some(slot)))
    }
    pub fn score(&self, board: &Scoreboard, entry: &str) -> Result<Score, ScoreboardError> {
        self.get(board)?;
        check_length(entry, ScoreboardError::EntryTooLong)?;
        Ok(Score {
            objective: self.clone(),
            entry: entry.into(),
        })
    }
    pub fn score_for(
        &self,
        board: &Scoreboard,
        holder: &(impl ScoreHolder + ?Sized),
    ) -> Result<Score, ScoreboardError> {
        self.get(board)?;
        Ok(Score {
            objective: self.clone(),
            entry: holder.scoreboard_entry().into(),
        })
    }
    pub fn display_name<'a>(&self, board: &'a Scoreboard) -> Result<&'a str, ScoreboardError> {
        Ok(&self.get(board)?.display_name)
    }
    pub fn set_display_name(
        &self,
        board: &mut Scoreboard,
        name: Option<&str>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.display_name = name.unwrap_or_default().into();
        Ok(())
    }
    pub fn render_type(&self, board: &Scoreboard) -> Result<RenderType, ScoreboardError> {
        Ok(self.get(board)?.render_type)
    }
    pub fn set_render_type(
        &self,
        board: &mut Scoreboard,
        value: RenderType,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.render_type = value;
        Ok(())
    }
    pub fn will_auto_update_display(&self, board: &Scoreboard) -> Result<bool, ScoreboardError> {
        Ok(self.get(board)?.auto_update_display)
    }
    pub fn set_auto_update_display(
        &self,
        board: &mut Scoreboard,
        value: bool,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.auto_update_display = value;
        Ok(())
    }
    pub fn number_format<'a>(
        &self,
        board: &'a Scoreboard,
    ) -> Result<Option<&'a NumberFormat>, ScoreboardError> {
        Ok(self.get(board)?.number_format.as_ref())
    }
    pub fn set_number_format(
        &self,
        board: &mut Scoreboard,
        value: Option<NumberFormat>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.number_format = value;
        Ok(())
    }
}

impl Score {
    pub fn entry(&self) -> &str {
        &self.entry
    }
    pub fn objective(&self) -> &Objective {
        &self.objective
    }
    pub fn scoreboard<'a>(&self, board: &'a Scoreboard) -> Option<&'a Scoreboard> {
        self.objective.scoreboard(board)
    }
    fn get<'a>(&self, board: &'a Scoreboard) -> Result<Option<&'a ScoreData>, ScoreboardError> {
        Ok(self.objective.get(board)?.scores.get(&self.entry))
    }
    fn get_mut<'a>(&self, board: &'a mut Scoreboard) -> Result<&'a mut ScoreData, ScoreboardError> {
        Ok(self
            .objective
            .get_mut(board)?
            .scores
            .entry(self.entry.clone())
            .or_default())
    }
    pub fn value(&self, board: &Scoreboard) -> Result<i32, ScoreboardError> {
        Ok(self.get(board)?.map_or(0, |score| score.value))
    }
    pub fn is_set(&self, board: &Scoreboard) -> Result<bool, ScoreboardError> {
        Ok(self.get(board)?.is_some())
    }
    pub fn set(&self, board: &mut Scoreboard, value: i32) -> Result<(), ScoreboardError> {
        if !self.objective.is_modifiable(board)? {
            return Err(ScoreboardError::ReadOnly);
        }
        self.get_mut(board)?.value = value;
        Ok(())
    }
    pub fn reset(&self, board: &mut Scoreboard) -> Result<(), ScoreboardError> {
        self.objective.get_mut(board)?.scores.remove(&self.entry);
        Ok(())
    }
    pub fn is_triggerable(&self, board: &Scoreboard) -> Result<bool, ScoreboardError> {
        Ok(self.objective.criteria(board)? == &Criteria::TRIGGER
            && self.get(board)?.is_some_and(|score| score.triggerable))
    }
    pub fn set_triggerable(
        &self,
        board: &mut Scoreboard,
        value: bool,
    ) -> Result<(), ScoreboardError> {
        if self.objective.criteria(board)? != &Criteria::TRIGGER {
            return Err(ScoreboardError::NotATrigger);
        }
        self.get_mut(board)?.triggerable = value;
        Ok(())
    }
    pub fn custom_name<'a>(
        &self,
        board: &'a Scoreboard,
    ) -> Result<Option<&'a str>, ScoreboardError> {
        Ok(self
            .get(board)?
            .and_then(|score| score.custom_name.as_deref()))
    }
    pub fn set_custom_name(
        &self,
        board: &mut Scoreboard,
        value: Option<String>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.custom_name = value;
        Ok(())
    }
    pub fn number_format<'a>(
        &self,
        board: &'a Scoreboard,
    ) -> Result<Option<&'a NumberFormat>, ScoreboardError> {
        Ok(self
            .get(board)?
            .and_then(|score| score.number_format.as_ref()))
    }
    pub fn set_number_format(
        &self,
        board: &mut Scoreboard,
        value: Option<NumberFormat>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.number_format = value;
        Ok(())
    }
}

impl Team {
    fn stored_name(&self) -> &str {
        &self.0.name
    }
    pub fn name<'a>(&'a self, board: &Scoreboard) -> Result<&'a str, ScoreboardError> {
        self.get(board)?;
        Ok(self.stored_name())
    }
    fn get<'a>(&self, board: &'a Scoreboard) -> Result<&'a TeamData, ScoreboardError> {
        board
            .teams
            .get(self.stored_name())
            .filter(|record| record.handle == *self)
            .ok_or(ScoreboardError::Unregistered)
    }
    fn get_mut<'a>(&self, board: &'a mut Scoreboard) -> Result<&'a mut TeamData, ScoreboardError> {
        board
            .teams
            .get_mut(self.stored_name())
            .filter(|record| record.handle == *self)
            .ok_or(ScoreboardError::Unregistered)
    }
    pub fn scoreboard<'a>(&self, board: &'a Scoreboard) -> Option<&'a Scoreboard> {
        self.get(board).ok().map(|_| board)
    }
    pub fn unregister(&self, board: &mut Scoreboard) -> Result<(), ScoreboardError> {
        self.get(board)?;
        if let Some(record) = board.teams.remove(self.stored_name()) {
            for entry in record.entries {
                board.memberships.remove(&entry);
            }
        }
        Ok(())
    }
    pub fn entries<'a>(
        &self,
        board: &'a Scoreboard,
    ) -> Result<&'a BTreeSet<String>, ScoreboardError> {
        Ok(&self.get(board)?.entries)
    }
    pub fn size(&self, board: &Scoreboard) -> Result<usize, ScoreboardError> {
        Ok(self.entries(board)?.len())
    }
    pub fn has_entry(&self, board: &Scoreboard, entry: &str) -> Result<bool, ScoreboardError> {
        Ok(self.entries(board)?.contains(entry))
    }
    pub fn add_entry(&self, board: &mut Scoreboard, entry: &str) -> Result<(), ScoreboardError> {
        if self.get_mut(board)?.entries.insert(entry.into())
            && let Some(previous) = board
                .memberships
                .insert(entry.into(), self.stored_name().into())
            && let Some(record) = board.teams.get_mut(&previous)
        {
            record.entries.remove(entry);
        }
        Ok(())
    }
    pub fn add_entries<'a>(
        &self,
        board: &mut Scoreboard,
        entries: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), ScoreboardError> {
        self.get(board)?;
        for entry in entries {
            self.add_entry(board, entry)?;
        }
        Ok(())
    }
    pub fn remove_entry(
        &self,
        board: &mut Scoreboard,
        entry: &str,
    ) -> Result<bool, ScoreboardError> {
        let removed = self.get_mut(board)?.entries.remove(entry);
        if removed {
            board.memberships.remove(entry);
        }
        Ok(removed)
    }
    pub fn remove_entries<'a>(
        &self,
        board: &mut Scoreboard,
        entries: impl IntoIterator<Item = &'a str>,
    ) -> Result<bool, ScoreboardError> {
        self.get(board)?;
        let mut removed = false;
        for entry in entries {
            removed |= self.remove_entry(board, entry)?;
        }
        Ok(removed)
    }
    pub fn add_holders<'a, T: ScoreHolder + 'a>(
        &self,
        board: &mut Scoreboard,
        holders: impl IntoIterator<Item = &'a T>,
    ) -> Result<(), ScoreboardError> {
        self.add_entries(
            board,
            holders.into_iter().map(ScoreHolder::scoreboard_entry),
        )
    }
    pub fn remove_holders<'a, T: ScoreHolder + 'a>(
        &self,
        board: &mut Scoreboard,
        holders: impl IntoIterator<Item = &'a T>,
    ) -> Result<bool, ScoreboardError> {
        self.remove_entries(
            board,
            holders.into_iter().map(ScoreHolder::scoreboard_entry),
        )
    }
    pub fn has_holder(
        &self,
        board: &Scoreboard,
        holder: &(impl ScoreHolder + ?Sized),
    ) -> Result<bool, ScoreboardError> {
        self.has_entry(board, holder.scoreboard_entry())
    }
    /// Resolves the registered team entries through the host's player lookup.
    /// An exact online lookup provides the forwarding audience.
    pub fn players<T>(
        &self,
        board: &Scoreboard,
        mut resolve: impl FnMut(&str) -> Option<T>,
    ) -> Result<Vec<T>, ScoreboardError> {
        Ok(self
            .entries(board)?
            .iter()
            .filter_map(|entry| resolve(entry))
            .collect())
    }
    pub fn option(
        &self,
        board: &Scoreboard,
        option: TeamOption,
    ) -> Result<OptionStatus, ScoreboardError> {
        Ok(self
            .get(board)?
            .options
            .get(&option)
            .copied()
            .unwrap_or_default())
    }
    pub fn set_option(
        &self,
        board: &mut Scoreboard,
        option: TeamOption,
        status: OptionStatus,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.options.insert(option, status);
        Ok(())
    }
    pub fn name_tag_visibility(
        &self,
        board: &Scoreboard,
    ) -> Result<NameTagVisibility, ScoreboardError> {
        Ok(match self.option(board, TeamOption::NameTagVisibility)? {
            OptionStatus::Always => NameTagVisibility::Always,
            OptionStatus::Never => NameTagVisibility::Never,
            OptionStatus::ForOtherTeams => NameTagVisibility::HideForOtherTeams,
            OptionStatus::ForOwnTeam => NameTagVisibility::HideForOwnTeam,
        })
    }
    pub fn set_name_tag_visibility(
        &self,
        board: &mut Scoreboard,
        value: NameTagVisibility,
    ) -> Result<(), ScoreboardError> {
        self.set_option(
            board,
            TeamOption::NameTagVisibility,
            match value {
                NameTagVisibility::Always => OptionStatus::Always,
                NameTagVisibility::Never => OptionStatus::Never,
                NameTagVisibility::HideForOtherTeams => OptionStatus::ForOtherTeams,
                NameTagVisibility::HideForOwnTeam => OptionStatus::ForOwnTeam,
            },
        )
    }
}

#[derive(Default)]
pub struct ScoreboardManager {
    main: Scoreboard,
}
impl ScoreboardManager {
    pub fn main_scoreboard(&self) -> &Scoreboard {
        &self.main
    }
    pub fn main_scoreboard_mut(&mut self) -> &mut Scoreboard {
        &mut self.main
    }
    pub fn new_scoreboard(&self) -> Scoreboard {
        Scoreboard::default()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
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
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum DisplaySlot {
    PlayerList,
    Sidebar,
    BelowName,
    SidebarTeamBlack,
    SidebarTeamDarkBlue,
    SidebarTeamDarkGreen,
    SidebarTeamDarkAqua,
    SidebarTeamDarkRed,
    SidebarTeamDarkPurple,
    SidebarTeamGold,
    SidebarTeamGray,
    SidebarTeamDarkGray,
    SidebarTeamBlue,
    SidebarTeamGreen,
    SidebarTeamAqua,
    SidebarTeamRed,
    SidebarTeamLightPurple,
    SidebarTeamYellow,
    SidebarTeamWhite,
}
impl DisplaySlot {
    pub const ALL: [Self; 19] = [
        Self::PlayerList,
        Self::Sidebar,
        Self::BelowName,
        Self::SidebarTeamBlack,
        Self::SidebarTeamDarkBlue,
        Self::SidebarTeamDarkGreen,
        Self::SidebarTeamDarkAqua,
        Self::SidebarTeamDarkRed,
        Self::SidebarTeamDarkPurple,
        Self::SidebarTeamGold,
        Self::SidebarTeamGray,
        Self::SidebarTeamDarkGray,
        Self::SidebarTeamBlue,
        Self::SidebarTeamGreen,
        Self::SidebarTeamAqua,
        Self::SidebarTeamRed,
        Self::SidebarTeamLightPurple,
        Self::SidebarTeamYellow,
        Self::SidebarTeamWhite,
    ];
    pub const fn id(self) -> &'static str {
        match self {
            Self::PlayerList => "list",
            Self::Sidebar => "sidebar",
            Self::BelowName => "below_name",
            Self::SidebarTeamBlack => "sidebar.team.black",
            Self::SidebarTeamDarkBlue => "sidebar.team.dark_blue",
            Self::SidebarTeamDarkGreen => "sidebar.team.dark_green",
            Self::SidebarTeamDarkAqua => "sidebar.team.dark_aqua",
            Self::SidebarTeamDarkRed => "sidebar.team.dark_red",
            Self::SidebarTeamDarkPurple => "sidebar.team.dark_purple",
            Self::SidebarTeamGold => "sidebar.team.gold",
            Self::SidebarTeamGray => "sidebar.team.gray",
            Self::SidebarTeamDarkGray => "sidebar.team.dark_gray",
            Self::SidebarTeamBlue => "sidebar.team.blue",
            Self::SidebarTeamGreen => "sidebar.team.green",
            Self::SidebarTeamAqua => "sidebar.team.aqua",
            Self::SidebarTeamRed => "sidebar.team.red",
            Self::SidebarTeamLightPurple => "sidebar.team.light_purple",
            Self::SidebarTeamYellow => "sidebar.team.yellow",
            Self::SidebarTeamWhite => "sidebar.team.white",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.id() == id)
    }
}
impl std::fmt::Display for DisplaySlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id())
    }
}
impl Team {
    pub fn display_name<'a>(&self, board: &'a Scoreboard) -> Result<&'a str, ScoreboardError> {
        Ok(&self.get(board)?.display_name)
    }
    pub fn set_display_name(
        &self,
        board: &mut Scoreboard,
        value: Option<&str>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.display_name = value.unwrap_or_default().into();
        Ok(())
    }
    pub fn prefix<'a>(&self, board: &'a Scoreboard) -> Result<&'a str, ScoreboardError> {
        Ok(&self.get(board)?.prefix)
    }
    pub fn set_prefix(
        &self,
        board: &mut Scoreboard,
        value: Option<&str>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.prefix = value.unwrap_or("").into();
        Ok(())
    }
    pub fn suffix<'a>(&self, board: &'a Scoreboard) -> Result<&'a str, ScoreboardError> {
        Ok(&self.get(board)?.suffix)
    }
    pub fn set_suffix(
        &self,
        board: &mut Scoreboard,
        value: Option<&str>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.suffix = value.unwrap_or("").into();
        Ok(())
    }
    pub fn color(&self, board: &Scoreboard) -> Result<Option<TeamColor>, ScoreboardError> {
        Ok(self.get(board)?.color)
    }
    pub fn set_color(
        &self,
        board: &mut Scoreboard,
        value: Option<TeamColor>,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.color = value;
        Ok(())
    }
    pub fn allow_friendly_fire(&self, board: &Scoreboard) -> Result<bool, ScoreboardError> {
        Ok(self.get(board)?.allow_friendly_fire)
    }
    pub fn set_allow_friendly_fire(
        &self,
        board: &mut Scoreboard,
        value: bool,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.allow_friendly_fire = value;
        Ok(())
    }
    pub fn see_friendly_invisibles(&self, board: &Scoreboard) -> Result<bool, ScoreboardError> {
        Ok(self.get(board)?.see_friendly_invisibles)
    }
    pub fn set_see_friendly_invisibles(
        &self,
        board: &mut Scoreboard,
        value: bool,
    ) -> Result<(), ScoreboardError> {
        self.get_mut(board)?.see_friendly_invisibles = value;
        Ok(())
    }
    pub fn has_color(&self, board: &Scoreboard) -> Result<bool, ScoreboardError> {
        Ok(self.color(board)?.is_some())
    }
}
