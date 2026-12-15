//! CraftChatMessage's legacy literal component adapter.
use super::{JsonHelper, JsonObject, JsonValue, ParseError};
use std::fmt::Write;

const COLORS: [(&str, u32); 16] = [
    ("black", 0x000000),
    ("dark_blue", 0x0000AA),
    ("dark_green", 0x00AA00),
    ("dark_aqua", 0x00AAAA),
    ("dark_red", 0xAA0000),
    ("dark_purple", 0xAA00AA),
    ("gold", 0xFFAA00),
    ("gray", 0xAAAAAA),
    ("dark_gray", 0x555555),
    ("blue", 0x5555FF),
    ("green", 0x55FF55),
    ("aqua", 0x55FFFF),
    ("red", 0xFF5555),
    ("light_purple", 0xFF55FF),
    ("yellow", 0xFFFF55),
    ("white", 0xFFFFFF),
];

fn color_code(index: usize) -> char {
    char::from_digit(index as u32, 16).expect("color index is hexadecimal")
}

fn color_name(color: Color) -> String {
    match color {
        Color::Legacy(code) => code
            .to_digit(16)
            .map(|index| COLORS[index as usize].0.to_owned())
            .unwrap_or_default(),
        Color::Rgb(value) => format!("#{value:06X}"),
    }
}

fn parse_color(name: &str) -> Option<Color> {
    if let Some(hex) = name.strip_prefix('#') {
        return (hex.len() == 6)
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten()
            .map(Color::Rgb);
    }
    COLORS
        .iter()
        .position(|(value, _)| *value == name)
        .map(|index| Color::Legacy(color_code(index)))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Color {
    Legacy(char),
    Rgb(u32),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Style {
    pub color: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strikethrough: Option<bool>,
    pub obfuscated: Option<bool>,
}

impl Style {
    const RESET: Self = Self {
        color: None,
        bold: Some(false),
        italic: Some(false),
        underline: Some(false),
        strikethrough: Some(false),
        obfuscated: Some(false),
    };
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub open_url: Option<String>,
}

pub type Component = Vec<Span>;

pub struct CraftChatMessage;

fn format_code(input: &str) -> Option<(char, usize)> {
    let code = input
        .strip_prefix('§')?
        .chars()
        .next()?
        .to_ascii_lowercase();
    "0123456789abcdefklmnorx"
        .contains(code)
        .then_some((code, '§'.len_utf8() + 1))
}

fn url_len(input: &str, keep_newlines: bool) -> Option<usize> {
    let scheme = if input
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        8
    } else if input
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
    {
        7
    } else {
        0
    };
    let host = &input[scheme..];
    let hostname_end = host
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b"-_.".contains(b))
        .count();
    let valid_hostname = host[..hostname_end].bytes().enumerate().any(|(i, b)| {
        b == b'.'
            && i >= 2
            && host.as_bytes()[i + 1..]
                .iter()
                .take_while(|b| b.is_ascii_alphabetic())
                .count()
                >= 2
    });
    if !valid_hostname {
        return None;
    }
    let end = input
        .find(|ch| ch == ' ' || ch == '§' || (!keep_newlines && ch == '\n'))
        .unwrap_or(input.len());
    let url = &input[..end];
    if keep_newlines && url.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some(if url.ends_with(['.', '?', '!', ',', ';', ':']) {
        end - 1
    } else {
        end
    })
}

fn push(line: &mut Component, text: &str, style: Style, open_url: Option<String>) {
    line.push(Span {
        text: text.into(),
        style,
        open_url,
    });
}

