//! Command transactions use a snapshot for both feedback and validation.
//! Build structural edits outside the clock lock, then check that the
//! objectives and all scores still match the view the command observed.
use super::*;
use crate::commands::{ScoreOperation, TriggerAction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::play) enum BoardAction {
    Add(String, String, Tag),
    PluginObjective(String, Tag, bool),
    PluginScore(String, String, Tag),
    PluginTeam(String, Option<Tag>),
    Remove(String),
    Display(String, Option<String>),
    Set(String, String, i32),
    AddScore(String, String, i32),
    RemoveScore(String, String, i32),
    Reset(String, Option<String>),
    Enable(String, String),
    Trigger(String, String, TriggerAction),
    Operation {
        target: (String, String),
        /// None when Canvas has created the target but rejects the source
        /// because it is not an entity on the current owner.
        source: Option<(String, String)>,
        operation: ScoreOperation,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::play) struct Objective {
    pub name: String,
    pub criteria: String,
    pub display: Tag,
    pub writable: bool,
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.encode_utf16().count() <= 32767
}

impl Objective {
    fn new(name: &str, criteria: &str, label: &Tag, stats: &StatRegistry) -> Option<Self> {
        let criterion = ScoreCriterion::parse(criteria, stats)?;
        // Stat uses ObjectiveCriteria's default (writable, integer).
        let writable = !matches!(criterion, ScoreCriterion::Vital(_));
        if !valid(name) {
            return None;
        }
        Some(Self {
            name: name.into(),
            criteria: criterion.canonical(criteria, stats)?,
            display: display::component(label)?,
            writable,
        })
    }

    fn read(entry: &Tag, stats: &StatRegistry) -> Option<Self> {
        let Tag::Compound(row) = entry else {
            return None;
        };
        if !matches!(row.get("display_auto_update"), None | Some(Tag::Byte(0 | 1))) {
            return None;
        }
        match row.get("RenderType") {
            None => (),
            Some(Tag::String(kind)) if *kind == "integer" || *kind == "hearts" => (),
            _ => return None,
        }
        let _ = display::format(row)?;
        let criteria = match row.get("CriteriaName") {
            None => "dummy".into(),
            Some(_) => text(row, "CriteriaName").ok()?,
        };
        Self::new(
            &text(row, "Name").ok()?,
            &criteria,
            row.get("DisplayName")?,
            stats,
        )
    }

    fn pack(self) -> Tag {
        let mut row = Compound::new();
        row.insert("Name", Tag::String(self.name.into()));
        // Objective.Packed omits the default criterion and integer rendering.
        if self.criteria == "health" {
            row.insert("RenderType", Tag::String("hearts".into()));
        }
        if self.criteria != "dummy" {
            row.insert("CriteriaName", Tag::String(self.criteria.into()));
        }
        row.insert("DisplayName", self.display);
        Tag::Compound(row)
    }
}

pub(in crate::play) struct Objectives {
    state: Snapshot,
    visible: Vec<Objective>,
    index: HashMap<String, usize>,
}

enum Prepared<'a> {
    Unchanged,
    Scores([Option<(&'a str, &'a str, i32)>; 2], Arc<Changes>),
    Structural(Box<Board>),
}

impl Objectives {
    fn new(state: Snapshot) -> Self {
        let fields = data(&state.source.root).expect("validated scoreboard");
        let rows = entries(fields, "Objectives").expect("validated objectives");
        let visible: Vec<_> = state
            .source
            .objective_order
            .iter()
            .filter_map(|&i| Objective::read(&rows[i], &state.source.stats))
            .collect();
        let index = visible
            .iter()
            .enumerate()
            .map(|(i, o)| (o.name.clone(), i))
            .collect();
        Self {
            state,
            visible,
            index,
        }
    }

    pub fn list(&self) -> Vec<Objective> {
        self.visible.clone()
    }

    pub fn names(&self) -> Vec<String> {
        self.visible.iter().map(|o| o.name.clone()).collect()
    }

    pub fn get(&self, name: &str) -> Option<Objective> {
        Some(self.visible[*self.index.get(name)?].clone())
    }

    pub fn owners(&self) -> Vec<String> {
        display::owners(&self.state)
            .into_iter()
            .filter(|&owner| valid(owner) && self.rows(owner).any(|n| self.index.contains_key(n)))
            .map(str::to_owned)
            .collect()
    }

    fn rows(&self, owner: &str) -> impl Iterator<Item = &String> {
        self.state
            .source
            .rows
            .get(owner)
            .into_iter()
            .flat_map(|r| r.keys())
            .chain(
                self.state
                    .changes
                    .get(owner)
                    .into_iter()
                    .flat_map(|r| r.keys()),
            )
    }

