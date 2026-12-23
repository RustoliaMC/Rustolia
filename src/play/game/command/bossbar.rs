//! Custom events are edited on the global owner. The connection encodes
//! its own visible changes before sending feedback for a local command.
use super::team::{
    Arg, Reply, argument_error, count, failure, list, literal, member, string, translated,
    translation,
};
use super::{Roster, Session, World, time::Time};
use crate::boss::{BossBar, Change};
use crate::commands::{BossBarCommand as Command, BossBarOption as Edit, BossBarQuery as Query};
use crate::nbt::{Compound, Tag};
use std::io;

type Online = ([u8; 16], String);

fn label(bar: &BossBar) -> Arg {
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert("value", string(&bar.id));
    let mut text = translation("chat.square_brackets", vec![bar.name.clone()]);
    text.insert("color", string(bar.color.formatting()));
    text.insert("insertion", string(&bar.id));
    text.insert("hover_event", Tag::Compound(hover));
    Arg(Tag::Compound(text), format!("[{}]", literal(&bar.name)))
}

fn success(key: &str, pattern: &str, args: impl IntoIterator<Item = Arg>) -> Reply {
    translated(&format!("commands.bossbar.{key}"), pattern, args)
}

fn unknown(id: &str) -> Reply {
    argument_error(
        "commands.bossbar.unknown",
        vec![string(id)],
        format!("No bossbar exists with the ID '{id}'"),
    )
}

fn players(time: &Time, online: &[Online], bar: &BossBar, setting: bool) -> Reply {
    let teams = time.teams();
    let names: Vec<_> = online
        .iter()
        .filter(|(uuid, _)| bar.players.contains(uuid))
        .map(|(_, name)| member(name, true, teams.by_member(name)))
        .collect();
    match (setting, names.is_empty()) {
        (true, true) => success(
            "set.players.success.none",
            "Custom bossbar %s no longer has any players",
            [label(bar)],
        ),
        (false, true) => success(
            "get.players.none",
            "Custom bossbar %s has no players currently online",
            [label(bar)],
        ),
        (true, false) => success(
            "set.players.success.some",
            "Custom bossbar %s now has %s player(s): %s",
            [label(bar), count(names.len()), list(names)],
        ),
        (false, false) => success(
            "get.players.some",
            "Custom bossbar %s has %s player(s) currently online: %s",
            [label(bar), count(names.len()), list(names)],
        ),
    }
}

fn unchanged(edit: &Edit) -> Reply {
    let what = match edit {
        Edit::Name(_) => "name",
        Edit::Style(_) => "style",
        Edit::Color(_) => "color",
        Edit::Value(_) => "value",
        Edit::Max(_) => "maximum",
        Edit::Visible(true) => return failure("Nothing changed. The bossbar is already visible"),
        Edit::Visible(false) => return failure("Nothing changed. The bossbar is already hidden"),
        Edit::Players(_) => {
            return failure(
                "Nothing changed. Those players are already on the bossbar with nobody to add or remove",
            );
        }
    };
    failure(format!(
        "Nothing changed. That's already the {what} of this bossbar"
    ))
}

fn number(n: i32) -> Arg {
    Arg(Tag::Int(n), n.to_string())
}

