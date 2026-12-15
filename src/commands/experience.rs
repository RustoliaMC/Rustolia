use super::{Command, CommandError, UNKNOWN, give};

pub(super) const ACTIONS: [&str; 3] = ["add", "set", "query"];
pub(super) const UNITS: [&str; 2] = ["points", "levels"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExperienceAction {
    Add(i32),
    Set(i32),
    Query,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExperienceUnit {
    Points,
    Levels,
}

// IntegerArgumentType.integer() for add, integer(0) for set. Brigadier
// rejects a leading plus, even though Rust's integer parser accepts it.
pub(super) fn amount(action: &str, text: &str) -> Option<ExperienceAction> {
    if text.starts_with('+') {
        return None;
    }
    let amount = text.parse::<i32>().ok()?;
    match action {
        "add" => Some(ExperienceAction::Add(amount)),
        "set" if amount >= 0 => Some(ExperienceAction::Set(amount)),
        _ => None,
    }
}

pub(super) fn parse(args: &str) -> Result<Command, CommandError> {
    let (action, args) = args.split_once(' ').ok_or(UNKNOWN)?;
    let (target, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
    if !give::target_name(target) {
        return Err(CommandError("Expected a player name or @s"));
    }
    let (action, unit) = if action == "query" {
        (ExperienceAction::Query, rest)
    } else {
        let (number, unit) = rest.split_once(' ').unwrap_or((rest, "points"));
        (amount(action, number).ok_or(UNKNOWN)?, unit)
    };
    let unit = match unit {
        "points" => ExperienceUnit::Points,
        "levels" => ExperienceUnit::Levels,
        _ => return Err(UNKNOWN),
    };
    Ok(Command::Experience {
        target: target.to_owned(),
        action,
        unit,
    })
}