    pub fn scores(&self, owner: &str) -> Vec<(String, i32)> {
        self.visible
            .iter()
            .filter_map(|o| self.score(owner, &o.name).map(|n| (o.name.clone(), n)))
            .collect()
    }

    pub fn score(&self, owner: &str, name: &str) -> Option<i32> {
        self.index.get(name)?;
        self.state.score(owner, name).map(|score| score.value)
    }

    pub fn primed(&self, owner: &str, name: &str) -> bool {
        self.index
            .get(name)
            .is_some_and(|&i| self.visible[i].criteria == "trigger")
            && self
                .state
                .score(owner, name)
                .is_some_and(|score| !score.locked)
    }

    pub fn triggers(&self, owner: &str, primed: bool) -> Vec<String> {
        self.visible
            .iter()
            .filter(|o| o.criteria == "trigger" && self.primed(owner, &o.name) == primed)
            .map(|o| o.name.clone())
            .collect()
    }

    pub fn slot(&self, slot: &str) -> Option<String> {
        display::slot(slot)?;
        let Tag::Compound(slots) = data(&self.state.source.root).ok()?.get("DisplaySlots")? else {
            return None;
        };
        text(slots, slot).ok()
    }

    fn require(&self, name: &str) -> io::Result<&Objective> {
        self.index
            .get(name)
            .map(|&i| &self.visible[i])
            .ok_or_else(|| invalid("unknown or unsupported objective"))
    }

