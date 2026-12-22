//! BossBarCommands accepts an identifier before lookup. The live dispatcher
//! resolves saved bars and player targets only after parsing succeeds.
use super::{CommandError, PlayerSelector, UNKNOWN, stopwatch_id, team};
use crate::nbt::Tag;
use crate::protocol::boss::{Color, Overlay};

pub(super) const ACTIONS: [&str; 5] = ["add", "remove", "list", "set", "get"];
pub(super) const OPTIONS: [&str; 7] = [
    "name", "color", "style", "value", "max", "visible", "players",
];
pub(super) const QUERIES: [&str; 4] = ["value", "max", "visible", "players"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BossBarCommand {
    List,
    Add(String, Tag),
    Remove(String),
    Get(String, BossBarQuery),
    Set(String, BossBarOption),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossBarQuery {
    Value,
    Max,
    Visible,
    Players,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BossBarOption {
    Name(Tag),
    Color(Color),
    Style(Overlay),
    Value(i32),
    Max(i32),
    Visible(bool),
    /// A bare players literal clears the existing recipients.
    Players(Option<String>),
}

fn option(args: &str) -> Result<BossBarOption, CommandError> {
    use BossBarOption::*;
    if args == "players" {
        return Ok(Players(None));
    }
    let (name, value) = args.split_once(' ').ok_or(UNKNOWN)?;
    match name {
        "name" => team::label(value).map(Name),
        "color" => crate::protocol::boss::Color::from_name(value)
            .map(Color)
            .ok_or(UNKNOWN),
        "style" => Overlay::from_name(value).map(Style).ok_or(UNKNOWN),
        "visible" => value.parse().map(Visible).map_err(|_| UNKNOWN),
        "players" if PlayerSelector::prefix(value, true)?.1.is_empty() => {
            Ok(Players(Some(value.into())))
        }
        "value" | "max" if !value.starts_with('+') => {
            let n: i32 = value.parse().map_err(|_| UNKNOWN)?;
            match name {
                "value" if n >= 0 => Ok(Value(n)),
                "max" if n >= 1 => Ok(Max(n)),
                _ => Err(UNKNOWN),
            }
        }
        _ => Err(UNKNOWN),
    }
}

pub(super) fn parse(args: &str) -> Result<BossBarCommand, CommandError> {
    use BossBarCommand::*;
    if args == "list" {
        return Ok(List);
    }
    let (action, args) = args.split_once(' ').ok_or(UNKNOWN)?;
    let (raw, tail) = args
        .split_once(' ')
        .map_or((args, None), |(id, t)| (id, Some(t)));
    let id = stopwatch_id(raw).ok_or(CommandError("Invalid boss bar ID"))?;
    Ok(match (action, tail) {
        ("add", Some(label)) => Add(id, team::label(label)?),
        ("remove", None) => Remove(id),
        ("get", Some(field)) => Get(
            id,
            match field {
                "value" => BossBarQuery::Value,
                "max" => BossBarQuery::Max,
                "visible" => BossBarQuery::Visible,
                "players" => BossBarQuery::Players,
                _ => return Err(UNKNOWN),
            },
        ),
        ("set", Some(args)) => Set(id, option(args)?),
        _ => return Err(UNKNOWN),
    })
}
