//! TitleCommand reads a text component using the SNBT grammar. Keep selectors
//! and scoreboard wildcards unresolved until delivery to each target.
use super::{Command, CommandError, TEAM_COLORS, UNKNOWN, spawnpoint, time_number, time_ticks};
use crate::nbt::{Compound, Tag, snbt};

pub(super) const ACTIONS: [&str; 6] = ["clear", "reset", "title", "subtitle", "actionbar", "times"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitlePosition {
    Title,
    Subtitle,
    ActionBar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TitleAction {
    Clear,
    Reset,
    Show(TitlePosition, Tag),
    Times([i32; 3]),
}

pub(super) fn ticks(value: &str) -> Result<i32, CommandError> {
    let (number, unit) = time_number(value).ok_or(UNKNOWN)?;
    let ticks = time_ticks(number, unit)?;
    if ticks < 0 {
        return Err(CommandError("Time cannot be negative"));
    }
    Ok(ticks)
}

fn message(value: &str) -> Result<Tag, CommandError> {
    snbt::value(value)
        .ok()
        .and_then(component)
        .ok_or(CommandError("Invalid text component"))
}

pub(super) fn tellraw(args: &str) -> Result<Command, CommandError> {
    let (target, value) = args.split_once(' ').ok_or(UNKNOWN)?;
    if !spawnpoint::target_name(target) {
        return Err(UNKNOWN);
    }
    Ok(Command::TellRaw {
        target: target.into(),
        message: message(value)?,
    })
}

pub(super) fn parse(args: &str) -> Result<Command, CommandError> {
    let (target, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
    if !spawnpoint::target_name(target) {
        return Err(UNKNOWN);
    }
    let action = match rest {
        "clear" => TitleAction::Clear,
        "reset" => TitleAction::Reset,
        _ => {
            let (action, value) = rest.split_once(' ').ok_or(UNKNOWN)?;
            if action == "times" {
                let mut parts = value.splitn(3, ' ');
                let mut next = || ticks(parts.next().ok_or(UNKNOWN)?);
                TitleAction::Times([next()?, next()?, next()?])
            } else {
                let kind = match action {
                    "title" => TitlePosition::Title,
                    "subtitle" => TitlePosition::Subtitle,
                    "actionbar" => TitlePosition::ActionBar,
                    _ => return Err(UNKNOWN),
                };
                TitleAction::Show(kind, message(value)?)
            }
        }
    };
    Ok(Command::Title {
        target: target.into(),
        action,
    })
}

fn component(tag: Tag) -> Option<Tag> {
    match tag {
        Tag::String(_) => Some(tag),
        Tag::List(elements) => {
            let mut items = elements.into_iter();
            let first = component(items.next()?)?;
            let mut rest = items.peekable();
            if rest.peek().is_none() {
                return Some(first);
            }
            let mut root = match first {
                Tag::Compound(fields) => fields,
                Tag::String(_) => [("text", first)].into_iter().collect(),
                _ => return None,
            };
            let mut extra = match root.remove("extra") {
                Some(Tag::List(list)) => list,
                _ => vec![],
            };
            for child in rest {
                extra.push(component(child)?);
            }
            root.insert("extra", Tag::List(extra));
            Some(Tag::Compound(root))
        }
        Tag::Compound(fields) => full(fields),
        _ => None,
    }
}

fn full(mut fields: Compound) -> Option<Tag> {
    let mut content = ["text", "translate", "keybind", "score", "selector"]
        .into_iter()
        .filter(|k| fields.get(k).is_some());
    let key = content.next()?;
    if content.next().is_some() {
        return None;
    }
    if let Some(kind) = fields.remove("type")
        && !matches!(kind,Tag::String(s) if s==key)
    {
        return None;
    }
    match (key, fields.get(key)?) {
        ("score", Tag::Compound(score)) if score.len() == 2 => {
            let Tag::String(owner) = score.get("name")? else {
                return None;
            };
            if owner.to_string_lossy().starts_with('@') && *owner != "@s" {
                return None;
            }
            if !matches!(score.get("objective"), Some(Tag::String(_))) {
                return None;
            }
        }
        ("score", _) => return None,
        ("selector", Tag::String(pattern))
            if spawnpoint::target_name(&pattern.to_string_lossy()) => {}
        ("selector", _) => return None,
        (_, Tag::String(_)) => {}
        _ => return None,
    }
    let mut normalized = Compound::new();
    normalized.insert(key, fields.remove(key)?);
    for (field, value) in fields.iter() {
        let name = field.to_string_lossy();
        let value = match (name.as_str(), value) {
            ("fallback", Tag::String(_)) if key == "translate" => value.clone(),
            ("extra" | "with", Tag::List(list)) => {
                let args = name == "with";
                if args && key != "translate" || !args && list.is_empty() {
                    return None;
                }
                if list.is_empty() {
                    continue;
                }
                let mut items = Vec::with_capacity(list.len());
                for child in list {
                    if args
                        && matches!(
                            child,
                            Tag::Byte(_)
                                | Tag::Short(_)
                                | Tag::Int(_)
                                | Tag::Long(_)
                                | Tag::Float(_)
                                | Tag::Double(_)
                        )
                    {
                        items.push(child.clone());
                    } else {
                        items.push(component(child.clone())?);
                    }
                }
                Tag::List(items)
            }
            (
                "bold" | "italic" | "underlined" | "strikethrough" | "obfuscated",
                Tag::Byte(0 | 1),
            ) => value.clone(),
            ("shadow_color", Tag::Int(_)) => value.clone(),
            ("color", Tag::String(color)) => {
                let color = color.to_string_lossy();
                if let Some(hex) = color.strip_prefix('#') {
                    let rgb = i32::from_str_radix(hex, 16).ok()?;
                    if !(0..=0xffffff).contains(&rgb) {
                        return None;
                    }
                    Tag::String(format!("#{rgb:06X}").into())
                } else if TEAM_COLORS.contains(&color.as_str()) {
                    value.clone()
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        normalized.insert(field.clone(), value);
    }
    if key == "text" && normalized.len() == 1 {
        return normalized.remove("text");
    }
    Some(Tag::Compound(normalized))
}