impl CraftChatMessage {
    pub fn from_string(input: Option<&str>, keep_newlines: bool, plain: bool) -> Vec<Component> {
        let mut lines = vec![Vec::new()];
        let Some(input) = input else {
            return lines;
        };
        let mut line = &mut lines[0];
        let mut style = Style::default();
        let mut needs_add = false;
        let mut has_reset = false;
        let mut new_line = false;
        let mut hex = None::<String>;
        let mut start = 0;
        let mut index = 0;
        while index < input.len() {
            let tail = &input[index..];
            let Some(ch) = tail.chars().next() else { break };
            let format = format_code(tail);
            let newline = ch == '\n' && !keep_newlines;
            let url = if format.is_none() && !newline {
                url_len(tail, keep_newlines)
            } else {
                None
            };
            if format.is_none() && !newline && url.is_none() {
                index += ch.len_utf8();
                continue;
            }
            if start < index || (newline && needs_add) {
                if new_line {
                    lines.push(Vec::new());
                    line = lines.last_mut().expect("line was inserted");
                    new_line = false;
                }
                push(line, &input[start..index], style, None);
                needs_add = false;
            }
            if let Some((code, len)) = format {
                if code == 'x' {
                    hex = Some(String::new());
                } else if let Some(pending) = &mut hex {
                    pending.push(code);
                    if pending.len() == 6 {
                        style = Style {
                            color: u32::from_str_radix(pending, 16).ok().map(Color::Rgb),
                            ..Style::RESET
                        };
                        hex = None;
                    }
                } else {
                    match code {
                        'k' => style.obfuscated = Some(true),
                        'l' => style.bold = Some(true),
                        'm' => style.strikethrough = Some(true),
                        'n' => style.underline = Some(true),
                        'o' => style.italic = Some(true),
                        _ => {
                            let previous = style;
                            style = if has_reset {
                                Style {
                                    italic: Some(false),
                                    ..Style::default()
                                }
                            } else {
                                Style::RESET
                            };
                            has_reset = true;
                            style.color = (code != 'r').then_some(Color::Legacy(code));
                            for (old, new) in [
                                (previous.bold, &mut style.bold),
                                (previous.obfuscated, &mut style.obfuscated),
                                (previous.underline, &mut style.underline),
                                (previous.strikethrough, &mut style.strikethrough),
                            ] {
                                if old == Some(true) {
                                    *new = Some(false);
                                }
                            }
                        }
                    }
                }
                needs_add = true;
                index += len;
            } else if let Some(len) = url {
                let text = &tail[..len];
                let link = if plain
                    || text
                        .chars()
                        .any(|ch| ch.is_control() || "<>\"{}|\\^`".contains(ch))
                {
                    None
                } else if text.starts_with("http://") || text.starts_with("https://") {
                    Some(text.into())
                } else {
                    Some(format!("http://{text}"))
                };
                if new_line {
                    lines.push(Vec::new());
                    line = lines.last_mut().expect("line was inserted");
                    new_line = false;
                }
                push(line, text, style, link);
                index += len;
            } else {
                new_line = true;
                index += 1;
            }
            start = index;
        }
        if start < input.len() || needs_add {
            if new_line {
                lines.push(Vec::new());
                line = lines.last_mut().expect("line was inserted");
            }
            push(line, &input[start..], style, None);
        }
        lines
    }

    pub fn from_component(component: &[Span]) -> String {
        let mut output = String::new();
        let mut had_format = false;
        for span in component {
            let style = span.style;
            match style.color {
                Some(Color::Legacy(code)) => {
                    let _ = write!(output, "§{code}");
                    had_format = true;
                }
                Some(Color::Rgb(rgb)) => {
                    if let Some(index) = COLORS.iter().position(|(_, color)| *color == rgb) {
                        let _ = write!(output, "§{}", color_code(index));
                    } else {
                        output.push_str("§x");
                        for shift in [20, 16, 12, 8, 4, 0] {
                            let _ = write!(output, "§{:X}", (rgb >> shift) & 15);
                        }
                    }
                    had_format = true;
                }
                None if had_format && !span.text.is_empty() => {
                    output.push_str("§r");
                    had_format = false;
                }
                None => {}
            }
            for (enabled, code) in [
                (style.bold, 'l'),
                (style.italic, 'o'),
                (style.underline, 'n'),
                (style.strikethrough, 'm'),
                (style.obfuscated, 'k'),
            ] {
                if enabled == Some(true) {
                    let _ = write!(output, "§{code}");
                    had_format = true;
                }
            }
            output.push_str(&span.text);
        }
        output
    }

    pub fn to_json(component: &[Span]) -> String {
        let spans = component
            .iter()
            .map(|span| {
                let mut node =
                    JsonObject::from([("text".into(), JsonValue::String(span.text.clone()))]);
                if let Some(color) = span.style.color {
                    node.insert("color".into(), JsonValue::String(color_name(color)));
                }
                for (key, value) in [
                    ("bold", span.style.bold),
                    ("italic", span.style.italic),
                    ("underlined", span.style.underline),
                    ("strikethrough", span.style.strikethrough),
                    ("obfuscated", span.style.obfuscated),
                ] {
                    if let Some(value) = value {
                        node.insert(key.into(), JsonValue::Bool(value));
                    }
                }
                if let Some(url) = &span.open_url {
                    node.insert(
                        "click_event".into(),
                        JsonValue::Object(JsonObject::from([
                            ("action".into(), JsonValue::String("open_url".into())),
                            ("url".into(), JsonValue::String(url.clone())),
                        ])),
                    );
                }
                JsonValue::Object(node)
            })
            .collect();
        let root = JsonValue::Object(JsonObject::from([
            ("text".into(), JsonValue::String(String::new())),
            ("extra".into(), JsonValue::Array(spans)),
        ]));
        JsonHelper::serialize(&root)
    }

