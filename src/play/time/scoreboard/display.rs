//! PlayerList.updateEntireScoreboard and ServerScoreboard.onScoreChanged.
//! Resolve saved labels and collect displayed rows outside the clock lock.
//! A structural edit carries its own immutable presentation and extends
//! the same ordered journal as scalar changes.
//! Team notifications share this journal to preserve order with score edits.
use super::edit::BoardAction;
use super::teams::TeamChange;
use super::{ScoreCriterion, ScoreState, Snapshot, StatRegistry, Time, data, entries, text};
use crate::commands::TEAM_COLORS as COLORS;
use crate::nbt::{Compound, Tag};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

#[derive(Default)]
pub(in crate::play) struct ScoreCursor {
    private: bool,
    revision: Option<u64>,
    team_revision: u64,
    known_teams: Vec<String>,
    known_objectives: Vec<String>,
    layout_revision: u64,
}

impl ScoreCursor {
    /// Retire only names this connection has actually seen. A return to
    /// main starts a new snapshot even if no native mutation intervened.
    pub(in crate::play) fn assign(&mut self, private: bool) -> Option<ScoreUpdate> {
        if self.private == private {
            return None;
        }
        let old = std::mem::replace(self, Self { private, ..Self::default() });
        let mut changes: Vec<_> = old.known_objectives.into_iter().map(ScoreChange::Remove).collect();
        changes.extend(old.known_teams.into_iter().map(|name| {
            ScoreChange::Team(Arc::new(TeamChange::Remove(name)))
        }));
        Some(ScoreUpdate { changes, objectives: Vec::new() })
    }
}

pub(in crate::play) struct ScoreUpdate {
    pub changes: Vec<ScoreChange>,
    pub objectives: Vec<DisplayObjective>,
}

#[derive(Clone)]
pub(in crate::play) enum ScoreChange {
    Start(Arc<DisplayObjective>),
    Modify(Arc<DisplayObjective>),
    Remove(String),
    Slot(u8, Option<String>),
    Reset(String, Option<String>),
    Team(Arc<TeamChange>),
    Row(DisplayScore),
}

#[derive(Clone)]
pub(in crate::play) struct DisplayObjective {
    pub name: String,
    pub display: Tag,
    pub hearts: bool,
    pub slots: Vec<u8>,
    pub scores: Vec<DisplayScore>,
    pub format: Option<ScoreFormat>,
}

#[derive(Clone)]
pub(in crate::play) struct DisplayScore {
    pub owner: String,
    pub objective: String,
    pub value: i32,
    pub display: Option<Tag>,
    pub format: Option<ScoreFormat>,
}

#[derive(Clone)]
pub(in crate::play) enum ScoreFormat {
    Blank,
    Fixed(Tag),
    Styled(Tag),
}

// DisplaySlot's team slots follow ChatFormatting ids, distinct from dye ids.
pub(super) fn slot(name: &str) -> Option<u8> {
    Some(match name {
        "list" => 0,
        "sidebar" => 1,
        "below_name" => 2,
        _ => {
            let color = name.strip_prefix("sidebar.team.")?;
            3 + COLORS.iter().position(|&id| id == color)? as u8
        }
    })
}

// Accept the literal subset of the shared saved/network codecs. In
// particular, never forward arbitrary saved component trees or events.
fn style(fields: &Compound, except: &str) -> bool {
    fields.iter().all(|(key, value)| {
        if *key == except {
            return true;
        }
        match key.to_string_lossy().as_str() {
            "bold" | "italic" | "underlined" | "strikethrough" | "obfuscated" => {
                matches!(value, Tag::Byte(0 | 1))
            }
            "color" => matches!(value, Tag::String(name) if COLORS.iter().any(|&id| *name == id)),
            _ => false,
        }
    })
}

