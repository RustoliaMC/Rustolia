use super::{Command, CommandError, CommandKind, PlayerSelector, UNKNOWN};
use crate::nbt::{Tag, snbt};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Operator(bool),
    Kick(Option<String>),
    Transfer { hostname: String, port: u16 },
    Ban(Option<String>),
    Pardon,
    IpBan(String, Option<String>),
    IpPardon(String),
    BanList(&'static str),
    Whitelist(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub(crate) action: Action,
    pub(crate) targets: Option<PlayerSelector>,
}

impl Request {
    pub(crate) fn reason(&self) -> Option<&str> {
        match &self.action {
            Action::Ban(text) | Action::IpBan(_, text) | Action::Kick(text) => text.as_deref(),
            _ => None,
        }
    }
}

pub(super) fn hostname(input: &str) -> Result<(String, &str), CommandError> {
    if input.starts_with(['"', '\'']) {
        let (Tag::String(name), tail) = snbt::prefix(input).map_err(|_| UNKNOWN)? else {
            return Err(UNKNOWN);
        };
        if !tail.is_empty() && !tail.starts_with(' ') {
            return Err(UNKNOWN);
        }
        Ok((name.to_string_lossy(), tail.trim_start_matches(' ')))
    } else {
        let (name, tail) = input.split_once(' ').unwrap_or((input, ""));
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-.+".contains(&c))
        {
            return Err(UNKNOWN);
        }
        Ok((name.to_owned(), tail))
    }
}

pub(super) fn parse(kind: CommandKind, mut args: &str) -> Result<Command, CommandError> {
    use CommandKind::*;
    let mut targets = None;
    let action = match kind {
        Transfer => {
            let (hostname, rest) = hostname(args)?;
            let mut port = 25565;
            args = rest;
            if !rest.is_empty() {
                let (value, tail) = rest.split_once(' ').unwrap_or((rest, ""));
                if value.starts_with('+') {
                    return Err(UNKNOWN);
                }
                port = value
                    .parse::<u16>()
                    .ok()
                    .filter(|v| *v != 0)
                    .ok_or(UNKNOWN)?;
                args = tail;
                if !args.is_empty() {
                    targets = Some(PlayerSelector::parse(&mut args)?);
                }
            }
            Action::Transfer { hostname, port }
        }
        Whitelist => {
            let (verb, tail) = args.split_once(' ').unwrap_or((args, ""));
            let verb = ["on", "off", "list", "reload", "add", "remove"]
                .into_iter()
                .find(|w| *w == verb)
                .ok_or(UNKNOWN)?;
            args = tail;
            if matches!(verb, "add" | "remove") {
                targets = Some(PlayerSelector::parse(&mut args)?);
            }
            Action::Whitelist(verb)
        }
        BanIp | PardonIp => {
            let (target, reason) = args.split_once(' ').unwrap_or((args, ""));
            if target.is_empty()
                || !target
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-+.".contains(&b))
            {
                return Err(UNKNOWN);
            }
            args = "";
            if kind == BanIp {
                Action::IpBan(target.into(), (!reason.is_empty()).then(|| reason.into()))
            } else {
                if !reason.is_empty() {
                    return Err(UNKNOWN);
                }
                Action::IpPardon(target.into())
            }
        }
        BanList => {
            let list = ["", "players", "ips"]
                .into_iter()
                .find(|s| *s == args)
                .ok_or(UNKNOWN)?;
            args = "";
            Action::BanList(list)
        }
        Op | Deop | Ban | Pardon | Kick => {
            targets = Some(PlayerSelector::parse(&mut args)?);
            match kind {
                Op | Deop => Action::Operator(kind == Op),
                Pardon => Action::Pardon,
                _ => {
                    let text = (!args.is_empty()).then(|| args.to_owned());
                    args = "";
                    if kind == Kick {
                        Action::Kick(text)
                    } else {
                        Action::Ban(text)
                    }
                }
            }
        }
        _ => return Err(UNKNOWN),
    };
    if !args.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(Command::Admin(Box::new(Request { action, targets })))
}
