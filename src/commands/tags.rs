use super::{Command, CommandError, UNKNOWN, data::Selector, team};

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub(crate) targets: Selector,
    pub(crate) action: Action,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    List,
    Add(String),
    Remove(String),
}

pub(super) fn parse(mut args: &str) -> Result<Command, CommandError> {
    let targets = Selector::read_entities(&mut args, true).map_err(|_| UNKNOWN)?;
    let action = match args.split_once(' ') {
        None if args == "list" => Action::List,
        Some(("add", name)) if team::word(name) => Action::Add(name.to_owned()),
        Some(("remove", name)) if team::word(name) => Action::Remove(name.to_owned()),
        _ => return Err(UNKNOWN),
    };
    Ok(Command::EntityTag(Box::new(Request { targets, action })))
}
