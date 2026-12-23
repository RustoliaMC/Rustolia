//! Loaded global objectives serviced by ServerPlayer.doTick, die and awardKillScore.
//! Retain the original NBT for unmodified data and unsupported components.
//! Only materialize the new file off the tick thread.
pub(super) mod display;
pub(in crate::play) mod edit;
pub(in crate::play) mod teams;

use super::Time;
use crate::chunk::DATA_VERSION;
use crate::commands::ScoreCriterion;
use crate::level::saved::{data, lab_is_copy, read_saved, write_saved};
use crate::level::{LevelSave, LevelSource};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::registry::StatRegistry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use teams::{TeamAction, TeamChange, Teams};

const FILE: &str = "scoreboard.dat";

#[derive(Default)]
struct Source {
    stats: StatRegistry,
    directory: PathBuf,
    root: Arc<Compound>,
    rows: HashMap<String, HashMap<String, (usize, ScoreState)>>,
    objective_capacity: usize,
    objective_order: Vec<usize>,
}

// Changes relative to Source, not relative to the most recent save.
type Changes = BTreeMap<String, BTreeMap<String, ScoreState>>;

// Score construction and the saved-data codec have different defaults.
// A new row starts locked, but an omitted Locked field loads as false.
#[derive(Clone, PartialEq, Eq)]
struct ScoreState {
    value: i32,
    locked: bool,
    display: Option<Arc<Tag>>,
}
impl Default for ScoreState {
    fn default() -> Self {
        Self {
            value: 0,
            locked: true,
            display: None,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Snapshot {
    source: Arc<Source>,
    changes: Arc<Changes>,
    teams: Arc<Teams>,
    persisted: Option<Arc<Compound>>,
}

#[derive(Default)]
pub(super) struct Board {
    plugins: PluginBoards,
    has_statistics: bool,
    objectives: HashMap<ScoreCriterion, Vec<(String, bool)>>,
    display: display::Presentation,
    state: Snapshot,
    dirty: bool,
}

// The JVM caches a read view of the main board. Only private objectives
// consume these awards. Coalesce per holder without losing reset/add order.
#[derive(Default)]
struct PluginBoards {
    revision: i32,
    subscriptions: HashMap<ScoreCriterion, String>,
    pending: BTreeMap<(String, String), Award>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Award {
    Add(i32),
    Set(i32),
}

impl Award {
    fn apply(self, old: i32) -> i32 {
        match self {
            Self::Set(n) => n,
            Self::Add(n) => old.wrapping_add(n),
        }
    }
}

impl PluginBoards {
    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1) & i32::MAX;
    }

    fn award(&mut self, owner: &str, criterion: ScoreCriterion, award: Award) {
        let Some(name) = self.subscriptions.get(&criterion) else { return };
        let current = self.pending.entry((name.clone(), owner.into())).or_insert(Award::Add(0));
        *current = match (*current, award) {
            (Award::Add(a), Award::Add(b)) => Award::Add(a.wrapping_add(b)),
            (Award::Set(a), op) => Award::Set(op.apply(a)),
            (_, value) => value,
        };
    }
}

impl super::GameRuleAccess {
    /// Export one coherent save-codec view. Serialization never holds the clock lock.
    pub fn scoreboard_snapshot(&self, known: i32) -> Option<Vec<u8>> {
        let live = self.state.upgrade()?;
        let (state, revision) = {
            let guard = live.lock().ok()?;
            let board = &guard.scoreboard;
            if board.plugins.revision == known {
                return Some(Vec::new());
            }
            (board.state.clone(), board.plugins.revision)
        };
        let mut root = state.materialize();
        let mut bytes = revision.to_be_bytes().to_vec();
        bytes.extend(crate::nbt::write_network(&root.remove("data")?).ok()?);
        Some(bytes)
    }

    pub fn scoreboard_criteria(&self, name: &str, enabled: bool) -> Option<()> {
        let live = self.state.upgrade()?;
        let mut guard = live.lock().ok()?;
        let board = &mut guard.scoreboard;
        let criterion = ScoreCriterion::parse(name, &board.state.source.stats)?;
        if criterion == ScoreCriterion::Manual {
            return None;
        }
        if enabled {
            board.plugins.subscriptions.insert(criterion, name.into());
        } else {
            board.plugins.subscriptions.remove(&criterion);
            board.plugins.pending.retain(|(key, _), _| key != name);
        }
        Some(())
    }

    pub fn scoreboard_awards(&self) -> Option<Vec<u8>> {
        let live = self.state.upgrade()?;
        let pending = std::mem::take(&mut live.lock().ok()?.scoreboard.plugins.pending);
        let mut bytes = Vec::new();
        for ((criterion, owner), award) in pending {
            crate::protocol::put_string(&mut bytes, &criterion);
            crate::protocol::put_string(&mut bytes, &owner);
            bytes.push(u8::from(matches!(award, Award::Set(_))));
            bytes.extend(award.apply(0).to_be_bytes());
        }
        Some(bytes)
    }
}

fn entries<'a>(data: &'a Compound, key: &str) -> io::Result<&'a [Tag]> {
    match data.get(key) {
        None => Ok(&[]),
        Some(Tag::List(entries)) => Ok(entries),
        _ => Err(invalid("invalid scoreboard list")),
    }
}

