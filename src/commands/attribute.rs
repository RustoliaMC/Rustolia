//! AttributeCommand resolves one living entity, a resource and an optional
//! modifier identifier. The scale applies to command results, not feedback.
use super::{Command, CommandError, RegistrySnapshot, data::Selector};
use crate::attributes::{Key, Modifier, OPERATIONS, REGISTRY, identifier};

pub const USAGE: &str = "attribute <target> <attribute> <get [scale]|base get [scale]|base set value|base reset|modifier add id value operation|modifier remove id|modifier value get id [scale]>";
const INVALID: CommandError = CommandError(USAGE);

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub(crate) target: Selector,
    pub(crate) key: Key,
    pub(crate) action: Action,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Value(f64),
    Base(f64),
    Set(f64),
    Reset,
    Add(Modifier),
    Remove(String),
    Modifier(String, f64),
}

impl Action {
    pub(crate) fn writes(&self) -> bool {
        matches!(
            self,
            Self::Set(_) | Self::Reset | Self::Add(_) | Self::Remove(_)
        )
    }
}

fn number(s: &str) -> Result<f64, CommandError> {
    if s.bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.'))
    {
        return s
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or(INVALID);
    }
    Err(INVALID)
}
fn scale(words: &[&str]) -> Result<f64, CommandError> {
    match words {
        [] => Ok(1.),
        [n] => number(n),
        _ => Err(INVALID),
    }
}

pub(super) fn parse(mut input: &str, registry: &RegistrySnapshot) -> Result<Command, CommandError> {
    let target = Selector::read(&mut input).map_err(|_| INVALID)?;
    let (id, action) = input.split_once(' ').ok_or(INVALID)?;
    let key = Key::parse(id)
        .filter(|k| registry.id(REGISTRY, k.id()).is_some())
        .ok_or(CommandError("Unknown or unsupported attribute"))?;
    let id = |raw: &str| identifier(raw).ok_or(INVALID);
    let words = action.split_whitespace().collect::<Vec<_>>();
    let action = match words.as_slice() {
        ["get", rest @ ..] => Action::Value(scale(rest)?),
        ["base", "get", rest @ ..] => Action::Base(scale(rest)?),
        ["base", "set", value] => Action::Set(number(value)?),
        ["base", "reset"] => Action::Reset,
        ["modifier", "add", name, amount, operation] => Action::Add(Modifier {
            id: id(name)?,
            amount: number(amount)?,
            op: OPERATIONS
                .iter()
                .position(|s| s == operation)
                .ok_or(INVALID)? as u8,
        }),
        ["modifier", "remove", name] => Action::Remove(id(name)?),
        ["modifier", "value", "get", name, rest @ ..] => Action::Modifier(id(name)?, scale(rest)?),
        _ => return Err(INVALID),
    };
    Ok(Command::Attribute(Box::new(Request {
        target,
        key,
        action,
    })))
}