    pub fn from_json(message: &str) -> Result<Option<Component>, ParseError> {
        if message.trim().is_empty() {
            return Ok(None);
        }
        let value = JsonHelper::parse(message)?;
        if value == JsonValue::Null {
            return Ok(None);
        }
        let mut component = Vec::new();
        flatten_json(value, Style::default(), None, &mut component)?;
        Ok(Some(component))
    }

    pub fn from_json_or_string(
        message: Option<&str>,
        nullable: bool,
        keep_newlines: bool,
    ) -> Option<Component> {
        let message = message.unwrap_or_default();
        if nullable && message.is_empty() {
            return None;
        }
        Self::from_json(message).ok().flatten().or_else(|| {
            Self::from_string(Some(message), keep_newlines, false)
                .into_iter()
                .next()
        })
    }

    pub fn translate_alternate(input: &str, alternate: char) -> String {
        let mut output = String::new();
        let mut chars = input.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == alternate
                && let Some(&code) = chars.peek()
            {
                let code = code.to_ascii_lowercase();
                if "0123456789abcdefklmnorx".contains(code) {
                    output.push('§');
                    output.push(code);
                    chars.next();
                    continue;
                }
            }
            output.push(ch);
        }
        output
    }
}

fn flatten_json(
    value: JsonValue,
    mut style: Style,
    mut url: Option<String>,
    output: &mut Component,
) -> Result<(), ParseError> {
    match value {
        JsonValue::String(text) | JsonValue::Number(text) => push(output, &text, style, url),
        JsonValue::Bool(value) => push(output, &value.to_string(), style, url),
        JsonValue::Object(mut object) => {
            for (key, target) in [
                ("bold", &mut style.bold),
                ("italic", &mut style.italic),
                ("underlined", &mut style.underline),
                ("strikethrough", &mut style.strikethrough),
                ("obfuscated", &mut style.obfuscated),
            ] {
                if let Some(JsonValue::Bool(value)) = object.get(key) {
                    *target = Some(*value);
                }
            }
            if let Some(JsonValue::String(color)) = object.get("color") {
                style.color = Some(parse_color(color).ok_or(ParseError { offset: 0 })?);
            }
            if let Some(click) = JsonHelper::object(&object, "click_event")
                && JsonHelper::string(click, "action").as_deref() == Some("open_url")
            {
                url = JsonHelper::string(click, "url");
            }
            let text = JsonHelper::string(&object, "text").ok_or(ParseError { offset: 0 })?;
            if !text.is_empty()
                || !object.contains_key("extra")
                || style != Style::default()
                || url.is_some()
            {
                push(output, &text, style, url.clone());
            }
            if let Some(JsonValue::Array(children)) = object.remove("extra") {
                for child in children {
                    flatten_json(child, style, url.clone(), output)?;
                }
            }
        }
        JsonValue::Array(children) if !children.is_empty() => {
            let mut children = children.into_iter();
            if let Some(base) = children.next() {
                flatten_json(base, style, url.clone(), output)?;
            }
            for child in children {
                flatten_json(child, style, url.clone(), output)?;
            }
        }
        _ => return Err(ParseError { offset: 0 }),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors_hex_reset_and_links() {
        let lines = CraftChatMessage::from_string(
            Some("§a§lGreen §x§1§2§3§a§b§cHex example.org!\n§rDone"),
            false,
            false,
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0][0].style.bold, Some(true));
        assert_eq!(lines[0][1].style.color, Some(Color::Rgb(0x123ABC)));
        assert_eq!(lines[0][1].style.bold, Some(false));
        assert_eq!(lines[0][2].open_url.as_deref(), Some("http://example.org"));
        assert_eq!(lines[0][3].text, "!");
        assert_eq!(lines[1][0].style.color, None);
        assert_eq!(
            CraftChatMessage::from_component(&lines[0][1..2]),
            "§x§1§2§3§A§B§CHex "
        );
    }

    #[test]
    fn serializes_palette_rgb_as_named_color_and_preserves_literal_components() {
        let mut lines =
            CraftChatMessage::from_string(Some("§x§f§f§5§5§5§5Red site.org"), false, false);
        let spans = lines.remove(0);
        assert_eq!(CraftChatMessage::from_component(&spans), "§cRed §csite.org");
        assert_eq!(
            CraftChatMessage::from_json(&CraftChatMessage::to_json(&spans)),
            Ok(Some(spans))
        );
    }

    #[test]
    fn incomplete_unknown_and_plain_codes() {
        let lines = CraftChatMessage::from_string(Some("§x§1猫§z§ site.org\nend"), true, true);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].iter().all(|span| span.open_url.is_none()));
        assert_eq!(
            lines[0]
                .iter()
                .map(|span| span.text.as_str())
                .collect::<String>(),
            "猫§z§ site.org\nend"
        );
    }
}