    /// getOrCreatePlayerScore materializes even an unread zero. Only
    /// ScoreAccess.set broadcasts it. Both halves of a swap enter the
    /// same snapshot, preserving each row's trigger lock and custom data.
    fn operation<'a>(
        &self,
        target: &'a (String, String),
        source: Option<&'a (String, String)>,
        op: ScoreOperation,
    ) -> io::Result<Prepared<'a>> {
        let old = self.score(&target.0, &target.1).unwrap_or_default();
        let result = source
            .and_then(|(owner, name)| op.apply(old, self.score(owner, name).unwrap_or_default()));
        let mut changes = None;
        let mut visible = [None; 2];
        let rows = [
            (Some(target), result),
            (
                source.filter(|row| *row != target),
                (op == ScoreOperation::Swap).then_some(old),
            ),
        ];
        for (index, (row, value)) in rows.into_iter().enumerate() {
            let Some((owner, name)) = row else { continue };
            let objective = self.require(name)?;
            if !valid(owner) || ((index == 0 || value.is_some()) && !objective.writable) {
                return Err(invalid("invalid owner or read-only objective"));
            }
            let previous = self.state.score(owner, name);
            let mut next = previous.clone().unwrap_or_default();
            if let Some(value) = value {
                next.value = value;
            }
            if previous.as_ref() == Some(&next) {
                continue;
            }
            changes
                .get_or_insert_with(|| (*self.state.changes).clone())
                .entry(owner.clone())
                .or_default()
                .insert(name.clone(), next);
            visible[index] = value.map(|value| (owner.as_str(), name.as_str(), value));
        }
        Ok(match changes {
            Some(changes) => Prepared::Scores(visible, Arc::new(changes)),
            None => Prepared::Unchanged,
        })
    }

    fn prepare<'a>(&self, action: &'a BoardAction) -> io::Result<Prepared<'a>> {
        use BoardAction::*;
        if let PluginScore(owner, name, record) = action {
            let objective = self.require(name)?;
            let Tag::Compound(row) = record else {
                return Err(invalid("invalid plugin score"));
            };
            let value = match row.get("Score") {
                None => 0,
                Some(Tag::Int(n)) => *n,
                _ => return Err(invalid("invalid plugin score")),
            };
            let locked = match row.get("Locked") {
                None | Some(Tag::Byte(0)) => false,
                Some(Tag::Byte(1)) => true,
                _ => return Err(invalid("invalid plugin score lock")),
            };
            let old = self.state.score(owner, name);
            if !valid(owner) || !objective.writable && old.as_ref().map_or(0, |s| s.value) != value {
                return Err(invalid("invalid owner or read-only objective"));
            }
            if display::format(row).is_none()
                || row.get("display").is_some_and(|label| display::score_component(owner, label).is_none())
            {
                return Err(invalid("unsupported plugin score presentation"));
            }
            // Reuse the command score path when no presentation override changes.
            let saved = self.state.source.rows.get(owner).and_then(|rows| rows.get(name));
            let fields = data(&self.state.source.root)?;
            let metadata = saved.and_then(|(index, _)| {
                match entries(fields, "PlayerScores").ok()?.get(*index)? {
                    Tag::Compound(fields) => Some(fields),
                    _ => None,
                }
            });
            let label = old.as_ref().and_then(|score| score.display.clone());
            if row.get("display") == label.as_deref()
                && row.get("format") == metadata.and_then(|fields| fields.get("format"))
            {
                let next = ScoreState { value, locked, display: label };
                if old.as_ref() == Some(&next) {
                    return Ok(Prepared::Unchanged);
                }
                let mut changes = (*self.state.changes).clone();
                changes.entry(owner.clone()).or_default().insert(name.clone(), next);
                let update = old.is_none_or(|previous| previous.value != value)
                    .then_some((owner.as_str(), name.as_str(), value));
                return Ok(Prepared::Scores([update, None], Arc::new(changes)));
            }
        }
        if let Operation {
            target,
            source,
            operation,
        } = action
        {
            return self.operation(target, source.as_ref(), *operation);
        }
        if let Set(owner, name, _)
        | AddScore(owner, name, _)
        | RemoveScore(owner, name, _)
        | Enable(owner, name)
        | Trigger(owner, name, _) = action
        {
            let objective = self.require(name)?;
            if !valid(owner) || !objective.writable {
                return Err(invalid("invalid owner or read-only objective"));
            }
            let previous = self.state.score(owner, name);
            let mut next = previous.clone().unwrap_or_default();
            match action {
                Set(_, _, amount) => next.value = *amount,
                AddScore(_, _, amount) if *amount >= 0 => {
                    next.value = next.value.wrapping_add(*amount)
                }
                RemoveScore(_, _, amount) if *amount >= 0 => {
                    next.value = next.value.wrapping_sub(*amount)
                }
                Enable(..) if objective.criteria == "trigger" && next.locked => next.locked = false,
                Trigger(_, _, op) if objective.criteria == "trigger" && !next.locked => {
                    // Consume the authorization with the value, even on add 0.
                    next.locked = true;
                    next.value = match op {
                        TriggerAction::Simple => next.value.wrapping_add(1),
                        TriggerAction::Add(n) => next.value.wrapping_add(*n),
                        TriggerAction::Set(n) => *n,
                    };
                }
                Enable(..) | Trigger(..) => {
                    return Err(invalid("invalid scoreboard trigger state"));
                }
                _ => return Err(invalid("negative scoreboard adjustment")),
            }
            if previous.as_ref() == Some(&next) {
                return Ok(Prepared::Unchanged);
            }
            // Lock-only changes are saved without a score packet. A newly
            // enabled objective has a visible zero even before activation.
            let visible = previous
                .is_none_or(|old| old.value != next.value)
                .then_some(next.value);
            let mut changes = (*self.state.changes).clone();
            changes
                .entry(owner.clone())
                .or_default()
                .insert(name.clone(), next);
            let update = visible.map(|value| (owner.as_str(), name.as_str(), value));
            return Ok(Prepared::Scores([update, None], Arc::new(changes)));
        }
        if let Reset(owner, name) = action {
            if !valid(owner) {
                return Err(invalid("invalid score holder"));
            }
            if let Some(name) = name {
                self.require(name)?;
                if self.score(owner, name).is_none() {
                    return Ok(Prepared::Unchanged);
                }
            } else {
                let mut rows = self.rows(owner).peekable();
                if rows.peek().is_none() {
                    return Ok(Prepared::Unchanged);
                }
                if rows.any(|name| !self.index.contains_key(name)) {
                    return Err(invalid("cannot clear unsupported scores"));
                }
            }
        }
        // Fold outstanding automatic scores into the immutable source
        // before changing list indices. Preserve unknown fields verbatim.
        let mut root = self.state.materialize();
        let Some(Tag::Compound(fields)) = root.get_mut("data") else {
            unreachable!()
        };
        match action {
            Add(name, criteria, label) => {
                let objective = Objective::new(name, criteria, label, &self.state.source.stats)
                    .ok_or_else(|| invalid("unsupported objective"))?;
                // Also reserve names of unsupported objectives and orphaned
                // rows so an add cannot reinterpret unrelated saved data.
                if entries(fields, "Objectives")?
                    .iter()
                    .any(|row| field_is(row, "Name", name))
                    || entries(fields, "PlayerScores")?
                        .iter()
                        .any(|row| field_is(row, "Objective", name))
                    || !bound_slots(fields, name)?.is_empty()
                {
                    return Err(invalid("scoreboard objective already exists"));
                }
                if let Some(Tag::List(rows)) = fields.get_mut("Objectives") {
                    rows.push(objective.pack());
                } else {
                    fields.insert("Objectives", Tag::List(vec![objective.pack()]));
                }
            }
            PluginObjective(name, record, create) => {
                let obj = Objective::read(record, &self.state.source.stats)
                    .ok_or_else(|| invalid("unsupported plugin objective"))?;
                if *create {
                    if entries(fields, "Objectives")?.iter().any(|r| field_is(r, "Name", name)) {
                        return Err(invalid("duplicate plugin objective"));
                    }
                } else if self.require(name)?.criteria != obj.criteria {
                    return Err(invalid("changed objective criterion"));
                }
                replace_record(fields, "Objectives", record, |r| field_is(r, "Name", name));
            }
            PluginScore(owner, name, record) => {
                replace_record(fields, "PlayerScores", record, |r| {
                    field_is(r, "Name", owner) && field_is(r, "Objective", name)
                });
            }
            PluginTeam(name, record) => {
                if !self.state.teams.supported() {
                    return Err(invalid("unsupported scoreboard teams"));
                }
                remove_rows(fields, "Teams", |r| field_is(r, "Name", name));
                if let Some(record) = record {
                    // A transfer also removes the member from the previous
                    // saved team, even if this team is subsequently deleted.
                    let Tag::Compound(team) = record else {
                        return Err(invalid("invalid plugin team"));
                    };
                    let members: HashSet<_> = entries(team, "Players")?.iter()
                        .filter_map(|tag| match tag {
                            Tag::String(name) => Some(name.as_utf16()),
                            _ => None,
                        }).collect();
                    if let Some(Tag::List(teams)) = fields.get_mut("Teams") {
                        for row in teams {
                            if let Tag::Compound(team) = row {
                                remove_rows(team, "Players", |player| {
                                    matches!(player, Tag::String(id) if members.contains(id.as_utf16()))
                                });
                            }
                        }
                    }
                    replace_record(fields, "Teams", record, |_| false);
                }
            }
            Remove(name) => {
                self.require(name)?;
                for slot in bound_slots(fields, name)? {
                    set_slot(fields, &slot, None)?;
                }
                remove_rows(fields, "Objectives", |row| field_is(row, "Name", name));
                remove_rows(fields, "PlayerScores", |row| {
                    field_is(row, "Objective", name)
                });
            }
            Display(slot, name) => {
                if let Some(name) = name {
                    self.require(name)?;
                }
                if let Some(old) = self.slot(slot) {
                    self.require(&old)?;
                }
                set_slot(fields, slot, name.as_deref())?;
            }
            Reset(owner, name) => remove_rows(fields, "PlayerScores", |row| {
                field_is(row, "Name", owner)
                    && name.as_ref().is_none_or(|n| field_is(row, "Objective", n))
            }),
            _ => unreachable!(),
        }
        let mut next = Board::from_snapshot_data(
            self.state.source.directory.clone(),
            Arc::new(root),
            self.state.persisted.clone(),
            true,
            // Structural writes start in current iteration order. Removing
            // keys never shrinks the live table, even when it becomes empty.
            self.state.source.objective_capacity,
            self.state.source.stats.clone(),
        )?;
        if matches!(action, PluginTeam(..)) && !next.state.teams.supported() {
            return Err(invalid("invalid plugin team"));
        }
        next.display.prepare(action, &next.state);
        Ok(Prepared::Structural(Box::new(next)))
    }
}

