use super::{Player, Roster, Session, World, mailbox, targets, team};
use crate::commands::data::{Accessor, Candidate, Feedback, Request, Selector};
use crate::level::BuiltinDimension;
use crate::nbt::{Compound, Tag};
use crate::play::dimensions::Worlds;
use std::io;
use team::{Arg, Reply, failure, string, translated};

#[derive(Clone)]
enum Destination {
    Actor(BuiltinDimension, Candidate),
    Block([i32; 3]),
    Player(i32, [u8; 16], String),
    Storage(String),
}

/// A player source is snapshotted on its own connection, then passed to
/// the destination owner in the command's original world. The command
/// sender never waits synchronously on another player's command queue.
#[derive(Clone)]
pub(in crate::play) struct PlayerTask {
    id: i32,
    uuid: [u8; 16],
    request: Request,
    to: Option<(BuiltinDimension, Destination)>,
}

enum Answer {
    Direct(Reply),
    Target(String, mailbox::Action),
}

struct Context<'a> {
    worlds: &'a Worlds,
    world: &'a World,
    coordinates: crate::command_args::coordinates::CoordinateSource,
    select: &'a dyn Fn(&Selector) -> Vec<targets::Target>,
}

impl Context<'_> {
    fn resolve(&self, selector: &Selector) -> io::Result<Destination> {
        let mut selected = (self.select)(selector);
        let target = selected
            .pop()
            .ok_or_else(|| io::Error::other("No entity was found"))?;
        if !selected.is_empty() {
            return Err(io::Error::other("Only one entity is allowed"));
        }
        Ok(if let Some(name) = target.player {
            Destination::Player(target.actor.id, target.actor.uuid, name)
        } else {
            Destination::Actor(target.dimension, target.actor)
        })
    }

    fn destination(&self, a: &Accessor) -> io::Result<Destination> {
        match a {
            Accessor::Storage(id) => Ok(Destination::Storage(id.clone())),
            Accessor::Block(pos) => pos
                .clone()
                .resolve(self.coordinates)
                .map(Destination::Block)
                .map_err(|_| io::Error::other("That position is out of this world")),
            Accessor::Entity(selector) => self.resolve(selector),
        }
    }

    fn run(&self, mut request: Request) -> io::Result<Answer> {
        let target = self.destination(&request.target)?;
        if let Destination::Player(id, uuid, name) = target {
            return Ok(Answer::Target(
                name,
                mailbox::Action::Data(Box::new(PlayerTask {
                    id,
                    uuid,
                    request,
                    to: None,
                })),
            ));
        }
        if let Some(source) = request.source_accessor() {
            let snapshot = match self.destination(source)? {
                Destination::Actor(dimension, actor) => {
                    let level = self
                        .worlds
                        .get(dimension)
                        .ok_or_else(|| io::Error::other("World unavailable"))?;
                    Some(level.world.access_data(actor, |data| Ok(data.clone()))?)
                }
                Destination::Block(pos) => {
                    Some(self.world.block_data(pos, |data| Ok(data.clone()))?)
                }
                Destination::Storage(_) => None,
                Destination::Player(id, uuid, name) => {
                    return Ok(Answer::Target(
                        name,
                        mailbox::Action::Data(Box::new(PlayerTask {
                            id,
                            uuid,
                            request,
                            to: Some((self.world.dimension(), target)),
                        })),
                    ));
                }
            };
            if let Some(data) = snapshot {
                request.bind_source(data);
            }
        }
        Ok(Answer::Direct(target.apply(
            self.worlds,
            self.world,
            request,
        )?))
    }
}

impl Destination {
    fn apply(self, worlds: &Worlds, world: &World, request: Request) -> io::Result<Reply> {
        let source = if matches!(self, Destination::Storage(_)) {
            Compound::new()
        } else {
            request
                .source()
                .map(|id| worlds.data_source(id))
                .transpose()?
                .unwrap_or_default()
        };
        Ok(match self {
            Destination::Storage(id) => answer(text(id), false, worlds.data_command(request)?),
            Destination::Block(pos) => {
                let feedback =
                    world.block_data(pos, move |fields| request.apply(fields, source))?;
                block_answer(pos, feedback)
            }
            Destination::Actor(dimension, actor) => {
                let level = worlds
                    .get(dimension)
                    .ok_or_else(|| io::Error::other("World unavailable"))?;
                let (label, feedback) = level.world.access_data(actor, move |fields| {
                    let feedback = request.apply(fields, source)?;
                    let name = match fields.get("CustomName") {
                        Some(Tag::String(name)) => Some(name.to_string_lossy()),
                        _ => None,
                    };
                    Ok((name, feedback))
                })?;
                answer(
                    label.map(text).unwrap_or_else(|| entity_name(actor.kind)),
                    true,
                    feedback,
                )
            }
            Destination::Player(..) => unreachable!(),
        })
    }
}