fn text(fields: &Compound, key: &str) -> io::Result<String> {
    let Some(Tag::String(value)) = fields.get(key) else {
        return Err(invalid("missing scoreboard name"));
    };
    String::from_utf16(value.as_utf16()).map_err(|_| invalid("invalid scoreboard name"))
}

impl Board {
    #[cfg(test)]
    pub(super) fn open(directory: &Path) -> io::Result<Self> {
        Self::open_with_registry(directory, StatRegistry::default())
    }

    pub(super) fn open_with_registry(directory: &Path, stats: StatRegistry) -> io::Result<Self> {
        let copy = lab_is_copy(directory)?;
        let directory = directory.canonicalize()?;
        let local = read_saved(&directory, FILE)?.map(Arc::new);
        let imported = if local.is_none() && copy {
            let world = directory.join("world");
            let save = LevelSave::inspect(&world)?;
            save.metadata.require_current()?;
            if save.source != LevelSource::Primary {
                return Err(invalid(
                    "missing primary level metadata for scoreboard import",
                ));
            }
            read_saved(&world, FILE)?
        } else {
            None
        };
        // SavedDataStorage.computeIfAbsent marks a new board dirty.
        let dirty = local.is_none() && imported.is_none();
        let root = local
            .clone()
            .or_else(|| imported.map(Arc::new))
            .unwrap_or_else(|| {
                Arc::new(
                    [
                        ("DataVersion", Tag::Int(DATA_VERSION)),
                        ("data", Tag::Compound(Compound::new())),
                    ]
                    .into_iter()
                    .collect(),
                )
            });
        Self::from_snapshot_data(directory, root, local, dirty, 16, stats)
    }

    fn from_snapshot_data(
        directory: PathBuf,
        root: Arc<Compound>,
        local: Option<Arc<Compound>>,
        dirty: bool,
        mut objective_capacity: usize,
        stats: StatRegistry,
    ) -> io::Result<Self> {
        let fields = data(&root)?;
        let mut table = Vec::new();
        let mut names = HashSet::new();
        for (index, entry) in entries(fields, "Objectives")?.iter().enumerate() {
            let Tag::Compound(row) = entry else {
                return Err(invalid("invalid scoreboard objective"));
            };
            let name = text(row, "Name")?;
            if !names.insert(name.clone())
                || !matches!(
                    row.get("DisplayName"),
                    Some(Tag::String(_) | Tag::Compound(_) | Tag::List(_))
                )
            {
                return Err(invalid("invalid or duplicate scoreboard objective"));
            }
            // Canvas uses SWMRHashTable(16, 0.5). Insertion appends to a
            // chain, but a resize prepends during transfer. Keys sharing
            // a final bucket also shared every smaller bucket, so reverse
            // the prefix at each resize and group by final bucket once.
            table.push((index, name, row));
            if table.len() > objective_capacity / 2 {
                table.reverse();
                objective_capacity *= 2;
            }
        }
        table.sort_by_cached_key(|(_, name, _)| teams::hash(name) & (objective_capacity - 1));
        let mut objective_order = Vec::with_capacity(table.len());
        let mut objectives = HashMap::<_, Vec<_>>::new();
        for (index, name, row) in table {
            objective_order.push(index);
            let auto_display = match row.get("display_auto_update") {
                Some(Tag::Byte(1)) => true,
                None | Some(Tag::Byte(0)) => false,
                _ => continue,
            };
            // Scoreboard.forAllObjectives visits matching rows in the same
            // SWMRHashTable order. Keep that order within each criterion.
            if let Some(Tag::String(id)) = row.get("CriteriaName")
                && let Some(criterion) = ScoreCriterion::parse(&id.to_string_lossy(), &stats)
                && criterion != ScoreCriterion::Manual
            {
                objectives.entry(criterion).or_default().push((name, auto_display));
            }
        }
        let mut rows = HashMap::<String, HashMap<_, _>>::new();
        for (index, entry) in entries(fields, "PlayerScores")?.iter().enumerate() {
            let Tag::Compound(row) = entry else {
                return Err(invalid("invalid scoreboard entry"));
            };
            let locked = match row.get("Locked") {
                Some(Tag::Byte(1)) => true,
                None | Some(Tag::Byte(0)) => false,
                _ => return Err(invalid("invalid scoreboard lock")),
            };
            let value = match row.get("Score") {
                Some(Tag::Int(value)) => *value,
                None => 0,
                _ => return Err(invalid("invalid scoreboard value")),
            };
            let owner = rows.entry(text(row, "Name")?).or_default();
            if owner
                .insert(
                    text(row, "Objective")?,
                    (index, ScoreState {
                        value,
                        locked,
                        display: row.get("display").cloned().map(Arc::new),
                    }),
                )
                .is_some()
            {
                return Err(invalid("duplicate scoreboard entry"));
            }
        }
        Ok(Self {
            plugins: PluginBoards::default(),
            has_statistics: objectives
                .keys()
                .any(|c| matches!(c, ScoreCriterion::Statistic(_))),
            objectives,
            display: display::Presentation::load(fields, &stats).unwrap_or_default(),
            state: Snapshot {
                teams: Arc::new(Teams::load(fields)),
                source: Arc::new(Source {
                    stats,
                    directory,
                    root,
                    rows,
                    objective_capacity,
                    objective_order,
                }),
                changes: Arc::default(),
                persisted: local,
            },
            dirty,
        })
    }