fn replace_record(fields: &mut Compound, key: &str, record: &Tag, matches: impl Fn(&Tag) -> bool) {
    if let Some(Tag::List(rows)) = fields.get_mut(key) {
        if let Some(row) = rows.iter_mut().find(|r| matches(r)) {
            *row = record.clone();
        } else {
            rows.push(record.clone());
        }
    } else {
        fields.insert(key, Tag::List(vec![record.clone()]));
    }
}

fn field_is(row: &Tag, key: &str, name: &str) -> bool {
    matches!(row, Tag::Compound(fields) if matches!(fields.get(key), Some(Tag::String(s)) if *s == name))
}

fn remove_rows(fields: &mut Compound, key: &str, remove: impl Fn(&Tag) -> bool) {
    if let Some(Tag::List(rows)) = fields.get_mut(key)
        && !rows.is_empty()
    {
        rows.retain(|row| !remove(row));
        if rows.is_empty() {
            fields.remove(key);
        }
    }
}

fn bound_slots(fields: &Compound, name: &str) -> io::Result<Vec<String>> {
    let Some(value) = fields.get("DisplaySlots") else {
        return Ok(Vec::new());
    };
    let Tag::Compound(slots) = value else {
        return Err(invalid("invalid display slots"));
    };
    Ok(slots
        .iter()
        .filter(|(_, value)| matches!(value, Tag::String(s) if *s == name))
        .map(|(key, _)| key.to_string_lossy())
        .collect())
}

