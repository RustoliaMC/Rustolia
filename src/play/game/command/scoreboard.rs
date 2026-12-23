//! Canvas runs objective edits globally and player-score writes on the
//! selected entity's owner. Lookups and online-name resolution can use
//! immutable snapshots. Never retain a board lock while sending feedback.
use super::{Session, World, mailbox, team, time};
use crate::commands::{ScoreOperation, ScoreboardCommand as Command, TriggerAction};
use crate::nbt::{Compound, Tag};
use crate::play::roster::BoardMember;
use crate::region::ChunkPos;
use crate::scheduler::TickWorld;
use std::io;
use team::{Arg, Reply, argument_error, count, failure, list, literal, string};
use time::Time;
use time::edit::{BoardAction, Objective, Objectives};

fn success(key: &str, text: &str, args: impl IntoIterator<Item = Arg>) -> Reply {
    team::translated(&format!("commands.scoreboard.{key}"), text, args)
}

fn number(value: i32) -> Arg {
    Arg(Tag::Int(value), value.to_string())
}

fn plain(value: &str) -> Arg {
    Arg(string(value), value.to_owned())
}

// Objective.createFormattedDisplayName wraps the label in brackets and
// reveals the objective's name on hover. setdisplay uses the raw label.
fn formatted(name: &str, display: &Tag) -> Arg {
    let mut inner = match display {
        Tag::Compound(fields) => fields.clone(),
        _ => [("text", display.clone())].into_iter().collect(),
    };
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert("value", string(name));
    inner.insert("hover_event", Tag::Compound(hover));
    let brackets = team::translation("chat.square_brackets", vec![Tag::Compound(inner)]);
    Arg(Tag::Compound(brackets), format!("[{}]", literal(display)))
}

fn label(objective: &Objective) -> Arg {
    formatted(&objective.name, &objective.display)
}

fn objective(board: &Objectives, name: &str, writable: bool) -> Result<Objective, Reply> {
    match board.get(name) {
        None => Err(argument_error(
            "arguments.objective.notFound",
            vec![string(name)],
            format!("Unknown scoreboard objective '{name}'"),
        )),
        Some(obj) if writable && !obj.writable => Err(argument_error(
            "arguments.objective.readonly",
            vec![string(name)],
            format!("Scoreboard objective '{name}' is read-only"),
        )),
        Some(obj) => Ok(obj),
    }
}

fn owner(command: &Command) -> Option<&str> {
    use Command::*;
    match command {
        Get(who, _)
        | Enable(who, _)
        | Set(who, ..)
        | AddScore(who, ..)
        | RemoveScore(who, ..)
        | Operation(who, ..)
        | Reset(who, _)
        | ListPlayers(Some(who)) => Some(who),
        _ => None,
    }
}

struct Holder {
    name: String,
    live: Option<(BoardMember, ChunkPos)>,
}

fn resolve(
    requested: &str,
    sender: Option<&str>,
    online: &[(String, BoardMember)],
) -> Result<Holder, Reply> {
    let requested = if requested == "@s" {
        sender.ok_or_else(|| {
            argument_error(
                "argument.entity.notfound.entity",
                vec![],
                "No entity was found".into(),
            )
        })?
    } else {
        requested
    };
    let Some((name, entity)) = online
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(requested))
    else {
        return Ok(Holder {
            name: requested.into(),
            live: None,
        });
    };
    let chunk = entity
        .entity
        .attached_chunk()
        .ok_or_else(|| failure("Player moved or disconnected"))?;
    Ok(Holder {
        name: name.clone(),
        live: Some((entity.clone(), chunk)),
    })
}