    fn update(&mut self, owner: &str, criterion: ScoreCriterion, score: Award) {
        self.plugins.award(owner, criterion, score);
        let Some(names) = self.objectives.get(&criterion) else {
            return;
        };
        let mut label = None;
        for (name, auto_display) in names {
            let previous = self.state.score(owner, name);
            let mut next = previous.clone().unwrap_or_default();
            next.value = score.apply(next.value);
            if *auto_display {
                next.display = Some(label.get_or_insert_with(|| {
                    Arc::new(crate::play::game::command::team::player_label(
                        owner, self.state.teams.by_member(owner),
                    ).0)
                }).clone());
            }
            if previous.as_ref() != Some(&next) {
                self.display.changed(owner, name, &next);
                Arc::make_mut(&mut self.state.changes)
                    .entry(owner.into())
                    .or_default()
                    .insert(name.clone(), next);
                self.plugins.changed();
                self.dirty = true;
            }
        }
    }

    fn increment(&mut self, owner: &str, criterion: ScoreCriterion) {
        self.update(owner, criterion, Award::Add(1));
    }

    fn player_kill(&mut self, killer: &str, victim: &str) {
        if killer == victim {
            return;
        }
        // ServerPlayer.awardKillScore and handleTeamKill credit the two
        // opposing holders according to the *other* player's team color.
        self.increment(killer, ScoreCriterion::TotalKill);
        self.increment(killer, ScoreCriterion::PlayerKill);
        if let Some(color) = self.state.teams.by_member(victim).and_then(|t| t.color) {
            self.increment(killer, ScoreCriterion::TeamKill(color));
        }
        if let Some(color) = self.state.teams.by_member(killer).and_then(|t| t.color) {
            self.increment(victim, ScoreCriterion::KilledByTeam(color));
        }
    }

    pub(super) fn snapshot(&self) -> Option<Snapshot> {
        self.dirty.then(|| self.state.clone())
    }

    pub(super) fn saved(&mut self, snapshot: &Snapshot, root: Arc<Compound>) {
        self.state.persisted = Some(root);
        if Arc::ptr_eq(&snapshot.source, &self.state.source)
            && Arc::ptr_eq(&snapshot.changes, &self.state.changes)
            && Arc::ptr_eq(&snapshot.teams, &self.state.teams)
        {
            self.dirty = false;
        }
    }
}

impl Snapshot {
    fn score(&self, owner: &str, name: &str) -> Option<ScoreState> {
        self.changes
            .get(owner)
            .and_then(|scores| scores.get(name))
            .cloned()
            .or_else(|| {
                self.source
                    .rows
                    .get(owner)?
                    .get(name)
                    .map(|(_, score)| score.clone())
            })
    }