pub(in crate::play) fn component(tag: &Tag) -> Option<Tag> {
    match tag {
        Tag::String(_) => Some(tag.clone()),
        Tag::Compound(fields) if style(fields, "text") => {
            let value @ Tag::String(_) = fields.get("text")? else {
                return None;
            };
            // ComponentSerialization collapses an unstyled literal.
            Some(if fields.len() == 1 { value } else { tag }.clone())
        }
        _ => {
            // Adventure can encode a styled literal as siblings, including
            // RGB colors. Re-encode through the chat codec before delivery.
            use crate::chat::{ComponentContents, ComponentSerialization};
            let label = ComponentSerialization::from_nbt(tag).ok()?;
            if label.iter().any(|part| {
                !matches!(&part.contents, ComponentContents::Plain(_))
                    || part.style.click_event.is_some()
                    || part.style.hover_event.is_some()
            }) {
                return None;
            }
            ComponentSerialization::to_nbt(&label).ok()
        }
    }
}

pub(super) fn score_component(owner: &str, tag: &Tag) -> Option<Tag> {
    if let Some(label) = component(tag) {
        return Some(label);
    }
    // The native player label adds interactions bound to the score holder.
    // Validate its presentation with the same codec as other saved labels.
    let Tag::Compound(fields) = tag else { return None };
    let Tag::Compound(player) = crate::play::game::command::team::player_label(owner, None).0
    else { unreachable!() };
    let mut plain = fields.clone();
    for key in ["click_event", "hover_event", "insertion"] {
        if fields.get(key) != player.get(key) {
            return None;
        }
        plain.remove(key);
    }
    component(&Tag::Compound(plain))?;
    Some(tag.clone())
}

// Outer None means unsupported. Inner None is a valid absent override.
pub(super) fn format(fields: &Compound) -> Option<Option<ScoreFormat>> {
    let format = match fields.get("format") {
        None => return Some(None),
        Some(Tag::Compound(format)) => format,
        _ => return None,
    };
    let kind = text(format, "type").ok()?;
    Some(Some(
        match kind.strip_prefix("minecraft:").unwrap_or(&kind) {
            "blank" if format.len() == 1 => ScoreFormat::Blank,
            "fixed" if format.len() == 2 => ScoreFormat::Fixed(component(format.get("value")?)?),
            "styled" if style(format, "type") => {
                let mut style = format.clone();
                style.remove("type");
                ScoreFormat::Styled(Tag::Compound(style))
            }
            _ => return None,
        },
    ))
}

fn objective(
    fields: &Compound,
    slots: &mut HashMap<String, Vec<u8>>,
    stats: &StatRegistry,
) -> Option<DisplayObjective> {
    let name = text(fields, "Name").ok()?;
    let mut slots = slots.remove(&name)?;
    if name.encode_utf16().count() > 32767
        || !matches!(fields.get("display_auto_update"), None | Some(Tag::Byte(0 | 1)))
    {
        return None;
    }
    match fields.get("CriteriaName") {
        None => {} // Objective.Packed defaults to dummy.
        Some(Tag::String(id)) if ScoreCriterion::parse(&id.to_string_lossy(), stats).is_some() => {}
        _ => return None,
    }
    let hearts = match fields.get("RenderType") {
        None => false,
        Some(Tag::String(id)) if *id == "integer" => false,
        Some(Tag::String(id)) if *id == "hearts" => true,
        _ => return None,
    };
    slots.sort_unstable();
    Some(DisplayObjective {
        name,
        slots,
        hearts,
        display: component(fields.get("DisplayName")?)?,
        format: format(fields)?,
        scores: Vec::new(),
    })
}

const HISTORY: usize = 1024;

#[derive(Clone)]
enum Change {
    Score {
        owner: String,
        objective: String,
        score: ScoreState,
    },
    Packet(ScoreChange),
}

#[derive(Default)]
pub(super) struct Presentation {
    objectives: Arc<[DisplayObjective]>,
    revision: u64,
    team_revision: u64,
    recent: VecDeque<Change>,
    layout_revision: u64,
    prepared: Option<Arc<DisplayObjective>>,
}

