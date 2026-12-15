//! Selector option state and access to the server's entity selector parser.

use super::{Reader, Result, SyntaxError};
use crate::commands::data::Selector;
use std::collections::HashSet;

pub mod options {
    use super::HashSet;

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    enum Limitation {
        #[default]
        None,
        Single,
        Multiple,
    }

    #[derive(Clone, Debug, Default)]
    pub struct InvertableSetOptionState {
        state: Limitation,
        tags: HashSet<String>,
    }

    impl InvertableSetOptionState {
        pub fn can_parse_positive_element(&self) -> bool {
            self.state == Limitation::None
        }

        pub fn can_parse_negative_element(&self) -> bool {
            self.can_parse_any()
        }

        pub fn can_parse_any_tag(&self) -> bool {
            self.can_parse_any()
        }

        pub fn can_parse_tag(&self, tag: &str) -> bool {
            self.can_parse_any_tag() && !self.tags.contains(tag)
        }

        pub fn can_parse_any(&self) -> bool {
            self.state != Limitation::Single
        }

        pub fn can_parse_element(&self, inverted: bool) -> bool {
            if inverted {
                self.can_parse_negative_element()
            } else {
                self.can_parse_positive_element()
            }
        }

        pub fn mark_parsed_positive_element(&mut self) {
            self.state = Limitation::Single;
        }

        pub fn mark_parsed_negative_element(&mut self) {
            self.state = Limitation::Multiple;
        }

        pub fn mark_parsed_tag(&mut self, tag: String) {
            self.state = Limitation::Multiple;
            self.tags.insert(tag);
        }

        pub fn mark_parsed_element(&mut self, inverted: bool) {
            if inverted {
                self.mark_parsed_negative_element();
            } else {
                self.mark_parsed_positive_element();
            }
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub struct SetOnceOptionState {
        has_value: bool,
    }

    impl SetOnceOptionState {
        pub fn can_parse(&self) -> bool {
            !self.has_value
        }

        pub fn mark_parsed(&mut self) {
            self.has_value = true;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntitySelection {
    pub(super) selector: Selector,
}

impl From<EntitySelection> for Selector {
    fn from(value: EntitySelection) -> Self {
        value.selector
    }
}

pub(super) fn score_selector(
    reader: &mut Reader<'_>,
    multiple: bool,
    allowed: bool,
) -> Result<EntitySelection> {
    if !allowed {
        return Err(reader.error("argument.entity.selector.not_allowed", vec![]));
    }
    let start = reader.offset();
    reader.expect('@')?;
    let kind_start = reader.offset();
    let kind = reader
        .read()
        .ok_or_else(|| reader.error("argument.entity.selector.missing", vec![]))?;
    if !matches!(kind, 'p' | 'a' | 'r' | 's' | 'e' | 'n') {
        reader.reset(kind_start);
        return Err(reader.error("argument.entity.selector.unknown", vec![format!("@{kind}")]));
    }
    if reader.eat('[') {
        read_options(reader)?;
    }
    let raw = &reader.input()[start..reader.offset()];
    let selector = Selector::read_entities(&mut &raw[..], true)
        .map_err(|_| reader.error("argument.entity.options.unterminated", vec![]))?;
    if !multiple && Selector::read_entities(&mut &raw[..], false).is_err() {
        return Err(reader.error("argument.entity.toomany", vec![]));
    }
    Ok(EntitySelection { selector })
}

fn read_options(reader: &mut Reader<'_>) -> Result<()> {
    let mut closing = vec![']'];
    let mut quote = None;
    while let Some(ch) = reader.read() {
        if let Some(delimiter) = quote {
            if ch == '\\' {
                reader.read();
            } else if ch == delimiter {
                quote = None;
            }
        } else {
            match ch {
                '\'' | '"' => quote = Some(ch),
                '[' => closing.push(']'),
                '{' => closing.push('}'),
                ']' | '}' if closing.pop() != Some(ch) => break,
                ']' if closing.is_empty() => return Ok(()),
                _ => {}
            }
        }
    }
    Err(reader.error("argument.entity.options.unterminated", vec![]))
}

pub struct WaypointArgument;

impl WaypointArgument {
    pub fn resolve<T>(resolve_one: impl FnOnce() -> Result<Option<T>>) -> Result<T> {
        resolve_one()?.ok_or_else(|| SyntaxError::plain("argument.waypoint.invalid", vec![]))
    }
}