fn set_slot(fields: &mut Compound, slot: &str, name: Option<&str>) -> io::Result<()> {
    display::slot(slot).ok_or_else(|| invalid("invalid scoreboard slot"))?;
    if fields.get("DisplaySlots").is_none() {
        fields.insert("DisplaySlots", Tag::Compound(Compound::new()));
    }
    let Some(Tag::Compound(slots)) = fields.get_mut("DisplaySlots") else {
        return Err(invalid("invalid display slots"));
    };
    let old = slots.get(slot).map(|_| text(slots, slot)).transpose()?;
    if old.as_deref() == name {
        return Err(invalid("scoreboard slot unchanged"));
    }
    if let Some(name) = name {
        slots.insert(slot, Tag::String(name.into()));
    } else {
        slots.remove(slot);
        if slots.is_empty() {
            fields.remove("DisplaySlots");
        }
    }
    Ok(())
}

impl Board {
    fn install(
        &mut self,
        expected: &Objectives,
        action: &BoardAction,
        plan: io::Result<Prepared<'_>>,
    ) -> io::Result<bool> {
        if !Arc::ptr_eq(&self.state.source, &expected.state.source)
            || !Arc::ptr_eq(&self.state.changes, &expected.state.changes)
            || matches!(action, BoardAction::PluginTeam(..))
                && !Arc::ptr_eq(&self.state.teams, &expected.state.teams)
        {
            return Ok(false);
        }
        match plan? {
            Prepared::Unchanged => (),
            Prepared::Scores(updates, changes) => {
                self.state.changes = changes;
                for (owner, name, _) in updates.into_iter().flatten() {
                    if let Some(score) = self.state.score(owner, name) {
                        self.display.changed(owner, name, &score);
                    }
                }
                self.dirty = true;
            }
            Prepared::Structural(mut next) => {
                // Team commands and completed saves have their own identity.
                // Never roll them back to the command's earlier snapshot.
                next.state.persisted = self.state.persisted.clone();
                next.display.rebase(&mut self.display, action, &next.state);
                if let BoardAction::PluginTeam(name, _) = action {
                    let before = self.state.teams.get(name);
                    let after = next.state.teams.get(name);
                    let mut changes = Vec::new();
                    match (before, after) {
                        (Some(old), Some(team)) if old.players == team.players => {
                            changes.push(TeamChange::Modify(team.clone()));
                        }
                        _ => {
                            if before.is_some() {
                                changes.push(TeamChange::Remove(name.clone()));
                            }
                            if let Some(team) = after {
                                changes.push(TeamChange::Add(team.clone()));
                            }
                        }
                    }
                    next.display.team_changed(&changes);
                } else {
                    next.state.teams = self.state.teams.clone();
                }
                next.plugins = std::mem::take(&mut self.plugins);
                *self = *next;
            }
        }
        self.plugins.changed();
        Ok(true)
    }
}

fn plugin_action(mut row: Compound) -> io::Result<BoardAction> {
    use BoardAction::*;
    let op = text(&row, "op")?;
    row.remove("op");
    let name = text(&row, "Name")?;
    let objective = row.get("Objective").map(|_| text(&row, "Objective")).transpose()?;
    Ok(match op.as_str() {
        "add" | "modify" => PluginObjective(name, Tag::Compound(row), op == "add"),
        "remove" => Remove(name),
        "display" => Display(name, objective),
        "score" => PluginScore(name, objective.ok_or_else(|| invalid("missing objective"))?, Tag::Compound(row)),
        "reset" => Reset(name, objective),
        "team" => PluginTeam(name, Some(Tag::Compound(row))),
        "unregister" => PluginTeam(name, None),
        _ => return Err(invalid("unknown plugin scoreboard mutation")),
    })
}

impl crate::play::GameRuleAccess {
    /// Apply only the changed record to the current native snapshot. A racing
    /// command or award invalidates the Java read cache, never unrelated rows.
    pub fn edit_scoreboard(&self, known: i32, bytes: &[u8]) -> Option<(i32, Option<u64>)> {
        let Tag::Compound(row) = crate::nbt::read_network(bytes, Default::default()).ok()? else {
            return None;
        };
        let action = plugin_action(row).ok()?;
        let live = self.state.upgrade()?;
        loop {
            let view = Objectives::new(live.lock().ok()?.scoreboard.state.clone());
            let plan = view.prepare(&action);
            let mut guard = live.lock().ok()?;
            let board = &mut guard.scoreboard;
            let current = known == board.plugins.revision;
            let before = board.display.revision();
            if board.install(&view, &action, plan).ok()? {
                let revision = if current { board.plugins.revision } else { -2 };
                let after = board.display.revision();
                return Some((revision, (before != after).then_some(after)));
            }
        }
    }
}