    fn materialize(&self) -> Compound {
        let mut root = self.source.root.as_ref().clone();
        let Some(Tag::Compound(data)) = root.get_mut("data") else {
            unreachable!()
        };
        // Scoreboard.packObjectives streams values in bucket order. Move
        // whole records, including any criteria and tags we don't edit.
        let order = &self.source.objective_order;
        if !order.is_sorted()
            && let Some(Tag::List(rows)) = data.get_mut("Objectives")
        {
            *rows = order
                .iter()
                .map(|&i| std::mem::replace(&mut rows[i], Tag::End))
                .collect();
        }
        self.teams.store(data);
        if !self.changes.is_empty() {
            if data.get("PlayerScores").is_none() {
                data.insert("PlayerScores", Tag::List(Vec::new()));
            }
            let Some(Tag::List(scores)) = data.get_mut("PlayerScores") else {
                unreachable!()
            };
            for (owner, changes) in self.changes.iter() {
                for (objective, ScoreState { value, locked, display }) in changes {
                    let entry = self
                        .source
                        .rows
                        .get(owner)
                        .and_then(|rows| rows.get(objective));
                    let index = if let Some((index, _)) = entry {
                        *index
                    } else {
                        let mut row = Compound::new();
                        row.insert("Name", Tag::String(owner.as_str().into()));
                        row.insert("Objective", Tag::String(objective.as_str().into()));
                        scores.push(Tag::Compound(row));
                        scores.len() - 1
                    };
                    let Tag::Compound(row) = &mut scores[index] else {
                        unreachable!()
                    };
                    // Preserve explicit false in pre-existing unedited fields.
                    if *locked {
                        row.insert("Locked", Tag::Byte(1));
                    } else if entry.is_some_and(|(_, previous)| previous.locked) {
                        row.remove("Locked");
                    }
                    if *value == 0 {
                        row.remove("Score");
                    } else {
                        row.insert("Score", Tag::Int(*value));
                    }
                    if let Some(display) = display {
                        row.insert("display", display.as_ref().clone());
                    }
                }
            }
        }
        root
    }

    pub(super) fn save(&self) -> io::Result<Arc<Compound>> {
        let root = self.materialize();
        let directory = &self.source.directory;
        let current = read_saved(directory, FILE)?;
        // Never overwrite a different or unrecognized file that appeared
        // since loading. An already-renamed snapshot can retry a failed sync.
        if current.as_ref() != self.persisted.as_deref() && current.as_ref() != Some(&root) {
            return Err(invalid("scoreboard changed on disk during play"));
        }
        write_saved(directory, FILE, &root)?;
        Ok(Arc::new(root))
    }
}

impl Time {
    pub(in crate::play) fn teams(&self) -> Arc<Teams> {
        self.0.lock().unwrap().scoreboard.state.teams.clone()
    }

    /// Prepare the edit off the clock lock. The expected snapshot includes
    /// the state used for command validation and feedback. A competing
    /// owner can win the race, in which case the caller must revalidate.
    pub(in crate::play) fn change_team(
        &self,
        expected: &Arc<Teams>,
        action: TeamAction,
    ) -> io::Result<Option<Vec<TeamChange>>> {
        let mut next = (**expected).clone();
        let result = next.apply(action);
        let mut state = self.0.lock().unwrap();
        let board = &mut state.scoreboard;
        if !Arc::ptr_eq(expected, &board.state.teams) {
            return Ok(None);
        }
        let changes = result?;
        board.state.teams = Arc::new(next);
        board.plugins.changed();
        // Canvas's one-argument leave mutates membership without calling
        // ServerScoreboard.setDirty. It is included in the next dirty save.
        if !changes.is_empty() {
            board.display.team_changed(&changes);
            board.dirty = true;
        }
        Ok(Some(changes))
    }

    pub(in crate::play) fn score_vitals(&self, owner: &str, values: [i32; 6]) {
        // Health, food, air, armor, experience and level in doTick order.
        let mut state = self.0.lock().unwrap();
        for (i, value) in values.into_iter().enumerate() {
            state
                .scoreboard
                .update(owner, ScoreCriterion::Vital(i), Award::Set(value));
        }
    }