fn execute(
    time: &Time,
    command: &Command,
    target: &Holder,
    source: Option<&Holder>,
    world: &TickWorld,
    function: bool,
) -> Result<Vec<Reply>, Reply> {
    use Command::*;
    let who = target.name.as_str();
    let entity = target
        .live
        .as_ref()
        .map(|(member, chunk)| (&member.entity, *chunk));
    loop {
        let board = time.objectives();
        let mut source_guard = None;
        let holder = || team::member(who, entity.is_some(), time.teams().by_member(who));
        let (action, reply) = match command {
            ListObjectives => {
                let all = board.list();
                return Ok(vec![if all.is_empty() {
                    success("objectives.list.empty", "There are no objectives", [])
                } else {
                    success(
                        "objectives.list.success",
                        "There are %s objective(s): %s",
                        [count(all.len()), list(all.iter().map(label).collect())],
                    )
                }]);
            }
            Add(name, criteria, display) => {
                if board.get(name).is_some() {
                    return Err(failure("An objective already exists by that name"));
                }
                let display = display.clone().unwrap_or_else(|| string(name));
                let reply = success(
                    "objectives.add.success",
                    "Created new objective %s",
                    [formatted(name, &display)],
                );
                (
                    BoardAction::Add(name.clone(), criteria.clone(), display),
                    reply,
                )
            }
            Remove(name) => {
                let obj = objective(&board, name, false)?;
                (
                    BoardAction::Remove(name.clone()),
                    success(
                        "objectives.remove.success",
                        "Removed objective %s",
                        [label(&obj)],
                    ),
                )
            }
            Display(slot, name) => {
                let reply = if let Some(name) = name {
                    let obj = objective(&board, name, false)?;
                    if board.slot(slot).as_deref() == Some(name.as_str()) {
                        return Err(failure(
                            "Nothing changed. That display slot is already showing that objective",
                        ));
                    }
                    let display = literal(&obj.display);
                    success(
                        "objectives.display.set",
                        "Set display slot %s to show objective %s",
                        [plain(slot), Arg(obj.display, display)],
                    )
                } else {
                    if board.slot(slot).is_none() {
                        return Err(failure(
                            "Nothing changed. That display slot is already empty",
                        ));
                    }
                    success(
                        "objectives.display.cleared",
                        "Cleared any objectives in display slot %s",
                        [plain(slot)],
                    )
                };
                (BoardAction::Display(slot.clone(), name.clone()), reply)
            }
            ListPlayers(None) => {
                // getTrackedPlayers returns name-only holders, even for logged-in players.
                let names = board.owners();
                return Ok(vec![if names.is_empty() {
                    success("players.list.empty", "There are no tracked entities", [])
                } else {
                    success(
                        "players.list.success",
                        "There are %s tracked entity/entities: %s",
                        [
                            count(names.len()),
                            list(names.iter().map(|s| plain(s)).collect()),
                        ],
                    )
                }]);
            }
            ListPlayers(Some(_)) => {
                let rows = board.scores(who);
                if rows.is_empty() {
                    return Ok(vec![success(
                        "players.list.entity.empty",
                        "%s has no scores to show",
                        [holder()],
                    )]);
                }
                let mut lines = vec![success(
                    "players.list.entity.success",
                    "%s has %s score(s):",
                    [holder(), count(rows.len())],
                )];
                for (name, value) in rows {
                    let obj = objective(&board, &name, false)?;
                    lines.push(success(
                        "players.list.entity.entry",
                        "%s: %s",
                        [label(&obj), number(value)],
                    ));
                }
                return Ok(lines);
            }
            Get(_, name) => {
                let obj = objective(&board, name, false)?;
                let Some(value) = board.score(who, name) else {
                    let Arg(tag, display) = holder();
                    return Err(argument_error(
                        "commands.scoreboard.players.get.null",
                        vec![string(name), tag],
                        format!("Can't get value of {name} for {display}; none is set"),
                    ));
                };
                return Ok(vec![success(
                    "players.get.success",
                    "%s has %s %s",
                    [holder(), number(value), label(&obj)],
                )
                .with_value(value)]);
            }
            Enable(_, name) => {
                let obj = objective(&board, name, false)?;
                if obj.criteria != "trigger" {
                    return Err(argument_error(
                        "commands.scoreboard.players.enable.invalid",
                        vec![],
                        "Enable only works on trigger-objectives".into(),
                    ));
                }
                if entity.is_some() && board.primed(who, name) {
                    return Err(failure("Nothing changed. That trigger is already enabled"));
                }
                (
                    BoardAction::Enable(who.into(), name.clone()),
                    success(
                        "players.enable.success.single",
                        "Enabled trigger %s for %s",
                        [label(&obj), holder()],
                    ),
                )
            }
            Set(_, name, value) => {
                let obj = objective(&board, name, true)?;
                (
                    BoardAction::Set(who.into(), name.clone(), *value),
                    success(
                        "players.set.success.single",
                        "Set %s for %s to %s",
                        [label(&obj), holder(), number(*value)],
                    )
                    .with_value(*value),
                )
            }
            AddScore(_, name, amount) | RemoveScore(_, name, amount) => {
                let obj = objective(&board, name, true)?;
                let old = board.score(who, name).unwrap_or_default();
                let (action, key, pattern, total) = if matches!(command, AddScore(..)) {
                    (
                        BoardAction::AddScore(who.into(), name.clone(), *amount),
                        "players.add.success.single",
                        "Added %s to %s for %s (now %s)",
                        old.wrapping_add(*amount),
                    )
                } else {
                    (
                        BoardAction::RemoveScore(who.into(), name.clone(), *amount),
                        "players.remove.success.single",
                        "Removed %s from %s for %s (now %s)",
                        old.wrapping_sub(*amount),
                    )
                };
                (
                    action,
                    success(
                        key,
                        pattern,
                        [number(*amount), label(&obj), holder(), number(total)],
                    )
                    .with_value(total),
                )
            }
            Operation(_, name, op, _, key) => {
                let obj = objective(&board, name, true)?;
                // Never attempt the unchecked Java write to a read-only
                // source in a swap. All other operations may read it.
                objective(&board, key, *op == ScoreOperation::Swap)?;
                let source = source.expect("resolved operation source");
                let other = source.name.as_str();
                let reply = match &source.live {
                    None => failure(format!("Holder source \"{other}\" must be an entity")),
                    Some((member, chunk)) if !member.local(world, *chunk) => {
                        failure("Cannot perform score operation cross-region")
                    }
                    Some((member, chunk)) => {
                        source_guard = Some((&member.entity, *chunk));
                        let left = board.score(who, name).unwrap_or_default();
                        let right = board.score(other, key).unwrap_or_default();
                        match op.apply(left, right) {
                            Some(total) => success(
                                "players.operation.success.single",
                                "Set %s for %s to %s",
                                [label(&obj), holder(), number(total)],
                            )
                            .with_value(total),
                            None => failure("Cannot divide by zero"),
                        }
                    }
                };
                (
                    BoardAction::Operation {
                        target: (who.into(), name.clone()),
                        source: source_guard.map(|_| (other.into(), key.clone())),
                        operation: *op,
                    },
                    reply,
                )
            }
            Reset(_, name) => {
                let reply = if let Some(name) = name {
                    let obj = objective(&board, name, false)?;
                    success(
                        "players.reset.specific.single",
                        "Reset %s for %s",
                        [label(&obj), holder()],
                    )
                } else {
                    success(
                        "players.reset.all.single",
                        "Reset all scores for %s",
                        [holder()],
                    )
                };
                (BoardAction::Reset(who.into(), name.clone()), reply)
            }
        };
        let edit = || time.change_scoreboard(&board, action);
        let changed = if let Some((handle, chunk)) = entity {
            // Protect both rows against moves or retirement. A self
            // operation must never acquire the same entity queue twice.
            if let Some((other, at)) = source_guard.filter(|(other, _)| other.id() != handle.id()) {
                let (a, b) = if handle.id() < other.id() {
                    ((handle, chunk), (other, at))
                } else {
                    ((other, at), (handle, chunk))
                };
                a.0.while_attached(a.1, || b.0.while_attached(b.1, edit))
                    .flatten()
            } else {
                handle.while_attached(chunk, edit)
            }
            .ok_or_else(|| failure("Player moved or disconnected"))?
        } else if owner(command).is_some() && !(function && who.starts_with('#')) {
            // Canvas filterScoreHolders runs after ObjectiveArgument validation.
            return Err(failure(format!(
                "Holder target \"{who}\" must be an entity"
            )));
        } else {
            edit()
        };
        if changed.map_err(|e| failure(e.to_string()))? {
            return Ok(vec![reply]);
        }
        // A different owner won the race. Recompute totals from the new board.
    }
}