impl Time {
    pub(in crate::play) fn objectives(&self) -> Objectives {
        let state = self.0.lock().unwrap().scoreboard.state.clone();
        Objectives::new(state)
    }

    pub(in crate::play) fn change_scoreboard(
        &self,
        expected: &Objectives,
        action: BoardAction,
    ) -> io::Result<bool> {
        let plan = expected.prepare(&action);
        self.0
            .lock()
            .unwrap()
            .scoreboard
            .install(expected, &action, plan)
    }
}

#[cfg(test)]
pub(super) fn commit(board: &mut Board, action: BoardAction) -> io::Result<bool> {
    let current = Objectives::new(board.state.clone());
    board.install(&current, &action, current.prepare(&action))
}

#[test]
fn scoreboard_objective_order_matches_canvas_resize_removal_and_reload() -> io::Result<()> {
    // From concurrentutil 1.3.3 SWMRHashTable.values(). Aa and BB have
    // the same Java hash. The unsupported coins row still affects resizing.
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let hidden = Tag::Compound(
        [
            ("Name", Tag::String("coins".into())),
            (
                "CriteriaName",
                Tag::String("minecraft.custom:minecraft.jump".into()),
            ),
            ("DisplayName", Tag::String("Coins".into())),
            ("extra", Tag::Byte(7)),
        ]
        .into_iter()
        .collect(),
    );
    let fields = [("Objectives", Tag::List(vec![hidden.clone()]))]
        .into_iter()
        .collect();
    let root = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("data", Tag::Compound(fields)),
    ]
    .into_iter()
    .collect();
    write_saved(dir.path(), FILE, &root)?;
    let mut board = Board::open(dir.path())?;
    let names = |board: &Board| Objectives::new(board.state.clone()).names().join(" ");
    let add = |name: &str| BoardAction::Add(name.into(), "dummy".into(), Tag::String(name.into()));
    for name in ["wins", "Aa", "BB", "hp", "x", "y", "z"] {
        assert!(commit(&mut board, add(name))?);
    }
    assert_eq!(names(&board), "hp wins x y z Aa BB");
    assert!(commit(&mut board, add("xp"))?);
    assert_eq!(names(&board), "hp y BB Aa wins x z xp");
    for name in ["x", "hp"] {
        assert!(commit(&mut board, BoardAction::Remove(name.into()))?);
    }
    assert!(commit(&mut board, add("x"))?);
    assert_eq!(names(&board), "y BB Aa wins x z xp");
    let saved = board.snapshot().unwrap().save()?;
    assert_eq!(entries(data(&saved)?, "Objectives")?[1], hidden);
    let mut reloaded = Board::open(dir.path())?;
    assert_eq!(names(&reloaded), "wins y x z BB Aa xp");
    assert!(commit(&mut reloaded, add("hp"))?);
    assert_eq!(names(&reloaded), "hp y Aa BB wins x z xp");
    reloaded.snapshot().unwrap().save()?;
    assert_eq!(names(&Board::open(dir.path())?), "hp y BB Aa wins x z xp");
    Ok(())
}

#[test]
fn scoreboard_operation_swaps_values_without_moving_trigger_locks() -> io::Result<()> {
    use BoardAction::*;
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let mut board = Board::open(dir.path())?;
    let row = |owner: &str| (owner.to_owned(), "vote".to_owned());
    let swap = Operation {
        target: row("Ada"),
        source: Some(row("Ben")),
        operation: ScoreOperation::Swap,
    };
    assert!(commit(
        &mut board,
        Add("vote".into(), "trigger".into(), Tag::String("Vote".into()))
    )?);
    assert!(commit(&mut board, Enable("Ada".into(), "vote".into()))?);
    let stale = Objectives::new(board.state.clone());
    let plan = stale.prepare(&swap);
    assert!(commit(&mut board, Set("Ben".into(), "vote".into(), 19))?);
    assert!(!board.install(&stale, &swap, plan)?);
    assert!(commit(&mut board, swap)?);
    board.snapshot().unwrap().save()?;
    let current = Objectives::new(Board::open(dir.path())?.state);
    assert_eq!(current.score("Ada", "vote"), Some(19));
    assert_eq!(current.score("Ben", "vote"), Some(0));
    assert!(current.primed("Ada", "vote"));
    assert!(!current.primed("Ben", "vote"));
    Ok(())
}