impl Presentation {
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn load(fields: &Compound, stats: &StatRegistry) -> Option<Self> {
        let Tag::Compound(displays) = fields.get("DisplaySlots")? else {
            return None;
        };
        let mut slots = HashMap::<String, Vec<u8>>::new();
        for (key, value) in displays.iter() {
            if let (Some(id), Tag::String(name)) = (slot(&key.to_string_lossy()), value)
                && let Ok(name) = String::from_utf16(name.as_utf16())
            {
                slots.entry(name).or_default().push(id);
            }
        }
        if slots.is_empty() {
            return None;
        }
        let mut objectives: Vec<_> = entries(fields, "Objectives")
            .ok()?
            .iter()
            .filter_map(|tag| {
                let Tag::Compound(fields) = tag else {
                    return None;
                };
                objective(fields, &mut slots, stats)
            })
            .collect();
        if objectives.is_empty() {
            return None;
        }
        objectives.sort_unstable_by_key(|item| item.slots[0]);
        Some(Self {
            objectives: objectives.into(),
            ..Self::default()
        })
    }

    /// Collect scores against the exact snapshot becoming visible.
    /// Subsequent row changes keep their own positions in the journal.
    pub(super) fn prepare(&mut self, action: &BoardAction, state: &Snapshot) {
        let BoardAction::Display(_, Some(name)) = action else {
            return;
        };
        if let Some(item) = self
            .objectives
            .iter()
            .find(|o| o.name == *name && o.slots.len() == 1)
        {
            let mut start = item.clone();
            start.scores = owners(state)
                .into_iter()
                .filter_map(|owner| render_score(state, owner, name, None))
                .collect();
            self.prepared = Some(Arc::new(start));
        }
    }