fn run(
    time: &Time,
    world: &World,
    sender: Option<&str>,
    online: &[(String, BoardMember)],
    command: Command,
    function: bool,
) -> io::Result<Vec<Reply>> {
    let target = match resolve(owner(&command).unwrap_or_default(), sender, online) {
        Ok(target) => target,
        Err(error) => return Ok(vec![error]),
    };
    let source = if let Command::Operation(_, _, _, name, _) = &command {
        match resolve(name, sender, online) {
            Ok(source) => Some(source),
            Err(error) => return Ok(vec![error]),
        }
    } else {
        None
    };
    let write = matches!(
        command,
        Command::Enable(..)
            | Command::Set(..)
            | Command::AddScore(..)
            | Command::RemoveScore(..)
            | Command::Operation(..)
            | Command::Reset(..)
    );
    let global = matches!(
        command,
        Command::ListObjectives | Command::Add(..) | Command::Remove(_) | Command::Display(..)
    );
    let region = target.live.clone();
    let apply = move |time: &Time, scheduler: &TickWorld| {
        execute(
            time,
            &command,
            &target,
            source.as_ref(),
            scheduler,
            function,
        )
        .unwrap_or_else(|error| vec![error])
    };
    if write && let Some((member, chunk)) = region {
        if world.live.owns_global() {
            return Ok(vec![failure(
                "Cannot wait for a player from the global owner",
            )]);
        }
        let time = time.clone();
        return Ok(member
            .on_owner(chunk, move |scheduler| apply(&time, scheduler))?
            .unwrap_or_else(|| vec![failure("Player moved or disconnected")]));
    }
    let scheduler = world.live.clone();
    let apply = move |time: &Time| Ok(apply(time, &scheduler));
    if global && !world.live.owns_global() {
        time.on_global(world, apply)
    } else {
        apply(time)
    }
}