#[test]
fn scoreboard_edit_rechecks_snapshot_and_preserves_pending_rows() -> io::Result<()> {
    use BoardAction::*;

    fn fields<const N: usize>(fields: [(&str, Tag); N]) -> Tag {
        Tag::Compound(fields.into_iter().collect())
    }

    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let objective = fields([
        ("Name", Tag::String("wins".into())),
        ("DisplayName", Tag::String("Wins".into())),
    ]);
    let score = fields([
        ("Name", Tag::String("Pat".into())),
        ("Objective", Tag::String("wins".into())),
        ("custom", Tag::LongArray(vec![4, 9])),
    ]);
    let initial = fields([
        ("Objectives", Tag::List(vec![objective])),
        ("PlayerScores", Tag::List(vec![score])),
        ("Other", Tag::Byte(1)),
    ]);
    write_saved(
        dir.path(),
        FILE,
        &[("DataVersion", Tag::Int(DATA_VERSION)), ("data", initial)]
            .into_iter()
            .collect(),
    )?;
    let mut board = Board::open(dir.path())?;
    let stale = Objectives::new(board.state.clone());
    let remove = Remove("wins".into());
    let plan = stale.prepare(&remove);
    assert!(commit(
        &mut board,
        Set("Pat".into(), "wins".into(), i32::MAX)
    )?);
    assert!(!board.install(&stale, &remove, plan)?);

    // A save completing between preparation and install changes the disk
    // precondition, but the scoreboard contents are still current.
    let first = board.snapshot().unwrap();
    let view = Objectives::new(first.clone());
    let show = Display("sidebar".into(), Some("wins".into()));
    let plan = view.prepare(&show);
    board.saved(&first, first.save()?);
    assert!(board.install(&view, &show, plan)?);
    assert!(commit(
        &mut board,
        AddScore("Pat".into(), "wins".into(), 1)
    )?);
    let next = board.snapshot().unwrap();
    let written = next.save()?;
    let saved = data(&written)?;
    let Tag::Compound(row) = &entries(saved, "PlayerScores")?[0] else {
        unreachable!()
    };
    assert_eq!(row.get("Score"), Some(&Tag::Int(i32::MIN)));
    assert_eq!(row.get("custom"), Some(&Tag::LongArray(vec![4, 9])));
    assert_eq!(saved.get("Other"), Some(&Tag::Byte(1)));

    // A later structural change must survive an older save acknowledgement.
    assert!(commit(
        &mut board,
        Add("hp".into(), "health".into(), Tag::String("HP".into()))
    )?);
    board.saved(&next, written);
    assert!(board.snapshot().is_some());
    assert!(commit(&mut board, Set("Pat".into(), "hp".into(), 10)).is_err());
    assert!(commit(&mut board, remove)?);
    let final_root = board.snapshot().unwrap().save()?;
    let remaining = data(&final_root)?;
    assert!(remaining.get("DisplaySlots").is_none());
    assert!(entries(remaining, "PlayerScores")?.is_empty());
    assert!(field_is(
        &entries(remaining, "Objectives")?[0],
        "RenderType",
        "hearts"
    ));
    assert_eq!(remaining.get("Other"), Some(&Tag::Byte(1)));
    Ok(())
}