    /// ServerPlayer awards the supplied count independently of whether
    /// ServerStatsCounter persisted it. ScoreAccess.reset writes a zero
    /// and retains the row, lock, display and number-format overrides.
    pub(in crate::play) fn score_statistic(
        &self,
        owner: &str,
        stat_type: &str,
        key: &str,
        amount: Option<i32>,
    ) {
        self.update_statistic_score(owner, stat_type, key, amount.map_or(Award::Set(0), Award::Add));
    }

    pub(in crate::play) fn set_statistic_score(
        &self,
        owner: &str,
        stat_type: &str,
        key: &str,
        value: i32,
    ) {
        self.update_statistic_score(owner, stat_type, key, Award::Set(value));
    }

    fn update_statistic_score(
        &self,
        owner: &str,
        stat_type: &str,
        key: &str,
        update: Award,
    ) {
        let mut state = self.0.lock().unwrap();
        let board = &mut state.scoreboard;
        if (board.has_statistics || !board.plugins.subscriptions.is_empty())
            && let Some(id) = board.state.source.stats.id(stat_type, key)
        {
            board.update(owner, ScoreCriterion::Statistic(id), update);
        }
    }

    pub(in crate::play) fn score_death(&self, owner: &str) {
        self.0
            .lock()
            .unwrap()
            .scoreboard
            .increment(owner, ScoreCriterion::Death);
    }

    pub(in crate::play) fn score_player_kill(&self, killer: &str, victim: &str) {
        self.0
            .lock()
            .unwrap()
            .scoreboard
            .player_kill(killer, victim);
    }

    pub(in crate::play) fn score_mob_kill(&self, killer: &str) {
        self.0
            .lock()
            .unwrap()
            .scoreboard
            .increment(killer, ScoreCriterion::TotalKill);
    }
}

#[test]
fn scoreboard_copy_stale_ack_and_foreign_replacement() -> io::Result<()> {
    use crate::level::{ANVIL_VERSION, COPY_MARKER};
    use crate::nbt::encode_gzip_save;
    use std::fs;

    fn fields<const N: usize>(fields: [(&str, Tag); N]) -> Tag {
        Tag::Compound(fields.into_iter().collect())
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let copy = root.join("world");
    fs::write(root.join("rustolia.copy"), COPY_MARKER)?;
    fs::create_dir_all(copy.join("data/minecraft"))?;
    let level = fields([
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("Version", fields([("Id", Tag::Int(DATA_VERSION))])),
        ("version", Tag::Int(ANVIL_VERSION)),
    ]);
    fs::write(
        copy.join("level.dat"),
        encode_gzip_save(&[("Data", level)].into_iter().collect())?,
    )?;
    let board = |score| {
        let objective = fields([
            ("Name", Tag::String("n".into())),
            ("DisplayName", Tag::String("Deaths".into())),
            ("CriteriaName", Tag::String("deathCount".into())),
        ]);
        let row = fields([
            ("Name", Tag::String("Pat".into())),
            ("Objective", Tag::String("n".into())),
            ("Score", score),
            ("custom", Tag::LongArray(vec![4, 9])),
        ]);
        let data = fields([
            ("Objectives", Tag::List(vec![objective])),
            ("PlayerScores", Tag::List(vec![row])),
            ("Other", Tag::Byte(1)),
        ]);
        [("DataVersion", Tag::Int(DATA_VERSION)), ("data", data)]
            .into_iter()
            .collect::<Compound>()
    };
    let original = encode_gzip_save(&board(Tag::Int(5)))?;
    let source = copy.join("data/minecraft").join(FILE);
    let target = root.join("data/minecraft").join(FILE);
    fs::write(&source, &original)?;
    let mut live = Board::open(root)?;
    assert!(live.snapshot().is_none());
    live.increment("Pat", ScoreCriterion::Death);
    let first = live.snapshot().unwrap();
    live.increment("Pat", ScoreCriterion::Death);
    live.saved(&first, first.save()?);
    let second = live.snapshot().unwrap();
    assert_eq!(read_saved(root, FILE)?, Some(board(Tag::Int(6))));
    let broken = encode_gzip_save(&board(Tag::String("unknown".into())))?;
    fs::write(&target, &broken)?;
    assert!(Board::open(root).is_err());
    assert!(second.save().is_err());
    assert_eq!(fs::read(&target)?, broken);
    fs::write(&target, encode_gzip_save(&board(Tag::Int(6)))?)?;
    live.saved(&second, second.save()?);
    assert!(live.snapshot().is_none());
    assert_eq!(read_saved(root, FILE)?, Some(board(Tag::Int(7))));
    assert_eq!(fs::read(source)?, original);
    Ok(())
}
