//! TeamCommand runs board operations globally and live membership edits on
//! the selected player's owner. A reply always describes the committed edit.
use super::{Session, World, time};
use crate::commands::{TeamCommand, TeamOption};
use crate::entity::EntityHandle;
use crate::nbt::{Compound, Tag};
use crate::play::roster::BoardMember;
use crate::region::ChunkPos;
use std::io;
use time::Time;
use time::teams::{COLLISION, COLORS, Team, TeamAction, VISIBILITY};

pub(in crate::play) struct Reply {
    pub(super) component: Tag,
    pub(super) text: String,
    pub(super) failed: bool,
    // CommandResponseTracker sums result values for multi-player feedback.
    pub(super) value: i32,
}

impl Reply {
    // Successful commands such as tellraw can complete without a second
    // system message to the issuing player.
    pub(super) fn silent(&self) -> bool {
        !self.failed && self.text.is_empty()
    }

    pub(super) fn plain(text: String) -> Self {
        Self {
            component: string(&text),
            text,
            failed: false,
            value: 1,
        }
    }

    pub(super) fn with_value(mut self, value: i32) -> Self {
        self.value = value;
        self
    }

    pub(in crate::play) fn console_result(self, result: &mut Option<i32>) -> io::Result<String> {
        *result = (!self.failed).then_some(self.value);
        self.console()
    }

    pub(in crate::play) fn console(self) -> io::Result<String> {
        if self.failed {
            Err(io::Error::new(io::ErrorKind::InvalidInput, self.text))
        } else {
            Ok(self.text)
        }
    }
}

pub(super) fn string(s: &str) -> Tag {
    Tag::String(s.into())
}

pub(super) fn literal(label: &Tag) -> String {
    match label {
        Tag::String(s) => s.to_string_lossy(),
        Tag::Compound(c) => c.get("text").map(literal).unwrap_or_default(),
        _ => String::new(),
    }
}

pub(in crate::play::game) fn translation(key: &str, args: Vec<Tag>) -> Compound {
    let mut fields = Compound::new();
    fields.insert("translate", string(key));
    if !args.is_empty() {
        fields.insert("with", Tag::List(args));
    }
    fields
}

// Each argument has its component and its unstyled console rendering.
pub(in crate::play) struct Arg(pub(super) Tag, pub(super) String);

fn success(key: &str, pattern: &str, args: impl IntoIterator<Item = Arg>) -> Reply {
    translated(&format!("commands.team.{key}"), pattern, args)
}

pub(super) fn translated(key: &str, pattern: &str, args: impl IntoIterator<Item = Arg>) -> Reply {
    let mut parts = pattern.split("%s");
    let mut text = parts.next().unwrap().to_owned();
    let mut values = Vec::new();
    for Arg(tag, rendered) in args {
        text.push_str(&rendered);
        text.push_str(parts.next().expect("command feedback placeholder"));
        values.push(tag);
    }
    debug_assert!(parts.next().is_none());
    Reply {
        component: Tag::Compound(translation(key, values)),
        text,
        failed: false,
        value: 1,
    }
}

// AbstractCommandExecution flattens errors raised inside the global task.
pub(super) fn failure(text: impl Into<String>) -> Reply {
    let text = text.into();
    Reply {
        component: time::global_failure(text.clone()),
        text,
        failed: true,
        value: 0,
    }
}

// Argument lookup fails before the task, retaining the translation.
pub(super) fn argument_error(key: &str, args: Vec<Tag>, text: String) -> Reply {
    let mut fields = Compound::new();
    fields.insert("text", string(""));
    fields.insert("color", string("red"));
    fields.insert(
        "extra",
        Tag::List(vec![Tag::Compound(translation(key, args))]),
    );
    Reply {
        component: Tag::Compound(fields),
        text,
        failed: true,
        value: 0,
    }
}

fn styled(text: &str, color: &str) -> Tag {
    let mut fields = Compound::new();
    fields.insert("text", string(text));
    fields.insert("color", string(color));
    Tag::Compound(fields)
}

fn identify(fields: &mut Compound, name: &str) {
    let mut hover = Compound::new();
    hover.insert("action", string("show_text"));
    hover.insert("value", string(name));
    fields.insert("hover_event", Tag::Compound(hover));
    fields.insert("insertion", string(name));
}

