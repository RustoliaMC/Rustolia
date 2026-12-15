//! Static click events and actions that use submitted input values.

use std::collections::HashMap;

use crate::{
    chat::ClickEvent,
    components::ComponentValueCodec,
    nbt::{Compound, Tag},
};

use super::{
    DialogHolder, codec::*, registry::DIALOG_ACTION_TYPE_REGISTRY, variable_chars::LETTER_OR_DIGIT,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Static(StaticAction),
    CommandTemplate(CommandTemplate),
    CustomAll(CustomAll),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticAction(pub ClickEvent);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandTemplate {
    pub template: ParsedTemplate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomAll {
    pub id: String,
    pub additions: Option<Compound>,
}

pub struct ActionTypes;

impl ActionTypes {
    pub const REGISTRY: &str = DIALOG_ACTION_TYPE_REGISTRY;
    pub const IDS: [&str; 9] = [
        "minecraft:open_url",
        "minecraft:run_command",
        "minecraft:suggest_command",
        "minecraft:show_dialog",
        "minecraft:change_page",
        "minecraft:copy_to_clipboard",
        "minecraft:custom",
        "minecraft:dynamic/run_command",
        "minecraft:dynamic/custom",
    ];
}

pub trait ValueGetter {
    fn as_template_substitution(&self) -> String;
    fn as_tag(&self) -> Tag;
}

impl ValueGetter for str {
    fn as_template_substitution(&self) -> String {
        self.to_owned()
    }

    fn as_tag(&self) -> Tag {
        Tag::String(self.into())
    }
}

impl ValueGetter for String {
    fn as_template_substitution(&self) -> String {
        self.clone()
    }

    fn as_tag(&self) -> Tag {
        self.as_str().as_tag()
    }
}

impl<T: ValueGetter + ?Sized> ValueGetter for &T {
    fn as_template_substitution(&self) -> String {
        (*self).as_template_substitution()
    }

    fn as_tag(&self) -> Tag {
        (*self).as_tag()
    }
}

impl Action {
    pub fn create_action<V: ValueGetter>(
        &self,
        parameters: &HashMap<String, V>,
    ) -> Result<ClickEvent> {
        Ok(match self {
            Self::Static(StaticAction(value)) => value.clone(),
            Self::CommandTemplate(action) => {
                ClickEvent::RunCommand(action.template.substitute(|name| {
                    parameters
                        .get(name)
                        .map_or_else(String::new, ValueGetter::as_template_substitution)
                })?)
            }
            Self::CustomAll(action) => {
                let mut payload = action.additions.clone().unwrap_or_default();
                for (key, value) in parameters {
                    payload.insert(key.as_str(), value.as_tag());
                }
                ClickEvent::Custom {
                    id: action.id.clone(),
                    payload: Some(Tag::Compound(payload)),
                }
            }
        })
    }
}

impl Codec for Action {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let fields = value.object()?;
        let kind = fields.require("type")?.id()?;
        Ok(match kind.as_str() {
            "minecraft:dynamic/run_command" => Self::CommandTemplate(CommandTemplate {
                template: ParsedTemplate::decode(fields.require("template")?, registry)?,
            }),
            "minecraft:dynamic/custom" => Self::CustomAll(CustomAll {
                id: fields.require("id")?.id()?,
                additions: fields.opt("additions", Source::dynamic_compound)?,
            }),
            "minecraft:show_dialog" => {
                let holder = DialogHolder::decode(fields.require("dialog")?, registry)?;
                Self::Static(StaticAction(ClickEvent::ShowDialog(
                    holder.to_nbt_with(registry)?,
                )))
            }
            "minecraft:change_page" => {
                let page = bounded("page", fields.require("page")?.int()?, i32::MAX)?;
                Self::Static(StaticAction(ClickEvent::ChangePage(page)))
            }
            kind if ActionTypes::IDS.contains(&kind) => {
                let mut click = Object::from_encoded(value.to_owned());
                // The click codec reads its click action under "action".
                let action = &kind["minecraft:".len()..];
                click.put("action", value.ops().string(action));
                let event = decode_click(click.finish().source())?;
                Self::Static(StaticAction(event))
            }
            _ => return Err(invalid(format!("unknown dialog action type {kind}"))),
        })
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        match self {
            Self::Static(StaticAction(event)) => {
                if let ClickEvent::ShowDialog(dialog) = event {
                    let holder = DialogHolder::from_nbt_with(dialog, registry)?;
                    fields.put("dialog", holder.encode(ops, registry)?);
                } else {
                    fields = Object::from_encoded(encode_click(ops, event.clone())?);
                    fields.remove("action");
                }
                fields.put(
                    "type",
                    ops.string(&format!("minecraft:{}", event.action().name())),
                );
            }
            Self::CommandTemplate(action) => {
                fields.put("type", ops.string("minecraft:dynamic/run_command"));
                fields.put("template", action.template.encode(ops, registry)?);
            }
            Self::CustomAll(action) => {
                fields.put("type", ops.string("minecraft:dynamic/custom"));
                fields.put("id", ops.string(&identifier(&action.id)?));
                if let Some(additions) = &action.additions {
                    fields.put("additions", ops.dynamic_compound(additions.clone())?);
                }
            }
        }
        Ok(fields.finish())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedTemplate {
    raw: String,
    segments: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)>,
    tail_start: usize,
}

impl ParsedTemplate {
    pub const MAX_COMMAND_LENGTH: usize = 2_000_000;

    pub fn is_valid_variable_name(name: &str) -> bool {
        name.chars().all(|c| {
            if c.is_ascii() {
                c.is_ascii_alphanumeric() || c == '_'
            } else {
                let cp = c as u32;
                cp <= u32::from(u16::MAX)
                    && LETTER_OR_DIGIT
                        .binary_search_by(|&(start, end)| {
                            if u32::from(end) < cp {
                                std::cmp::Ordering::Less
                            } else if u32::from(start) > cp {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                        .is_ok()
            }
        })
    }

    pub fn parse(raw: impl Into<String>) -> Result<Self> {
        let raw = raw.into();
        let error = |reason: &str| invalid(format!("Failed to parse template {raw}: {reason}"));
        let mut segments = Vec::new();
        let mut tail_start = 0;
        while let Some(offset) = raw[tail_start..].find("$(") {
            let marker = tail_start + offset;
            let name_start = marker + 2;
            let Some(name_len) = raw[name_start..].find(')') else {
                return Err(error("Unterminated macro variable"));
            };
            let name_end = name_start + name_len;
            let name = &raw[name_start..name_end];
            if !Self::is_valid_variable_name(name) {
                return Err(error(&format!("Invalid macro variable name '{name}'")));
            }
            segments.push((tail_start..marker, name_start..name_end));
            tail_start = name_end + 1;
        }
        if segments.is_empty() {
            return Err(error("No variables in macro"));
        }
        Ok(Self {
            raw,
            segments,
            tail_start,
        })
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn variables(&self) -> impl Iterator<Item = &str> {
        self.segments
            .iter()
            .map(|(_, range)| &self.raw[range.clone()])
    }

    pub fn instantiate(&self, arguments: &HashMap<String, String>) -> Result<String> {
        self.substitute(|name| arguments.get(name).map_or("", String::as_str))
    }

    fn substitute<S: AsRef<str>>(&self, mut get: impl FnMut(&str) -> S) -> Result<String> {
        let mut result = String::new();
        let mut length = 0usize;
        let mut append = |piece: &str| {
            length = length.saturating_add(piece.encode_utf16().count());
            if length > Self::MAX_COMMAND_LENGTH {
                return Err(invalid(format!("Command too long: {length} characters")));
            }
            result.push_str(piece);
            Ok(())
        };
        for (literal, name) in &self.segments {
            append(&self.raw[literal.clone()])?;
            append(get(&self.raw[name.clone()]).as_ref())?;
        }
        append(&self.raw[self.tail_start..])?;
        Ok(result)
    }
}

impl Codec for ParsedTemplate {
    fn decode(value: Source<'_>, _: &impl ComponentValueCodec) -> Result<Self> {
        Self::parse(value.string()?)
    }

    fn encode(&self, ops: Ops, _: &impl ComponentValueCodec) -> Result<Encoded> {
        Ok(ops.string(self.raw()))
    }
}

data_codec!(Action, ParsedTemplate);
