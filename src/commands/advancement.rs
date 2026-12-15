//! Syntax only. The mounted advancement tree resolves ids and criteria.
use super::{Command, CommandError, UNKNOWN, spawnpoint, stopwatch_id};

pub(super) const MODES: [&str; 5] = ["only", "from", "until", "through", "everything"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdvancementScope {
    Only(String, Option<String>),
    From(String),
    Until(String),
    Through(String),
    Everything,
}

pub(super) fn parse(args: &str) -> Result<Command, CommandError> {
    let (action, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
    let grant = match action {
        "grant" => true,
        "revoke" => false,
        _ => return Err(UNKNOWN),
    };
    let (target, rest) = rest.split_once(' ').ok_or(UNKNOWN)?;
    if !spawnpoint::target_name(target) {
        return Err(UNKNOWN);
    }
    let scope = if rest == "everything" {
        AdvancementScope::Everything
    } else {
        let (mode, rest) = rest.split_once(' ').ok_or(UNKNOWN)?;
        // The criterion is Brigadier's greedy string and may contain spaces.
        let (id, criterion) = match rest.split_once(' ') {
            Some((id, tail)) if mode == "only" && !tail.is_empty() => (id, Some(tail.to_owned())),
            Some(_) => return Err(UNKNOWN),
            None => (rest, None),
        };
        let id = stopwatch_id(id).filter(|_| !id.is_empty()).ok_or(UNKNOWN)?;
        match mode {
            "only" => AdvancementScope::Only(id, criterion),
            "from" => AdvancementScope::From(id),
            "until" => AdvancementScope::Until(id),
            "through" => AdvancementScope::Through(id),
            _ => return Err(UNKNOWN),
        }
    };
    Ok(Command::Advancement {
        target: target.into(),
        grant,
        scope,
    })
}