fn formatted(name: &str, display: &Tag, color: Option<u8>) -> Arg {
    let mut inner = if let Tag::Compound(fields) = display {
        fields.clone()
    } else {
        let mut fields = Compound::new();
        fields.insert("text", display.clone());
        fields
    };
    identify(&mut inner, name);
    let mut outer = translation("chat.square_brackets", vec![Tag::Compound(inner)]);
    if let Some(id) = color {
        outer.insert("color", string(COLORS[id as usize]));
    }
    Arg(Tag::Compound(outer), format!("[{}]", literal(display)))
}

pub(super) fn label(team: &Team) -> Arg {
    formatted(&team.name, &team.display, team.color)
}

pub(in crate::play::game) fn player_label(name: &str, team: Option<&Team>) -> (Tag, String) {
    let Arg(tag, display) = member(name, true, team);
    (tag, display)
}

pub(super) fn member(name: &str, online: bool, team: Option<&Team>) -> Arg {
    if !online {
        return Arg(string(name), name.to_owned());
    }
    let mut fields = Compound::new();
    let text = if let Some(team) = team {
        fields.insert("text", string(""));
        fields.insert(
            "extra",
            Tag::List(vec![team.prefix.clone(), string(name), team.suffix.clone()]),
        );
        if let Some(id) = team.color {
            fields.insert("color", string(COLORS[id as usize]));
        }
        format!("{}{name}{}", literal(&team.prefix), literal(&team.suffix))
    } else {
        fields.insert("text", string(name));
        name.to_owned()
    };
    let mut click = Compound::new();
    click.insert("action", string("suggest_command"));
    click.insert("command", string(&format!("/tell {name} ")));
    fields.insert("click_event", Tag::Compound(click));
    identify(&mut fields, name);
    Arg(Tag::Compound(fields), text)
}

pub(super) fn list(mut args: Vec<Arg>) -> Arg {
    if args.len() == 1 {
        return args.pop().unwrap();
    }
    let mut extra = Vec::new();
    let mut text = String::new();
    for Arg(tag, name) in args {
        if !extra.is_empty() {
            extra.push(styled(", ", "gray"));
            text.push_str(", ");
        }
        extra.push(tag);
        text.push_str(&name);
    }
    let mut fields = Compound::new();
    fields.insert("text", string(""));
    fields.insert("extra", Tag::List(extra));
    Arg(Tag::Compound(fields), text)
}

pub(super) fn count(n: usize) -> Arg {
    Arg(Tag::Int(n as i32), n.to_string())
}

fn list_members(team: &Team) -> Reply {
    if team.players.is_empty() {
        return success(
            "list.members.empty",
            "There are no members on team %s",
            [label(team)],
        );
    }
    let mut members: Vec<_> = team.players.iter().collect();
    // ComponentUtils.formatAndSortList uses String.compareTo.
    members.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let names = members
        .into_iter()
        .map(|s| Arg(styled(s, "green"), s.clone()))
        .collect();
    success(
        "list.members.success",
        "Team %s has %s member(s): %s",
        [label(team), count(team.players.len()), list(names)],
    )
}

