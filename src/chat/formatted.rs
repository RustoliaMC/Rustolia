use super::{Component, LegacyFormat, Style, TextEnvironment};
use std::ops::ControlFlow;

#[derive(Clone, Debug)]
pub enum FormattedText<'a> {
    Empty,
    Text(&'a str, Style),
    Component(&'a Component),
    Composite(Vec<Self>),
}

impl<'a> FormattedText<'a> {
    pub fn of(text: &'a str) -> Self {
        Self::Text(text, Style::EMPTY)
    }

    pub fn styled(text: &'a str, style: Style) -> Self {
        Self::Text(text, style)
    }

    pub fn composite(parts: Vec<Self>) -> Self {
        Self::Composite(parts)
    }

    pub fn visit<B>(
        &self,
        env: &TextEnvironment<'_>,
        visitor: &mut dyn FnMut(&str) -> ControlFlow<B>,
    ) -> ControlFlow<B> {
        match self {
            Self::Empty => {}
            Self::Text(text, _) => visitor(text)?,
            Self::Component(component) => component.visit(env, visitor)?,
            Self::Composite(parts) => {
                for part in parts {
                    part.visit(env, visitor)?;
                }
            }
        }
        ControlFlow::Continue(())
    }

    pub fn visit_styled<B>(
        &self,
        env: &TextEnvironment<'_>,
        parent: &Style,
        visitor: &mut dyn FnMut(&Style, &str) -> ControlFlow<B>,
    ) -> ControlFlow<B> {
        match self {
            Self::Empty => {}
            Self::Text(text, style) => visitor(&style.apply_to(parent), text)?,
            Self::Component(component) => component.visit_styled(env, parent, visitor)?,
            Self::Composite(parts) => {
                for part in parts {
                    part.visit_styled(env, parent, visitor)?;
                }
            }
        }
        ControlFlow::Continue(())
    }

    pub fn get_string(&self) -> String {
        self.get_string_with(&TextEnvironment::default())
    }

    pub fn get_string_with(&self, env: &TextEnvironment<'_>) -> String {
        let mut text = String::new();
        let _ = self.visit(env, &mut |part| {
            text.push_str(part);
            ControlFlow::<()>::Continue(())
        });
        text
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledRun {
    pub text: String,
    pub style: Style,
}

pub struct SubStringSource<'a> {
    plain_text: String,
    styles: Vec<Style>,
    reverse_modifier: Box<dyn Fn(char) -> char + 'a>,
}

impl<'a> SubStringSource<'a> {
    pub fn create(text: &FormattedText<'_>, env: &TextEnvironment<'_>) -> Self {
        Self::with_shaper(text, env, |ch| ch, |s| s)
    }

    pub fn with_shaper(
        text: &FormattedText<'_>,
        env: &TextEnvironment<'_>,
        reverse_modifier: impl Fn(char) -> char + 'a,
        shape: impl FnOnce(String) -> String,
    ) -> Self {
        let mut plain_text = String::new();
        let mut styles = Vec::new();
        let _ = text.visit_styled(env, &Style::EMPTY, &mut |base, text| {
            let mut style = base.clone();
            let units: Vec<_> = text.encode_utf16().collect();
            let mut units = units.as_slice();
            while let Some((&next, rest)) = units.split_first() {
                units = rest;
                if next == 0xa7 {
                    let Some((&code, rest)) = units.split_first() else {
                        break;
                    };
                    units = rest;
                    if let Some(format) =
                        char::from_u32(code.into()).and_then(LegacyFormat::from_code)
                    {
                        style = if format == LegacyFormat::Reset {
                            base.clone()
                        } else {
                            style.apply_legacy_format(format)
                        };
                    }
                } else {
                    let ch =
                        char::decode_utf16(std::iter::once(next).chain(units.first().copied()))
                            .next()
                            .and_then(Result::ok)
                            .unwrap_or(char::REPLACEMENT_CHARACTER);
                    if ch.len_utf16() == 2 {
                        units = &units[1..];
                    }
                    plain_text.push(ch);
                    styles.extend(std::iter::repeat_n(style.clone(), ch.len_utf16()));
                }
            }
            ControlFlow::<()>::Continue(())
        });
        Self {
            plain_text: shape(plain_text),
            styles,
            reverse_modifier: Box::new(reverse_modifier),
        }
    }

    pub fn plain_text(&self) -> &str {
        &self.plain_text
    }

    /// Offsets count UTF-16 code units, as in Canvas.
    pub fn substring(&self, start: usize, length: usize, reverse: bool) -> Option<Vec<StyledRun>> {
        if length == 0 {
            return Some(Vec::new());
        }
        let end = start.checked_add(length)?;
        let styles = self.styles.get(start..end)?;
        let units: Vec<_> = self
            .plain_text
            .encode_utf16()
            .skip(start)
            .take(length)
            .collect();
        if units.len() != length {
            return None;
        }
        let mut runs = Vec::new();
        let mut offset = 0;
        while offset < length {
            let style = &styles[offset];
            let end = offset
                + styles[offset..]
                    .iter()
                    .take_while(|next| *next == style)
                    .count();
            let text = String::from_utf16_lossy(&units[offset..end]);
            runs.push(StyledRun {
                text: if reverse {
                    text.chars().rev().map(&self.reverse_modifier).collect()
                } else {
                    text
                },
                style: style.clone(),
            });
            offset = end;
        }
        if reverse {
            runs.reverse();
        }
        Some(runs)
    }
}