fn apply(
    time: &Time,
    online: &[Online],
    selected: &[[u8; 16]],
    command: &Command,
) -> io::Result<Reply> {
    let bars = time.bosses();
    Ok(match command {
        Command::List => {
            let events = bars.list();
            if events.is_empty() {
                success("list.bars.none", "There are no custom bossbars active", [])
            } else {
                success(
                    "list.bars.some",
                    "There are %s custom bossbar(s) active: %s",
                    [
                        count(events.len()),
                        list(events.iter().map(label).collect()),
                    ],
                )
            }
        }
        Command::Add(id, name) => match bars.add(id, name.clone())? {
            Some(bar) => success("create.success", "Created custom bossbar %s", [label(&bar)]),
            None => failure(format!("A bossbar already exists with the ID '{id}'")),
        },
        Command::Remove(id) => match bars.remove(id) {
            Some(bar) => success("remove.success", "Removed custom bossbar %s", [label(&bar)]),
            None => unknown(id),
        },
        Command::Get(id, query) => {
            let Some(bar) = bars.get(id) else {
                return Ok(unknown(id));
            };
            match query {
                Query::Value => success(
                    "get.value",
                    "Custom bossbar %s has a value of %s",
                    [label(&bar), number(bar.value)],
                )
                .with_value(bar.value),
                Query::Max => success(
                    "get.max",
                    "Custom bossbar %s has a maximum of %s",
                    [label(&bar), number(bar.max)],
                )
                .with_value(bar.max),
                Query::Visible if bar.visible => success(
                    "get.visible.visible",
                    "Custom bossbar %s is currently visible",
                    [label(&bar)],
                )
                .with_value(1),
                Query::Visible => success(
                    "get.visible.hidden",
                    "Custom bossbar %s is currently hidden",
                    [label(&bar)],
                )
                .with_value(0),
                Query::Players => players(time, online, &bar, false),
            }
        }
        Command::Set(id, edit) => {
            let change = match edit {
                Edit::Name(name) => Change::Name(name.clone()),
                Edit::Color(color) => Change::Color(*color),
                Edit::Style(overlay) => Change::Overlay(*overlay),
                Edit::Value(value) => Change::Value(*value),
                Edit::Max(max) => Change::Max(*max),
                Edit::Visible(show) => Change::Visible(*show),
                // EntityArgument.getOptionalPlayers yields an empty selection
                // for a missing name or for @s on the dedicated console.
                Edit::Players(_) => Change::Players(selected.iter().copied().collect()),
            };
            let bar = match bars.set(id, change) {
                Ok(Some(bar)) => bar,
                Ok(None) => return Ok(unchanged(edit)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(unknown(id)),
                Err(e) => return Err(e),
            };
            match edit {
                Edit::Name(_) => success(
                    "set.name.success",
                    "Custom bossbar %s has been renamed",
                    [label(&bar)],
                ),
                Edit::Style(_) => success(
                    "set.style.success",
                    "Custom bossbar %s has changed style",
                    [label(&bar)],
                ),
                Edit::Color(_) => success(
                    "set.color.success",
                    "Custom bossbar %s has changed color",
                    [label(&bar)],
                ),
                Edit::Value(_) => success(
                    "set.value.success",
                    "Custom bossbar %s has changed value to %s",
                    [label(&bar), number(bar.value)],
                )
                .with_value(bar.value),
                Edit::Max(_) => success(
                    "set.max.success",
                    "Custom bossbar %s has changed maximum to %s",
                    [label(&bar), number(bar.max)],
                )
                .with_value(bar.max),
                Edit::Visible(true) => success(
                    "set.visible.success.visible",
                    "Custom bossbar %s is now visible",
                    [label(&bar)],
                ),
                Edit::Visible(false) => success(
                    "set.visible.success.hidden",
                    "Custom bossbar %s is now hidden",
                    [label(&bar)],
                ),
                Edit::Players(_) => players(time, online, &bar, true),
            }
        }
    })
}

pub(in crate::play) fn run(
    time: &Time,
    world: &World,
    roster: &Roster,
    sender: Option<[u8; 16]>,
    command: Command,
    select: impl FnOnce(&str) -> Vec<super::targets::Target>,
) -> io::Result<Reply> {
    let selected = match &command {
        Command::Set(_, Edit::Players(Some(target))) => {
            select(target).into_iter().map(|t| t.actor.uuid).collect()
        }
        _ => Vec::new(),
    };
    let online = match command {
        Command::Set(_, Edit::Players(_)) | Command::Get(_, Query::Players) => {
            roster.boss_targets(sender)
        }
        _ => vec![],
    };
    time.on_global(world, move |time| apply(time, &online, &selected, &command))
}

impl Session<'_> {
    pub(super) fn bossbar(
        &mut self,
        command: Command,
        source: &super::execute::Source,
    ) -> io::Result<()> {
        let reply = run(
            self.time,
            self.world,
            &self.slot.roster,
            Some(self.slot.profile_id),
            command,
            |target| source.select(self, target, true),
        )?;
        self.command_result = (!reply.failed).then_some(reply.value);
        self.sync_bosses()?;
        if reply.failed {
            self.system_message(reply.component)
        } else {
            self.command_success(reply.component, Some(&reply.text))
        }
    }
}