#[cfg(test)]
fn console(
    time: &Time,
    world: &World,
    online: &[(String, BoardMember)],
    command: Command,
    function: bool,
) -> io::Result<String> {
    console_result(time, world, online, command, function, &mut None)
}

pub(in crate::play) fn console_result(
    time: &Time,
    world: &World,
    online: &[(String, BoardMember)],
    command: Command,
    function: bool,
    result: &mut Option<i32>,
) -> io::Result<String> {
    let replies = run(time, world, None, online, command, function)?;
    *result = replies
        .first()
        .filter(|reply| !reply.failed)
        .map(|reply| reply.value);
    let lines = replies
        .into_iter()
        .map(Reply::console)
        .collect::<io::Result<Vec<_>>>()?;
    Ok(lines.join("\n"))
}

impl Session<'_> {
    pub(super) fn trigger(
        &mut self,
        source: &super::execute::Source,
        name: String,
        action: TriggerAction,
    ) -> io::Result<()> {
        let Some((actor, who)) = source
            .actor
            .as_ref()
            .and_then(|target| Some((target.actor, target.player.clone()?)))
        else {
            return self.command_reply(argument_error(
                "permissions.requires.player",
                vec![],
                "A player is required to run this command here".into(),
            ));
        };
        let time = self.time.clone();
        let result = self
            .slot
            .roster
            .on_command_player(actor.id, actor.uuid, move || {
                loop {
                    let board = time.objectives();
                    let obj = objective(&board, &name, false)?;
                    if obj.criteria != "trigger" {
                        return Err(failure(
                            "You can only trigger objectives that are 'trigger' type",
                        ));
                    }
                    if !board.primed(&who, &name) {
                        return Err(failure("You cannot trigger this objective yet"));
                    }
                    let edit = BoardAction::Trigger(who.clone(), name.clone(), action);
                    let applied = time
                        .change_scoreboard(&board, edit)
                        .map_err(|error| failure(error.to_string()))?;
                    if applied {
                        return Ok(match action {
                            TriggerAction::Simple => team::translated(
                                "commands.trigger.simple.success",
                                "Triggered %s",
                                [label(&obj)],
                            ),
                            TriggerAction::Add(n) => team::translated(
                                "commands.trigger.add.success",
                                "Triggered %s (added %s to value)",
                                [label(&obj), number(n)],
                            ),
                            TriggerAction::Set(n) => team::translated(
                                "commands.trigger.set.success",
                                "Triggered %s (set value to %s)",
                                [label(&obj), number(n)],
                            ),
                        });
                    }
                }
            })?;
        self.sync_scoreboard()?;
        self.command_reply(match result {
            Some(Ok(reply) | Err(reply)) => reply,
            None => mailbox::missing_player(),
        })
    }

    pub(super) fn scoreboard(&mut self, command: Command, function: bool) -> io::Result<()> {
        let targets = match owner(&command) {
            Some(_) if matches!(command, Command::Operation(..)) => self.slot.team_targets(),
            Some(name) if name == "@s" || name.eq_ignore_ascii_case(&self.slot.name) => {
                vec![self.slot.team_target()]
            }
            Some(_) => self.slot.team_targets(),
            None => Vec::new(),
        };
        let replies = run(
            self.time,
            self.world,
            Some(&self.slot.name),
            &targets,
            command,
            function,
        )?;
        self.command_result = replies
            .first()
            .filter(|reply| !reply.failed)
            .map(|reply| reply.value);
        self.sync_scoreboard()?;
        for reply in replies {
            if reply.failed {
                self.system_message(reply.component)?;
            } else {
                self.command_success(reply.component, Some(&reply.text))?;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn scoreboard_console_rechecks_objectives_and_live_score_holders() -> io::Result<()> {
    use crate::play::{Profile, Roster};
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    use crate::tick::TickRate;
    use Command::*;

    let root = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(root.path(), TickRate::new(100.).unwrap())?;
    let time = Time::start(root.path(), &registry, &world, None)?;
    let center = crate::play::CENTER;
    let (_view, _) = world.watch(center)?;
    let roster = Roster::default();
    let login = |name: &str, id| {
        roster
            .reserve(
                &world,
                &Profile {
                    id: [id; 16],
                    name: name.into(),
                    properties: Vec::new(),
                },
            )
            .unwrap()
            .unwrap()
    };
    let ada = login("Ada", 1);
    let ben = login("Ben", 2);
    let online = [ada.team_target(), ben.team_target()];
    let run = |cmd| console(&time, &world, &online, cmd, false);
    let add = Add("wins".into(), "dummy".into(), Some(string("Wins")));
    assert_eq!(run(add.clone())?, "Created new objective [Wins]");
    assert_eq!(
        run(add).unwrap_err().to_string(),
        "An objective already exists by that name"
    );
    assert_eq!(
        run(Display("sidebar".into(), Some("wins".into())))?,
        "Set display slot sidebar to show objective Wins"
    );
    assert_eq!(
        run(Set("#fake".into(), "wins".into(), 12))
            .unwrap_err()
            .to_string(),
        "Holder target \"#fake\" must be an entity"
    );
    assert_eq!(
        run(Get("#fake".into(), "wins".into()))
            .unwrap_err()
            .to_string(),
        "Can't get value of wins for #fake; none is set"
    );
    run(Set("ada".into(), "wins".into(), i32::MAX))?;
    assert_eq!(
        run(AddScore("Ada".into(), "wins".into(), 1))?,
        "Added 1 to [Wins] for Ada (now -2147483648)"
    );
    assert_eq!(
        run(ListPlayers(Some("Ada".into())))?,
        "Ada has 1 score(s):\n[Wins]: -2147483648"
    );
    run(Reset("Ada".into(), None))?;
    assert_eq!(run(ListPlayers(None))?, "There are no tracked entities");

    let operation = |op, source: &str| {
        Operation(
            "Ada".into(),
            "wins".into(),
            op,
            source.into(),
            "wins".into(),
        )
    };
    let mut cursor = time::ScoreCursor::default();
    assert!(time.scoreboard(&mut cursor).is_some());
    assert_eq!(
        run(operation(ScoreOperation::Add, "#fake"))
            .unwrap_err()
            .to_string(),
        "Holder source \"#fake\" must be an entity"
    );
    assert_eq!(
        run(operation(ScoreOperation::Divide, "Ben"))
            .unwrap_err()
            .to_string(),
        "Cannot divide by zero"
    );
    // Reading a new score creates the row without calling ScoreAccess.set.
    assert_eq!(time.objectives().score("Ada", "wins"), Some(0));
    assert_eq!(time.objectives().score("Ben", "wins"), Some(0));
    assert!(time.scoreboard(&mut cursor).is_none());
    run(Set("Ada".into(), "wins".into(), -11))?;
    run(Set("Ben".into(), "wins".into(), 3))?;
    assert_eq!(
        run(operation(ScoreOperation::Divide, "ben"))?,
        "Set [Wins] for Ada to -4"
    );
    assert_eq!(
        run(operation(ScoreOperation::Add, "Ada"))?,
        "Set [Wins] for Ada to -8"
    );
    assert!(time.scoreboard(&mut cursor).is_some());
    assert_eq!(
        run(operation(ScoreOperation::Swap, "Ben"))?,
        "Set [Wins] for Ada to 3"
    );
    let updates = time.scoreboard(&mut cursor).unwrap();
    let [time::ScoreChange::Row(a), time::ScoreChange::Row(b)] = updates.changes.as_slice() else {
        panic!("expected the target followed by the source");
    };
    assert_eq!((a.owner.as_str(), a.value), ("Ada", 3));
    assert_eq!((b.owner.as_str(), b.value), ("Ben", -8));
    // Two active worlds at exactly the same chunk. A named write runs
    // remotely against the shared board. A cross-world swap is invalid.
    let other = tempfile::tempdir()?;
    let (remote, worker) = World::open(other.path(), TickRate::new(100.).unwrap())?;
    let guard = ben.detach_for_respawn(&world.live)?;
    ben.handoff(&guard, &remote, remote.spawn())?;
    drop(guard);
    let change = || Set("Ben".into(), "wins".into(), 21);
    assert_eq!(
        run(change()).unwrap_err().to_string(),
        "Player moved or disconnected"
    );
    let current = [ada.team_target(), ben.team_target()];
    console(&time, &world, &current, change(), false)?;
    assert_eq!(time.objectives().score("Ben", "wins"), Some(21));
    assert_eq!(
        console(
            &time,
            &world,
            &current,
            operation(ScoreOperation::Swap, "Ben"),
            false,
        )
        .unwrap_err()
        .to_string(),
        "Cannot perform score operation cross-region"
    );
    assert_eq!(time.objectives().score("Ada", "wins"), Some(3));
    assert_eq!(time.objectives().score("Ben", "wins"), Some(21));
    drop((ada, ben));
    worker.shutdown().unwrap();
    executor.shutdown().unwrap();
    Ok(())
}