    // Called during the atomic swap. Keep the currently published cursor
    // history, even when several structure and score changes share a tick.
    pub(super) fn rebase(&mut self, previous: &mut Self, action: &BoardAction, state: &Snapshot) {
        self.revision = previous.revision;
        self.team_revision = previous.team_revision;
        self.layout_revision = previous.layout_revision;
        self.recent = std::mem::take(&mut previous.recent);
        let old = &previous.objectives;
        let modified = match action {
            BoardAction::PluginObjective(name, _, false) => {
                self.objectives.iter().find(|o| o.name == *name).cloned()
            }
            _ => None,
        };
        let mut emit = |packet| {
            self.append(Change::Packet(packet));
            self.layout_revision = self.layout_revision.wrapping_add(1);
        };
        match action {
            BoardAction::PluginObjective(..) => {
                if let Some(item) = modified {
                    emit(ScoreChange::Modify(Arc::new(item)));
                }
            }
            BoardAction::PluginScore(owner, name, _) => {
                if old.iter().any(|o| o.name == *name)
                    && let Some(row) = render_score(state, owner, name, None)
                {
                    self.append(Change::Packet(ScoreChange::Row(row)));
                }
            }
            BoardAction::Remove(name) => {
                if let Some(item) = old.iter().find(|o| o.name == *name) {
                    // Scoreboard.removeObjective clears slots in enum order.
                    for &slot in item.slots.iter().take(item.slots.len() - 1) {
                        emit(ScoreChange::Slot(slot, None));
                    }
                    emit(ScoreChange::Remove(name.clone()));
                }
            }
            BoardAction::Reset(owner, name) if !old.is_empty() => {
                if !state.source.rows.contains_key(owner) {
                    emit(ScoreChange::Reset(owner.clone(), None));
                } else if let Some(name) = name
                    && old.iter().any(|o| o.name == *name)
                {
                    emit(ScoreChange::Reset(owner.clone(), Some(name.clone())));
                }
            }
            BoardAction::Display(key, next) => {
                let Some(slot) = slot(key) else { return };
                let replace = || ScoreChange::Slot(slot, next.clone());
                if let Some(item) = old.iter().find(|o| o.slots.contains(&slot))
                    && Some(&item.name) != next.as_ref()
                {
                    if item.slots.len() > 1 {
                        emit(replace());
                    } else {
                        emit(ScoreChange::Remove(item.name.clone()));
                    }
                }
                if let Some(name) = next {
                    // ServerScoreboard sends both notifications when
                    // changing between two already tracked objectives.
                    if old.iter().any(|o| o.name == *name) {
                        emit(replace());
                    } else if let Some(start) = self.prepared.take() {
                        self.append(Change::Packet(ScoreChange::Start(start)));
                        self.layout_revision = self.layout_revision.wrapping_add(1);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn changed(&mut self, owner: &str, name: &str, score: &ScoreState) {
        if !self.objectives.iter().any(|o| o.name == name) {
            return;
        };
        self.append(Change::Score {
            owner: owner.into(),
            objective: name.into(),
            score: score.clone(),
        });
    }

    pub(super) fn team_changed(&mut self, changes: &[TeamChange]) {
        for change in changes {
            self.append(Change::Packet(ScoreChange::Team(Arc::new(change.clone()))));
        }
        self.team_revision = self.team_revision.wrapping_add(1);
    }

    fn append(&mut self, change: Change) {
        if self.recent.len() == HISTORY {
            self.recent.pop_front();
        }
        self.recent.push_back(change);
        self.revision = self.revision.wrapping_add(1);
    }

    // A plugin can interleave score changes with other packets. Consume
    // only the journal prefix that was visible at this point in its FIFO.
    fn through(&self, cursor: &mut ScoreCursor, state: &Snapshot, end: u64) -> Option<Read> {
        if cursor.private {
            return None;
        }
        let Some(start) = cursor.revision else {
            return self.read(cursor, state);
        };
        let count = end.wrapping_sub(start);
        let available = self.revision.wrapping_sub(start);
        if count == 0 || count > available {
            return None;
        }
        if end == self.revision || available > self.recent.len() as u64 {
            return self.read(cursor, state);
        }
        let first = self.recent.len() - available as usize;
        let changes = self.recent.range(first..first + count as usize);
        for change in changes.clone() {
            match change {
                Change::Packet(ScoreChange::Start(obj)) => cursor.known_objectives.push(obj.name.clone()),
                Change::Packet(ScoreChange::Remove(name)) => cursor.known_objectives.retain(|id| id != name),
                Change::Packet(ScoreChange::Team(team)) => match team.as_ref() {
                    TeamChange::Add(team) => cursor.known_teams.push(team.name.clone()),
                    TeamChange::Remove(name) => cursor.known_teams.retain(|id| id != name),
                    _ => {}
                },
                _ => {}
            }
        }
        cursor.revision = Some(end);
        Some(Read {
            objectives: self.objectives.clone(),
            state: state.clone(),
            initial: false,
            team_revision: cursor.team_revision,
            layout_revision: cursor.layout_revision,
            changes: Some(changes.cloned().collect()),
        })
    }

    fn read(&self, cursor: &mut ScoreCursor, state: &Snapshot) -> Option<Read> {
        if cursor.private {
            return None;
        }
        let previous = cursor.revision.replace(self.revision);
        if previous == Some(self.revision) {
            return None;
        }
        let changes = previous.and_then(|revision| {
            let count = usize::try_from(self.revision.wrapping_sub(revision)).ok()?;
            let start = self.recent.len().checked_sub(count)?;
            Some(self.recent.range(start..).cloned().collect())
        });
        Some(Read {
            objectives: self.objectives.clone(),
            state: state.clone(),
            initial: previous.is_none(),
            team_revision: self.team_revision,
            layout_revision: self.layout_revision,
            changes,
        })
    }
}

struct Read {
    objectives: Arc<[DisplayObjective]>,
    state: Snapshot,
    initial: bool,
    team_revision: u64,
    changes: Option<Vec<Change>>,
    layout_revision: u64,
}

pub(super) fn owners(state: &Snapshot) -> Vec<&str> {
    let rows = &state.source.rows;
    let mut owners: Vec<_> = rows
        .iter()
        .map(|(name, scores)| {
            let index = scores
                .values()
                .map(|(index, _)| *index)
                .min()
                .unwrap_or_default();
            (name.as_str(), index)
        })
        .collect();
    owners.extend(
        state
            .changes
            .keys()
            .filter(|name| !rows.contains_key(*name))
            .map(|name| (name.as_str(), usize::MAX)),
    );
    // Scoreboard.scoresByName is ConcurrentHashMap(16, 0.5F). The
    // initial capacity is 64, then doubles at 75% occupancy.
    let mut capacity = 64;
    while owners.len() >= capacity * 3 / 4 {
        capacity *= 2;
    }
    owners.sort_by_cached_key(|&(name, index)| {
        let hash = name
            .encode_utf16()
            .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c)));
        (((hash ^ (hash >> 16)) as usize) & (capacity - 1), index)
    });
    owners.into_iter().map(|(name, _)| name).collect()
}

fn render_score(
    state: &Snapshot,
    owner: &str,
    name: &str,
    update: Option<&ScoreState>,
) -> Option<DisplayScore> {
    if owner.encode_utf16().count() > 32767 {
        return None;
    }
    let source = &state.source;
    let saved = source.rows.get(owner).and_then(|row| row.get(name));
    let score = update.cloned().or_else(|| state.score(owner, name))?;
    let display = match score.display.as_deref() {
        None => None,
        Some(label) => Some(score_component(owner, label)?),
    };
    let format = if let Some((index, _)) = saved {
        let scores = entries(data(&source.root).ok()?, "PlayerScores").ok()?;
        let Tag::Compound(fields) = scores.get(*index)? else {
            return None;
        };
        format(fields)?
    } else {
        None
    };
    Some(DisplayScore {
        owner: owner.into(),
        objective: name.into(),
        value: score.value,
        display,
        format,
    })
}

impl Read {
    fn score(&self, owner: &str, name: &str, update: Option<&ScoreState>) -> Option<DisplayScore> {
        render_score(&self.state, owner, name, update)
    }

    fn render(self, cursor: &mut ScoreCursor) -> Option<ScoreUpdate> {
        let mut changes = Vec::new();
        if self.initial || cursor.team_revision != self.team_revision {
            // If the journal wrapped, withdraw stale names before sending
            // a fresh set. Re-adding a team already on the client is invalid.
            let teams = self.state.teams.all();
            if self.changes.is_none() {
                changes.extend(
                    cursor
                        .known_teams
                        .drain(..)
                        .map(|name| ScoreChange::Team(Arc::new(TeamChange::Remove(name)))),
                );
                changes.extend(
                    teams
                        .iter()
                        .cloned()
                        .map(|team| ScoreChange::Team(Arc::new(TeamChange::Add(team)))),
                );
            }
            cursor.team_revision = self.team_revision;
            cursor.known_teams = teams.iter().map(|t| t.name.clone()).collect();
        }
        // A client outside the bounded journal may still know slots
        // that were dropped, or rows that were reset. Retire those
        // objectives before sending the current layout from scratch.
        let rebuild = self.initial || cursor.layout_revision != self.layout_revision;
        if rebuild {
            if self.changes.is_none() {
                changes.extend(cursor.known_objectives.drain(..).map(ScoreChange::Remove));
            }
            cursor.known_objectives = self.objectives.iter().map(|o| o.name.clone()).collect();
            cursor.layout_revision = self.layout_revision;
        }
        let mut objectives = Vec::new();
        if let Some(recent) = &self.changes {
            changes.extend(recent.iter().filter_map(|change| {
                match change {
                    Change::Packet(packet) => Some(packet.clone()),
                    Change::Score {
                        owner,
                        objective,
                        score,
                    } => self
                        .score(owner, objective, Some(score))
                        .map(ScoreChange::Row),
                }
            }));
        } else if !self.objectives.is_empty() {
            let owners = owners(&self.state);
            for objective in self.objectives.iter() {
                let rows = owners
                    .iter()
                    .filter_map(|owner| self.score(owner, &objective.name, None));
                if rebuild {
                    let mut item = objective.clone();
                    item.scores = rows.collect();
                    objectives.push(item);
                } else {
                    // Display slots have not changed. Refresh only the rows.
                    changes.extend(rows.map(ScoreChange::Row));
                }
            }
        }
        (!changes.is_empty() || !objectives.is_empty()).then_some(ScoreUpdate {
            changes,
            objectives,
        })
    }
}

impl Time {
    pub(in crate::play) fn scoreboard_through(&self, cursor: &mut ScoreCursor, end: u64) -> Option<ScoreUpdate> {
        let read = {
            let state = self.0.lock().unwrap();
            let board = &state.scoreboard;
            board.display.through(cursor, &board.state, end)?
        };
        read.render(cursor)
    }

    pub(in crate::play) fn scoreboard(&self, cursor: &mut ScoreCursor) -> Option<ScoreUpdate> {
        let read = {
            let state = self.0.lock().unwrap();
            let board = &state.scoreboard;
            board.display.read(cursor, &board.state)?
        };
        read.render(cursor)
    }
}

#[test]
fn loaded_auto_display_scores_publish_label_only_and_numerical_changes() -> std::io::Result<()> {
    use super::{Award, Board, FILE, write_saved};
    use super::teams::{TeamAction, TeamOption};

    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.flat"), b"Rustolia disposable flat world v1\n")?;
    let string = |text: &str| Tag::String(text.into());
    let objective = Tag::Compound([
        ("Name", string("deaths")),
        ("DisplayName", string("Deaths")),
        ("CriteriaName", string("deathCount")),
        ("display_auto_update", Tag::Byte(1)),
    ].into_iter().collect());
    let row = Tag::Compound([
        ("Name", string("Ada")),
        ("Objective", string("deaths")),
        ("Score", Tag::Int(5)),
        ("Locked", Tag::Byte(1)),
        ("display", string("Stale")),
        ("format", Tag::Compound([("type", string("minecraft:blank"))].into_iter().collect())),
    ].into_iter().collect());
    let fields = Tag::Compound([
        ("Objectives", Tag::List(vec![objective])),
        ("PlayerScores", Tag::List(vec![row])),
        ("DisplaySlots", Tag::Compound([("sidebar", string("deaths"))].into_iter().collect())),
    ].into_iter().collect());
    write_saved(dir.path(), FILE, &[
        ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
        ("data", fields),
    ].into_iter().collect())?;

    let mut board = Board::open(dir.path())?;
    let mut cursor = ScoreCursor::default();
    let poll = |board: &Board, cursor: &mut ScoreCursor| {
        board.display.read(cursor, &board.state)?.render(cursor)
    };
    let initial = poll(&board, &mut cursor).unwrap();
    assert_eq!(initial.objectives[0].scores[0].display, Some(string("Stale")));
    board.update("Ada", ScoreCriterion::Death, Award::Set(5));
    let plain = crate::play::game::command::team::player_label("Ada", None).0;
    let teams = Arc::make_mut(&mut board.state.teams);
    teams.apply(TeamAction::Add("red".into(), None))?;
    teams.apply(TeamAction::Modify("red".into(), TeamOption::Color(Some(12))))?;
    teams.apply(TeamAction::Join("red".into(), "Ada".into()))?;
    let styled = crate::play::game::command::team::player_label("Ada", teams.by_member("Ada")).0;
    board.increment("Ada", ScoreCriterion::Death);
    let changes = poll(&board, &mut cursor).unwrap().changes;
    let [ScoreChange::Row(first), ScoreChange::Row(second)] = changes.as_slice() else {
        panic!("expected two score updates");
    };
    assert_eq!((first.value, first.display.as_ref()), (5, Some(&plain)));
    assert_eq!((second.value, second.display.as_ref()), (6, Some(&styled)));
    assert!(matches!(second.format, Some(ScoreFormat::Blank)));

    board.snapshot().unwrap().save()?;
    let reopened = Board::open(dir.path())?;
    let score = reopened.state.score("Ada", "deaths").unwrap();
    assert_eq!((score.value, score.locked, score.display.as_deref()), (6, true, Some(&styled)));
    let reopened_display = poll(&reopened, &mut ScoreCursor::default()).unwrap();
    assert_eq!(reopened_display.objectives[0].scores[0].display.as_ref(), Some(&styled));
    Ok(())
}

#[test]
fn scoreboard_kills_use_opposing_team_colors_and_preserve_credit_order() -> std::io::Result<()> {
    use super::Board;
    use super::edit::{BoardAction::*, commit};
    use super::teams::{TeamAction, TeamOption};

    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let mut board = Board::open(dir.path())?;
    for (slot, name, criterion) in [
        ("sidebar", "all", "totalKillCount"),
        ("list", "pvp", "playerKillCount"),
        ("sidebar.team.red", "blue", "teamkill.dark_blue"),
        ("below_name", "red", "killedByTeam.red"),
    ] {
        commit(
            &mut board,
            Add(name.into(), criterion.into(), Tag::String(name.into())),
        )?;
        commit(&mut board, Display(slot.into(), Some(name.into())))?;
    }
    commit(&mut board, Set("Ada".into(), "pvp".into(), i32::MAX))?;
    let teams = Arc::make_mut(&mut board.state.teams);
    for (player, id) in [("Ada", 12), ("Ben", 1)] {
        teams.apply(TeamAction::Add(player.into(), None))?;
        teams.apply(TeamAction::Modify(
            player.into(),
            TeamOption::Color(Some(id)),
        ))?;
        teams.apply(TeamAction::Join(player.into(), player.into()))?;
    }
    let poll = |board: &Board, cursor: &mut ScoreCursor| {
        board.display.read(cursor, &board.state)?.render(cursor)
    };
    let mut cursor = ScoreCursor::default();
    assert_eq!(poll(&board, &mut cursor).unwrap().objectives.len(), 4);
    board.player_kill("Ada", "Ada");
    assert!(poll(&board, &mut cursor).is_none());
    board.increment("Ada", ScoreCriterion::TotalKill);
    board.player_kill("Ada", "Ben");
    let changes = poll(&board, &mut cursor).unwrap().changes;
    let scores = changes
        .iter()
        .map(|change| {
            let ScoreChange::Row(row) = change else {
                panic!("expected a kill score");
            };
            (row.owner.as_str(), row.objective.as_str(), row.value)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        scores,
        [
            ("Ada", "all", 1),
            ("Ada", "all", 2),
            ("Ada", "pvp", i32::MIN),
            ("Ada", "blue", 1),
            ("Ben", "red", 1),
        ]
    );
    board.snapshot().unwrap().save()?;
    let mut board = Board::open(dir.path())?;
    board.player_kill("Ada", "Ben");
    assert_eq!(board.state.score("Ada", "blue").unwrap().value, 2);
    assert_eq!(board.state.score("Ben", "red").unwrap().value, 2);
    Ok(())
}

#[test]
fn scoreboard_overrun_refreshes_rows_and_keeps_unsupported_labels_off_wire() -> std::io::Result<()>
{
    use super::{Board, DATA_VERSION, FILE, write_saved};
    fn fields<const N: usize>(entries: [(&str, Tag); N]) -> Tag {
        Tag::Compound(entries.into_iter().collect())
    }
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.terrain"),
        crate::generation::MARKER,
    )?;
    let objective = fields([
        ("Name", Tag::String("d".into())),
        ("DisplayName", Tag::String("Deaths".into())),
        ("CriteriaName", Tag::String("deathCount".into())),
    ]);
    let unknown = fields([("type", Tag::String("custom:counter".into()))]);
    let row = fields([
        ("Objective", Tag::String("d".into())),
        ("Name", Tag::String("Pat".into())),
        ("format", unknown.clone()),
    ]);
    let content = fields([
        ("Objectives", Tag::List(vec![objective])),
        (
            "DisplaySlots",
            fields([("sidebar", Tag::String("d".into()))]),
        ),
        ("PlayerScores", Tag::List(vec![row])),
    ]);
    let root = [("DataVersion", Tag::Int(DATA_VERSION)), ("data", content)]
        .into_iter()
        .collect();
    write_saved(dir.path(), FILE, &root)?;
    let mut board = Board::open(dir.path())?;
    let mut cursor = ScoreCursor::default();
    let poll = |board: &Board, cursor: &mut ScoreCursor| {
        board.display.read(cursor, &board.state)?.render(cursor)
    };
    let initial = poll(&board, &mut cursor).unwrap().objectives;
    assert_eq!(initial.len(), 1);
    assert!(initial[0].scores.is_empty());
    board.increment("Pat", ScoreCriterion::Death);
    assert!(poll(&board, &mut cursor).is_none());
    for _ in 0..=HISTORY {
        board.increment("Lee", ScoreCriterion::Death);
    }
    let rows = poll(&board, &mut cursor).unwrap().changes;
    let [ScoreChange::Row(row)] = rows.as_slice() else {
        panic!()
    };
    assert_eq!(row.owner, "Lee");
    assert_eq!(row.value, HISTORY as i32 + 1);
    assert!(poll(&board, &mut cursor).is_none());
    let saved = board.snapshot().unwrap().save()?;
    let Tag::Compound(pat) = &entries(data(&saved)?, "PlayerScores")?[0] else {
        panic!()
    };
    assert_eq!(pat.get("format"), Some(&unknown));
    assert_eq!(pat.get("Score"), Some(&Tag::Int(1)));
    Ok(())
}

#[test]
fn plugin_message_boundaries_preserve_each_interleaved_main_score() -> std::io::Result<()> {
    use super::Board;
    use super::edit::{BoardAction::*, commit};

    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.flat"), b"Rustolia disposable flat world v1\n")?;
    let mut board = Board::open(dir.path())?;
    let mut cursor = ScoreCursor::default();
    let initial = board.display.read(&mut cursor, &board.state).unwrap();
    assert!(initial.render(&mut cursor).is_none());
    commit(&mut board, Add("burst".into(), "dummy".into(), Tag::String("Burst".into())))?;
    commit(&mut board, Display("sidebar".into(), Some("burst".into())))?;
    let start = board.display.revision();
    for value in 1..=300 {
        commit(&mut board, Set("entry".into(), "burst".into(), value))?;
    }
    let read = |cursor: &mut ScoreCursor, end| {
        board.display.through(cursor, &board.state, end)?.render(cursor)
    };
    assert!(matches!(&read(&mut cursor, start).unwrap().changes[..], [ScoreChange::Start(_)]));
    for value in 1..=300 {
        let update = read(&mut cursor, start + value).unwrap();
        assert!(matches!(&update.changes[..], [ScoreChange::Row(row)] if row.value == value as i32));
    }
    assert!(read(&mut cursor, start).is_none());
    assert!(board.display.read(&mut cursor, &board.state).is_none());
    Ok(())
}

#[test]
fn assigned_private_viewer_retires_main_and_rejoins_from_current_snapshot() -> std::io::Result<()> {
    use super::Board;
    use super::edit::{BoardAction::*, commit};
    use super::teams::TeamAction;

    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.flat"), b"Rustolia disposable flat world v1\n")?;
    let mut board = Board::open(dir.path())?;
    commit(&mut board, Add("hp".into(), "health".into(), Tag::String("HP".into())))?;
    commit(&mut board, Display("sidebar".into(), Some("hp".into())))?;
    Arc::make_mut(&mut board.state.teams).apply(TeamAction::Add("red".into(), None))?;
    let poll = |board: &Board, cursor: &mut ScoreCursor| {
        board.display.read(cursor, &board.state)?.render(cursor)
    };
    let mut viewer = ScoreCursor::default();
    let mut peer = ScoreCursor::default();
    for cursor in [&mut viewer, &mut peer] {
        assert_eq!(poll(&board, cursor).unwrap().objectives.len(), 1);
    }
    let clear = viewer.assign(true).unwrap();
    assert!(matches!(&clear.changes[..], [ScoreChange::Remove(name), ScoreChange::Team(team)]
        if name == "hp" && matches!(team.as_ref(), TeamChange::Remove(id) if id == "red")));
    assert!(viewer.assign(true).is_none());
    board.update("Ada", ScoreCriterion::Vital(0), super::Award::Set(17));
    assert!(poll(&board, &mut viewer).is_none());
    assert!(matches!(&poll(&board, &mut peer).unwrap().changes[..], [ScoreChange::Row(row)] if row.value == 17));
    viewer.assign(false).unwrap();
    let restored = poll(&board, &mut viewer).unwrap();
    assert_eq!(restored.objectives[0].scores[0].value, 17);
    assert_eq!(restored.changes.len(), 1);
    assert!(poll(&board, &mut viewer).is_none());
    Ok(())
}
