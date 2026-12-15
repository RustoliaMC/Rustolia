//! Command transactions use a snapshot for both feedback and validation.
//! Build structural edits outside the clock lock, then check that the
//! objectives and all scores still match the view the command observed.
use super::*;
use crate::commands::{ScoreOperation, TriggerAction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::play) enum BoardAction {
    Add(String, String, Tag),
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
        if !matches!(row.get("display_auto_update"), None | Some(Tag::Byte(0))) {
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
            let mut next = previous.unwrap_or_default();
            if let Some(value) = value {
                next.value = value;
            }
            if previous == Some(next) {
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
            let mut next = previous.unwrap_or_default();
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
            if previous == Some(next) {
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
        next.display.prepare(action, &next.state);
        Ok(Prepared::Structural(Box::new(next)))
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
        {
            return Ok(false);
        }
        match plan? {
            Prepared::Unchanged => (),
            Prepared::Scores(updates, changes) => {
                self.state.changes = changes;
                for (owner, name, value) in updates.into_iter().flatten() {
                    self.display.changed(owner, name, value);
                }
                self.dirty = true;
            }
            Prepared::Structural(mut next) => {
                // Team commands and completed saves have their own identity.
                // Never roll them back to the command's earlier snapshot.
                next.state.teams = self.state.teams.clone();
                next.state.persisted = self.state.persisted.clone();
                next.display.rebase(&mut self.display, action, &next.state);
                *self = *next;
            }
        }
        Ok(true)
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