pub(super) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    source: &super::execute::Source,
    request: Request,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.message("Command storage is unavailable");
    };
    let Some(world) = source.world(session) else {
        return session.command_reply(failure("World unavailable"));
    };
    let context = Context {
        worlds,
        world,
        coordinates: source.coordinates(session),
        select: &|selector| source.select_arg(session, selector, false),
    };
    match context.run(request) {
        Ok(Answer::Direct(reply)) => session.command_reply(checked(reply)),
        Ok(Answer::Target(name, action)) => player.target_command(session, &name, action),
        Err(error) => session.command_reply(failure(error.to_string())),
    }
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    coordinates: crate::command_args::coordinates::CoordinateSource,
    request: Request,
    select: impl Fn(&Selector) -> Vec<targets::Target>,
    result: &mut Option<i32>,
) -> io::Result<String> {
    let context = Context {
        worlds,
        world,
        coordinates,
        select: &select,
    };
    match context.run(request)? {
        Answer::Direct(reply) => reply.console_result(result),
        Answer::Target(name, action) => mailbox::console(world, roster, &name, action),
    }
}

pub(super) fn read_player(player: &Player, session: &Session<'_>, task: PlayerTask) -> Reply {
    let PlayerTask {
        id,
        uuid,
        mut request,
        to,
    } = task;
    if id != session.slot.id || uuid != session.slot.profile_id {
        return mailbox::missing_entity();
    }
    if let Some((dimension, target)) = to {
        let Some(worlds) = session.worlds else {
            return failure("Data source unavailable");
        };
        let Some(level) = worlds.get(dimension) else {
            return failure("World unavailable");
        };
        return match player.data_snapshot(session).and_then(|data| {
            request.bind_source(data);
            target.apply(worlds, &level.world, request)
        }) {
            Ok(reply) => checked(reply),
            Err(error) => failure(error.to_string()),
        };
    }
    if request.writable() {
        return failure("Unable to modify player data");
    }
    match player
        .data_snapshot(session)
        .and_then(|mut data| request.apply(&mut data, Compound::new()))
    {
        Ok(feedback) => {
            let teams = session.time.teams();
            let name = &session.slot.name;
            checked(answer(
                team::member(name, true, teams.by_member(name)),
                true,
                feedback,
            ))
        }
        Err(error) => failure(error.to_string()),
    }
}

fn checked(reply: Reply) -> Reply {
    // Large tags can exceed the modified UTF-8 string size even when
    // they are legal in the saved data. Never close a command connection.
    if crate::nbt::write_network(&reply.component).is_err() {
        failure("Resulting NBT too large")
    } else {
        reply
    }
}

fn text(s: String) -> Arg {
    Arg(string(&s), s)
}

fn block_answer(pos: [i32; 3], feedback: Feedback) -> Reply {
    let [x, y, z] = pos.map(|n| Arg(Tag::Int(n), n.to_string()));
    match feedback {
        Feedback::Modified => translated(
            "commands.data.block.modified",
            "Modified block data of %s, %s, %s",
            [x, y, z],
        ),
        Feedback::Pretty(value, result) => translated(
            "commands.data.block.query",
            "%s, %s, %s has the following block data: %s",
            [x, y, z, text(value)],
        )
        .with_value(result),
        Feedback::Scaled {
            path,
            factor,
            result,
        } => translated(
            "commands.data.block.get",
            "%s at %s, %s, %s after scale factor of %s is %s",
            [
                text(path),
                x,
                y,
                z,
                text(factor),
                Arg(Tag::Int(result), result.to_string()),
            ],
        )
        .with_value(result),
    }
}

pub(super) fn entity_name(id: &str) -> Arg {
    let short = id.strip_prefix("minecraft:").unwrap_or(id);
    let plain = short
        .split('_')
        .map(|word| {
            let mut s = word.to_owned();
            if let Some(first) = s.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            s
        })
        .collect::<Vec<_>>()
        .join(" ");
    Arg(
        Tag::Compound(team::translation(
            &format!("entity.minecraft.{short}"),
            vec![],
        )),
        plain,
    )
}

fn answer(name: Arg, entity: bool, feedback: Feedback) -> Reply {
    match feedback {
        Feedback::Modified if entity => translated(
            "commands.data.entity.modified",
            "Modified entity data of %s",
            [name],
        ),
        Feedback::Modified => translated(
            "commands.data.storage.modified",
            "Modified storage %s",
            [name],
        ),
        Feedback::Pretty(value, result) if entity => translated(
            "commands.data.entity.query",
            "%s has the following entity data: %s",
            [name, text(value)],
        )
        .with_value(result),
        Feedback::Pretty(value, result) => translated(
            "commands.data.storage.query",
            "Storage %s has the following contents: %s",
            [name, text(value)],
        )
        .with_value(result),
        Feedback::Scaled {
            path,
            factor,
            result,
        } => {
            let (key, message) = if entity {
                (
                    "commands.data.entity.get",
                    "%s on %s after scale factor of %s is %s",
                )
            } else {
                (
                    "commands.data.storage.get",
                    "%s in storage %s after scale factor of %s is %s",
                )
            };
            translated(
                key,
                message,
                [
                    text(path),
                    name,
                    text(factor),
                    Arg(Tag::Int(result), result.to_string()),
                ],
            )
            .with_value(result)
        }
    }
}