#[test]
fn plugin_records_share_command_rows_team_policy_and_saved_main_board() -> io::Result<()> {
    use BoardAction::*;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.flat"), b"Rustolia disposable flat world v1\n")?;
    let mut board = Board::open(dir.path())?;
    let string = |s: &str| Tag::String(s.into());
    let plugin = |fields: Compound| -> io::Result<BoardAction> {
        let bytes = crate::nbt::write_network(&Tag::Compound(fields)).map_err(io::Error::other)?;
        let Tag::Compound(row) = crate::nbt::read_network(&bytes, Default::default())
            .map_err(io::Error::other)? else { unreachable!() };
        plugin_action(row)
    };
    let add = plugin([
        ("op", string("add")),
        ("Name", string("wins")),
        ("DisplayName", string("Wins")),
        ("display_auto_update", Tag::Byte(1)),
    ].into_iter().collect())?;
    assert!(commit(&mut board, add)?);
    let score = plugin([
        ("op", string("score")),
        ("Name", string("Ada")),
        ("Objective", string("wins")),
        ("Score", Tag::Int(4)),
    ].into_iter().collect())?;
    assert!(commit(&mut board, score)?);
    assert!(commit(&mut board, AddScore("Ada".into(), "wins".into(), 3))?);
    assert!(commit(&mut board, Add("native".into(), "dummy".into(), string("Native")))?);
    let team = plugin([
        ("op", string("team")),
        ("Name", string("red")),
        ("Players", Tag::List(vec![string("Ada"), string("Ben")])),
        ("AllowFriendlyFire", Tag::Byte(0)),
        ("DeathMessageVisibility", string("hideForOtherTeams")),
    ].into_iter().collect())?;
    assert!(commit(&mut board, team)?);
    let policy = board.state.teams.by_member("Ada").unwrap();
    assert!(!policy.friendly_fire);
    assert_eq!(policy.death_message, 2);
    let transfer = plugin([
        ("op", string("team")),
        ("Name", string("blue")),
        ("Players", Tag::List(vec![string("Ada")])),
    ].into_iter().collect())?;
    assert!(commit(&mut board, transfer)?);
    assert_eq!(board.state.teams.by_member("Ada").unwrap().name, "blue");
    assert!(commit(&mut board, PluginTeam("blue".into(), None))?);
    let snapshot = board.snapshot().unwrap();
    let root = snapshot.materialize();
    let fields = data(&root)?;
    assert!(entries(fields, "Objectives")?.iter().any(|row| field_is(row, "Name", "native")));
    snapshot.save()?;
    let saved = Board::open(dir.path())?;
    assert!(saved.state.teams.by_member("Ada").is_none());
    assert_eq!(saved.state.teams.by_member("Ben").unwrap().name, "red");
    assert_eq!(Objectives::new(saved.state).score("Ada", "wins"), Some(7));
    Ok(())
}

#[test]
fn plugin_criteria_fan_out_without_granting_manual_vital_writes() -> io::Result<()> {
    use BoardAction::*;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.flat"), b"Rustolia disposable flat world v1\n")?;
    let registry = crate::registry::RegistrySnapshot::test_custom_stat_registry("minecraft:jump");
    let mut board = Board::open_with_registry(dir.path(), registry.statistics())?;
    for name in ["health", "food", "air", "armor", "xp", "level", "deathCount",
        "totalKillCount", "playerKillCount", "dummy", "trigger"] {
        let action = plugin_action([
            ("op", Tag::String("add".into())),
            ("Name", Tag::String(name.into())),
            ("DisplayName", Tag::String(name.into())),
            ("CriteriaName", Tag::String(name.into())),
            ("display_auto_update", Tag::Byte(1)),
        ].into_iter().collect())?;
        assert!(commit(&mut board, action)?);
        let criterion = ScoreCriterion::parse(name, &board.state.source.stats).unwrap();
        if criterion != ScoreCriterion::Manual {
            board.plugins.subscriptions.insert(criterion, name.into());
        }
    }
    assert!(commit(&mut board, Set("Ada".into(), "health".into(), 20)).is_err());
    assert!(commit(&mut board, Set("Ada".into(), "deathCount".into(), 8))?);
    for (i, value) in [14, 15, 240, 3, 128, 9].into_iter().enumerate() {
        board.update("Ada", ScoreCriterion::Vital(i), Award::Set(value));
    }
    board.increment("Ada", ScoreCriterion::Death);
    board.player_kill("Ada", "Ben");
    let view = Objectives::new(board.state.clone());
    assert_eq!(view.score("Ada", "deathCount"), Some(9));
    assert_eq!(view.score("Ada", "dummy"), None);
    assert_eq!(view.score("Ada", "trigger"), None);
    assert_eq!(board.plugins.pending.len(), 9);
    for ((criterion, owner), award) in &board.plugins.pending {
        let expected = view.score(owner, criterion).unwrap();
        if criterion == "deathCount" {
            assert_eq!(*award, Award::Add(1));
        } else {
            assert_eq!(award.apply(0), expected);
        }
    }
    // A private-only statistic must work without a native objective.
    let stat = "minecraft.custom:minecraft.jump";
    let criterion = ScoreCriterion::parse(stat, &board.state.source.stats).unwrap();
    let key = (stat.to_owned(), "Ada".to_owned());
    board.plugins.subscriptions.insert(criterion, key.0.clone());
    board.update("Ada", criterion, Award::Add(5));
    assert_eq!(board.plugins.pending[&key], Award::Add(5));
    commit(&mut board, Add("jumps".into(), stat.into(), Tag::String("Jumps".into())))?;
    board.update("Ada", criterion, Award::Set(0));
    board.update("Ada", criterion, Award::Add(2));
    assert_eq!(board.plugins.pending[&key], Award::Set(2));
    assert_eq!(board.state.score("Ada", "jumps").unwrap().value, 2);
    Ok(())
}
