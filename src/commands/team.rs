//! TeamCommand.register omits the empty branch in Canvas. Names use
//! Brigadier words, while member selection is limited to a single name or
//! @s and text components to literal labels.
use super::{CommandError, UNKNOWN, give};
use crate::nbt::Tag;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamCommand {
    List(Option<String>),
    Add(String, Option<Tag>),
    Remove(String),
    Join(String, Option<String>),
    Leave(String),
    Modify(String, TeamOption),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamOption {
    Display(Tag),
    Prefix(Tag),
    Suffix(Tag),
    Color(Option<u8>),
    FriendlyFire(bool),
    SeeInvisibles(bool),
    NameTag(u8),
    DeathMessage(u8),
    Collision(u8),
}

pub(super) const ACTIONS: [&str; 6] = ["list", "add", "remove", "join", "leave", "modify"];
pub(super) const OPTIONS: [&str; 9] = [
    "displayName",
    "color",
    "friendlyFire",
    "seeFriendlyInvisibles",
    "nametagVisibility",
    "deathMessageVisibility",
    "collisionRule",
    "prefix",
    "suffix",
];

// TeamColor, Team.Visibility and Team.CollisionRule stream codec IDs.
pub(crate) const TEAM_COLORS: [&str; 16] = [
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "dark_gray",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
];
pub(crate) const TEAM_VISIBILITY: [&str; 4] =
    ["always", "never", "hideForOtherTeams", "hideForOwnTeam"];
pub(crate) const TEAM_COLLISION: [&str; 4] = ["always", "never", "pushOtherTeams", "pushOwnTeam"];

pub(super) fn word(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-' | b'.'))
}

fn member(value: &str) -> Result<String, CommandError> {
    give::target_name(value)
        .then(|| value.to_owned())
        .ok_or(CommandError("Expected @s or one player name"))
}

// SnbtGrammar's quoted string escapes. Reject nonliteral components instead
// of silently stripping styling, selectors, references or active content.
fn literal(value: &str) -> Option<String> {
    let quote = value.chars().next()?;
    if !matches!(quote, '\'' | '"') {
        return (word(value)
            && !matches!(quote, '+' | '-' | '.' | '0'..='9')
            && !value.eq_ignore_ascii_case("true")
            && !value.eq_ignore_ascii_case("false"))
        .then(|| value.to_owned());
    }
    let mut chars = value[1..].strip_suffix(quote)?.chars();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        result.push(match c {
            c if c == quote => return None,
            '\\' => match chars.next()? {
                'b' => '\u{8}',
                's' => ' ',
                't' => '\t',
                'n' => '\n',
                'f' => '\u{c}',
                'r' => '\r',
                c @ ('\\' | '\'' | '"') => c,
                escape @ ('x' | 'u' | 'U') => {
                    let width = match escape {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let code = (0..width)
                        .try_fold(0u32, |n, _| Some((n << 4) | chars.next()?.to_digit(16)?))?;
                    char::from_u32(code)?
                }
                _ => return None,
            },
            _ => c,
        });
    }
    Some(result)
}

pub(super) fn label(value: &str) -> Result<Tag, CommandError> {
    const INVALID: CommandError = CommandError("Expected a literal text component");
    let value = if let Some(inner) = value.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        let (key, text) = inner.split_once(':').ok_or(INVALID)?;
        if literal(key.trim()).as_deref() != Some("text") {
            return Err(INVALID);
        }
        text.trim()
    } else if let Some(inner) = value.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        inner.trim()
    } else {
        value
    };
    Ok(Tag::String(literal(value).ok_or(INVALID)?.into()))
}

fn option(args: &str) -> Result<TeamOption, CommandError> {
    let (name, value) = args.split_once(' ').ok_or(UNKNOWN)?;
    let id = |choices: &[&str]| {
        choices
            .iter()
            .position(|&s| s == value)
            .map(|i| i as u8)
            .ok_or(UNKNOWN)
    };
    let flag = || value.parse::<bool>().map_err(|_| UNKNOWN);
    Ok(match name {
        "displayName" => TeamOption::Display(label(value)?),
        "prefix" => TeamOption::Prefix(label(value)?),
        "suffix" => TeamOption::Suffix(label(value)?),
        "color" if value == "reset" => TeamOption::Color(None),
        "color" => TeamOption::Color(Some(id(&TEAM_COLORS)?)),
        "friendlyFire" => TeamOption::FriendlyFire(flag()?),
        "seeFriendlyInvisibles" => TeamOption::SeeInvisibles(flag()?),
        "nametagVisibility" => TeamOption::NameTag(id(&TEAM_VISIBILITY)?),
        "deathMessageVisibility" => TeamOption::DeathMessage(id(&TEAM_VISIBILITY)?),
        "collisionRule" => TeamOption::Collision(id(&TEAM_COLLISION)?),
        _ => return Err(UNKNOWN),
    })
}

pub(super) fn parse(args: &str) -> Result<TeamCommand, CommandError> {
    if args == "list" {
        return Ok(TeamCommand::List(None));
    }
    let (action, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
    if action == "leave" {
        return member(rest).map(TeamCommand::Leave);
    }
    let (team, extra) = rest
        .split_once(' ')
        .map_or((rest, None), |(name, args)| (name, Some(args)));
    if !word(team) {
        return Err(UNKNOWN);
    }
    let name = team.to_owned();
    Ok(match action {
        "list" if extra.is_none() => TeamCommand::List(Some(name)),
        "remove" if extra.is_none() => TeamCommand::Remove(name),
        "add" => TeamCommand::Add(name, extra.map(label).transpose()?),
        "join" => TeamCommand::Join(name, extra.map(member).transpose()?),
        "modify" => TeamCommand::Modify(name, option(extra.ok_or(UNKNOWN)?)?),
        _ => return Err(UNKNOWN),
    })
}