fn modify(team: &Team, option: &TeamOption) -> Reply {
    use TeamOption::*;
    match option {
        Display(value) if value == &team.display => {
            failure("Nothing changed. That team already has that name")
        }
        Display(value) => success(
            "option.name.success",
            "Updated the name of team %s",
            [formatted(&team.name, value, team.color)],
        ),
        Prefix(value) => success(
            "option.prefix.success",
            "Team prefix set to %s",
            [Arg(value.clone(), literal(value))],
        ),
        Suffix(value) => success(
            "option.suffix.success",
            "Team suffix set to %s",
            [Arg(value.clone(), literal(value))],
        ),
        Color(color) if *color == team.color => {
            failure("Nothing changed. That team already has that color")
        }
        Color(None) => success(
            "option.color.clear.success",
            "Cleared the color for team %s",
            [formatted(&team.name, &team.display, None)],
        ),
        Color(Some(id)) => {
            let color = COLORS[*id as usize];
            success(
                "option.color.success",
                "Updated the color for team %s to %s",
                [
                    formatted(&team.name, &team.display, Some(*id)),
                    Arg(string(color), color.to_owned()),
                ],
            )
        }
        FriendlyFire(on) if *on == team.friendly_fire => failure(if *on {
            "Nothing changed. Friendly fire is already enabled for that team"
        } else {
            "Nothing changed. Friendly fire is already disabled for that team"
        }),
        FriendlyFire(true) => success(
            "option.friendlyfire.enabled",
            "Enabled friendly fire for team %s",
            [label(team)],
        ),
        FriendlyFire(false) => success(
            "option.friendlyfire.disabled",
            "Disabled friendly fire for team %s",
            [label(team)],
        ),
        SeeInvisibles(on) if *on == team.see_invisibles => failure(if *on {
            "Nothing changed. That team can already see invisible teammates"
        } else {
            "Nothing changed. That team already can't see invisible teammates"
        }),
        SeeInvisibles(true) => success(
            "option.seeFriendlyInvisibles.enabled",
            "Team %s can now see invisible teammates",
            [label(team)],
        ),
        SeeInvisibles(false) => success(
            "option.seeFriendlyInvisibles.disabled",
            "Team %s can no longer see invisible teammates",
            [label(team)],
        ),
        NameTag(id) if *id == team.name_tag => {
            failure("Nothing changed. Nametag visibility is already that value")
        }
        DeathMessage(id) if *id == team.death_message => {
            failure("Nothing changed. Death message visibility is already that value")
        }
        Collision(id) if *id == team.collision => {
            failure("Nothing changed. Collision rule is already that value")
        }
        NameTag(id) | DeathMessage(id) | Collision(id) => {
            let (field, description) = match option {
                NameTag(_) => ("nametagVisibility", "Nametag visibility"),
                DeathMessage(_) => ("deathMessageVisibility", "Death message visibility"),
                _ => ("collisionRule", "Collision rule"),
            };
            let index = *id as usize;
            let (kind, raw, shown) = if matches!(option, Collision(_)) {
                (
                    "collision",
                    COLLISION[index],
                    ["Always", "Never", "Push other teams", "Push own team"][index],
                )
            } else {
                (
                    "visibility",
                    VISIBILITY[index],
                    [
                        "Always",
                        "Never",
                        "Hide for other teams",
                        "Hide for own team",
                    ][index],
                )
            };
            let rule = translation(&format!("team.{kind}.{raw}"), vec![]);
            success(
                &format!("option.{field}.success"),
                &format!("{description} for team %s is now \"%s\""),
                [label(team), Arg(Tag::Compound(rule), shown.to_owned())],
            )
        }
    }
}

fn execute(
    time: &Time,
    command: &TeamCommand,
    player: &str,
    owner: Option<(&EntityHandle, ChunkPos)>,
) -> Reply {
    use TeamCommand::*;
    loop {
        let teams = time.teams();
        if !teams.supported() {
            return failure("Unsupported saved scoreboard teams");
        }
        let (action, reply) = match command {
            List(None) => {
                let all = teams.all();
                return if all.is_empty() {
                    success("list.teams.empty", "There are no teams", [])
                } else {
                    success(
                        "list.teams.success",
                        "There are %s team(s): %s",
                        [count(all.len()), list(all.iter().map(label).collect())],
                    )
                };
            }
            Add(name, display) => {
                if teams.get(name).is_some() {
                    return failure("A team already exists by that name");
                }
                let display_name = formatted(name, display.as_ref().unwrap_or(&string(name)), None);
                (
                    TeamAction::Add(name.clone(), display.clone()),
                    success("add.success", "Created team %s", [display_name]),
                )
            }
            Leave(_) => {
                if player.is_empty() {
                    return no_player(command);
                }
                if teams.by_member(player).is_none() {
                    // CommandResponseTracker counts only successful changes.
                    return success(
                        "leave.success.multiple",
                        "Removed %s members from any team",
                        [count(0)],
                    );
                }
                (
                    TeamAction::Leave(player.to_owned()),
                    success(
                        "leave.success.single",
                        "Removed %s from any team",
                        [member(player, owner.is_some(), None)],
                    ),
                )
            }
            List(Some(name)) | Remove(name) | Join(name, _) | Modify(name, _) => {
                let Some(team) = teams.get(name) else {
                    return argument_error(
                        "team.notFound",
                        vec![string(name)],
                        format!("Unknown team '{name}'"),
                    );
                };
                match command {
                    List(_) => return list_members(team),
                    Remove(_) => (
                        TeamAction::Remove(name.clone()),
                        success("remove.success", "Removed team %s", [label(team)]),
                    ),
                    Join(..) if player.is_empty() => return no_player(command),
                    Join(..) => (
                        TeamAction::Join(name.clone(), player.to_owned()),
                        success(
                            "join.success.single",
                            "Added %s to team %s",
                            [member(player, owner.is_some(), Some(team)), label(team)],
                        ),
                    ),
                    Modify(_, option) => (
                        TeamAction::Modify(name.clone(), option.clone()),
                        modify(team, option),
                    ),
                    _ => unreachable!(),
                }
            }
        };
        if reply.failed {
            return reply;
        }
        let apply = || time.change_team(&teams, action);
        let result = if let Some((entity, chunk)) = owner {
            let Some(result) = entity.while_attached(chunk, apply) else {
                return failure("Player moved or disconnected");
            };
            result
        } else {
            apply()
        };
        match result {
            Ok(None) => continue, // Another owner changed the board. Recheck the new snapshot.
            Ok(Some(_)) => return reply,
            Err(error) => return failure(error.to_string()),
        }
    }
}

