use super::World;
use super::team::{Arg, Reply, argument_error, failure, string, translated};
use crate::commands::random::RandomCommand;
use crate::nbt::{Tag, write_network};
use crate::play::roster::Roster;

fn number(value: i32) -> Arg {
    Arg(Tag::Int(value), value.to_string())
}

pub(in crate::play) fn execute(
    world: &World,
    roster: &Roster,
    source: Option<Arg>,
    request: RandomCommand,
) -> Reply {
    match request {
        RandomCommand::Draw {
            min,
            max,
            sequence,
            announce,
        } => {
            let span = i64::from(max) - i64::from(min);
            if span == 0 {
                return argument_error(
                    "commands.random.error.range_too_small",
                    vec![],
                    "The range of the random value must be at least 1".into(),
                );
            }
            if span >= i64::from(i32::MAX) {
                return argument_error(
                    "commands.random.error.range_too_large",
                    vec![],
                    "The range of the random value must be at most 2147483647".into(),
                );
            }
            let value = match world.random_draw(sequence.as_deref(), min, max) {
                Ok(value) => value,
                Err(e) => return failure(e.to_string()),
            };
            let mut reply = if announce {
                let player = source.is_some();
                let sender = source.unwrap_or_else(|| Arg(string("Server"), "Server".to_owned()));
                let roll = translated(
                    "commands.random.roll",
                    "%s rolled %s (from %s to %s)",
                    [sender, number(value), number(min), number(max)],
                );
                let mut body = match write_network(&roll.component) {
                    Ok(body) => body,
                    Err(e) => return failure(e.to_string()),
                };
                body.push(0);
                roster.announce_component(body);
                if player {
                    Reply::plain(String::new())
                } else {
                    roll
                }
            } else {
                translated(
                    "commands.random.sample.success",
                    "Randomized value: %s",
                    [number(value)],
                )
            };
            reply.value = value;
            reply
        }
        RandomCommand::Reset { sequence, options } => {
            let count = match world.random_reset(sequence.as_deref(), options) {
                Ok(count) => count,
                Err(e) => return failure(e.to_string()),
            };
            let mut reply = match sequence {
                Some(id) => translated(
                    "commands.random.reset.success",
                    "Reset random sequence %s",
                    [Arg(string(&id), id)],
                ),
                None => translated(
                    "commands.random.reset.all.success",
                    "Reset %s random sequence(s)",
                    [number(count)],
                ),
            };
            reply.value = count;
            reply
        }
    }
}
