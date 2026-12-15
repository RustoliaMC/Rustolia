use super::{Command, CommandError, UNKNOWN, stopwatch_id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeedOptions {
    pub salt: i32,
    pub world: bool,
    pub named: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RandomCommand {
    Draw {
        min: i32,
        max: i32,
        sequence: Option<String>,
        announce: bool,
    },
    Reset {
        sequence: Option<String>,
        options: Option<SeedOptions>,
    },
}

fn integer(s: &str) -> Result<i32, CommandError> {
    if s.starts_with('+') {
        return Err(UNKNOWN);
    }
    s.parse().map_err(|_| UNKNOWN)
}

fn range(s: &str) -> Result<(i32, i32), CommandError> {
    let Some((low, high)) = s.split_once("..") else {
        let n = integer(s)?;
        return Ok((n, n));
    };
    if low.is_empty() && high.is_empty() {
        return Err(UNKNOWN);
    }
    let min = if low.is_empty() {
        i32::MIN
    } else {
        integer(low)?
    };
    let max = if high.is_empty() {
        i32::MAX
    } else {
        integer(high)?
    };
    if min > max {
        return Err(CommandError("Min cannot be bigger than max"));
    }
    Ok((min, max))
}

pub(super) fn parse(args: &str, permissions: super::CommandSet) -> Result<Command, CommandError> {
    let mut words = args.split(' ');
    let action = words.next().ok_or(UNKNOWN)?;
    let named = permissions.contains(match action {
        "roll" => super::CommandKind::RandomRoll,
        "value" => super::CommandKind::RandomValue,
        "reset" => super::CommandKind::RandomReset,
        _ => return Err(UNKNOWN),
    });
    let value = words.next().filter(|s| !s.is_empty()).ok_or(UNKNOWN)?;
    let identifier = |s: &str| stopwatch_id(s).filter(|_| !s.is_empty()).ok_or(UNKNOWN);
    let request = match action {
        "value" | "roll" => {
            let (min, max) = range(value)?;
            let sequence = words.next().map(identifier).transpose()?;
            if sequence.is_some() && !named {
                return Err(UNKNOWN);
            }
            RandomCommand::Draw {
                min,
                max,
                sequence,
                announce: action == "roll",
            }
        }
        "reset" if named => {
            let sequence = if value == "*" {
                None
            } else {
                Some(identifier(value)?)
            };
            let flag = |s: &str| s.parse::<bool>().map_err(|_| UNKNOWN);
            let options = if let Some(seed) = words.next() {
                Some(SeedOptions {
                    salt: integer(seed)?,
                    world: words.next().map(flag).transpose()?.unwrap_or(true),
                    named: words.next().map(flag).transpose()?.unwrap_or(true),
                })
            } else {
                None
            };
            RandomCommand::Reset { sequence, options }
        }
        _ => return Err(UNKNOWN),
    };
    if words.next().is_some() {
        return Err(UNKNOWN);
    }
    Ok(Command::Random(request))
}