fn no_player(command: &TeamCommand) -> Reply {
    if matches!(command, TeamCommand::Join(_, None)) {
        argument_error(
            "permissions.requires.entity",
            vec![],
            "An entity is required to run this command here".into(),
        )
    } else {
        argument_error(
            "argument.entity.notfound.entity",
            vec![],
            "No entity was found".into(),
        )
    }
}

pub(in crate::play) fn run(
    time: &Time,
    world: &World,
    sender: Option<&str>,
    online: &[(String, BoardMember)],
    command: TeamCommand,
) -> io::Result<Reply> {
    let target = match &command {
        TeamCommand::Join(_, name) => name.as_deref().unwrap_or("@s"),
        TeamCommand::Leave(name) => name.as_str(),
        _ => "",
    };
    let target = if target == "@s" {
        sender.unwrap_or_default()
    } else {
        target
    };
    // ScoreHolderArgument prefers the online player's canonical spelling.
    // An unmatched name remains a valid score holder with no entity.
    if let Some((name, member)) = online
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(target))
    {
        let Some(chunk) = member.entity.attached_chunk() else {
            return Ok(failure("Player moved or disconnected"));
        };
        if world.live.owns_global() {
            return Ok(failure("Cannot wait for a player from the global owner"));
        }
        let (name, entity, time) = (name.clone(), member.entity.clone(), time.clone());
        return Ok(member
            .on_owner(chunk, move |_| {
                execute(&time, &command, &name, Some((&entity, chunk)))
            })?
            .unwrap_or_else(|| failure("Player moved or disconnected")));
    }
    let target = target.to_owned();
    let apply = move |time: &Time| Ok(execute(time, &command, &target, None));
    if world.live.owns_global() && !world.live.is_stopped() {
        apply(time)
    } else {
        time.on_global(world, apply)
    }
}

impl Session<'_> {
    pub(super) fn team(&mut self, command: TeamCommand) -> io::Result<()> {
        // A player's own handle is already authoritative before the first
        // published pose makes them visible to other connections.
        let targets = match &command {
            TeamCommand::Join(_, Some(name)) | TeamCommand::Leave(name)
                if name != "@s" && !name.eq_ignore_ascii_case(&self.slot.name) =>
            {
                self.slot.team_targets()
            }
            TeamCommand::Join(..) | TeamCommand::Leave(_) => {
                vec![self.slot.team_target()]
            }
            _ => Vec::new(),
        };
        let reply = run(
            self.time,
            self.world,
            Some(&self.slot.name),
            &targets,
            command,
        )?;
        self.sync_scoreboard()?;
        if reply.failed {
            self.system_message(reply.component)
        } else {
            self.command_success(reply.component, Some(&reply.text))
        }
    }
}
