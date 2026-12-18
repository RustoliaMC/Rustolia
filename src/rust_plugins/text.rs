// SPDX-License-Identifier: GPL-3.0-only
use super::{Error, abi::text as abi, invalid};
use crate::{
    chat::{ComponentSerialization, TextColor},
    nbt::Tag,
};
use abi::{ClickEvent, Content, Decorations, HoverEvent, Span, TextComponent};
use serde_json::{Map, Value, json};
use std::fmt::Write as _;

const DECORATIONS: [(&str, Decorations); 5] = [
    ("bold", Decorations::BOLD),
    ("italic", Decorations::ITALIC),
    ("underlined", Decorations::UNDERLINED),
    ("strikethrough", Decorations::STRIKETHROUGH),
    ("obfuscated", Decorations::OBFUSCATED),
];

fn set_decoration(style: &mut Style, flag: Decorations, enabled: bool) {
    if enabled {
        style.decorations |= flag;
        style.unset &= !flag;
    } else {
        style.decorations &= !flag;
        style.unset |= flag;
    }
}

pub(super) fn to_plain(spans: &[Span]) -> String {
    let mut output = String::new();
    for span in spans {
        match &span.value {
            Content::Plain(text) => output.push_str(text),
            Content::Translatable((key, args)) if args.is_empty() => output.push_str(key),
            Content::Translatable((_, args)) => output.push_str(&args.join(" ")),
        }
    }
    output
}

fn click_fields(event: &ClickEvent) -> (&'static str, &'static str, &str) {
    match event {
        ClickEvent::OpenUrl(url) => ("open_url", "url", url),
        ClickEvent::RunCommand(command) => ("run_command", "command", command),
        ClickEvent::SuggestCommand(command) => ("suggest_command", "command", command),
        ClickEvent::Copy(value) => ("copy_to_clipboard", "value", value),
    }
}

fn click_event(action: &str, value: String) -> Option<ClickEvent> {
    Some(match action {
        "open_url" => ClickEvent::OpenUrl(value),
        "run_command" => ClickEvent::RunCommand(value),
        "suggest_command" => ClickEvent::SuggestCommand(value),
        "copy_to_clipboard" => ClickEvent::Copy(value),
        _ => return None,
    })
}

fn hover_fields(event: &HoverEvent) -> (&'static str, &str) {
    match event {
        HoverEvent::ShowText(text) => ("show_text", text),
        HoverEvent::ShowItem(item) => ("show_item", item),
        HoverEvent::ShowEntity(entity) => ("show_entity", entity),
    }
}

fn span_json(span: &Span) -> Value {
    let mut fields = Map::new();
    match &span.value {
        Content::Plain(text) => {
            if span.color.is_none()
                && span.style == Decorations::empty()
                && span.unset == Decorations::empty()
                && span.click.is_none()
                && span.hover.is_none()
            {
                return json!(text);
            }
            fields.insert("text".into(), json!(text));
        }
        Content::Translatable((key, args)) => {
            fields.insert("translate".into(), json!(key));
            if !args.is_empty() {
                fields.insert("with".into(), json!(args));
            }
        }
    }
    if let Some(color) = &span.color {
        fields.insert("color".into(), json!(color));
    }
    for (name, flag) in DECORATIONS {
        if span.style.contains(flag) {
            fields.insert(name.into(), Value::Bool(true));
        } else if span.unset.contains(flag) {
            fields.insert(name.into(), Value::Bool(false));
        }
    }
    if let Some(click) = &span.click {
        let (action, key, value) = click_fields(click);
        fields.insert(
            "click_event".into(),
            json!({"action": action, (key): value}),
        );
    }
    if let Some(hover) = &span.hover {
        let (action, value) = hover_fields(hover);
        let mut event = match action {
            "show_item" | "show_entity" => serde_json::from_str::<Map<String, Value>>(value)
                .ok()
                .filter(|event| {
                    event.contains_key("id")
                        && !event.contains_key("action")
                        && serde_json::to_string(event).is_ok_and(|encoded| encoded == value)
                }),
            _ => None,
        }
        .unwrap_or_else(|| Map::from_iter([("value".into(), json!(value))]));
        event.insert("action".into(), json!(action));
        fields.insert("hover_event".into(), Value::Object(event));
    }
    Value::Object(fields)
}

fn component_json(spans: &[Span]) -> Value {
    match spans {
        [] => json!(""),
        [span] => span_json(span),
        // Siblings inherit from this neutral parent, so styles on one span
        // never leak to the next span.
        _ => json!({"text": "", "extra": spans.iter().map(span_json).collect::<Vec<_>>()}),
    }
}

pub(super) fn to_json(spans: &[Span]) -> String {
    component_json(spans).to_string()
}

pub(super) fn to_nbt(spans: &[Span]) -> Tag {
    json_tag(component_json(spans))
}

fn json_tag(value: Value) -> Tag {
    match value {
        Value::String(value) => Tag::String(value.into()),
        Value::Bool(value) => Tag::Byte(i8::from(value)),
        Value::Array(values) => Tag::List(values.into_iter().map(json_tag).collect()),
        Value::Object(mut values) => {
            if let Some(action @ ("show_item" | "show_entity")) = values
                .get("action")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .as_deref()
            {
                if let Some(Value::String(payload)) = values.get("value") {
                    if let Ok(mut fields) = serde_json::from_str::<Map<String, Value>>(payload) {
                        fields.insert("action".into(), json!(action));
                        values = fields;
                    } else if action == "show_item" {
                        values.insert("id".into(), json!(payload));
                        values.remove("value");
                    }
                }
                // The game codec converts structured tooltip fields such as
                // entity UUIDs and nested item component data.
                let component = json!({"text": "", "hover_event": values.clone()});
                if let Ok(component) = ComponentSerialization::from_json(&component)
                    && let Ok(Tag::Compound(mut fields)) =
                        ComponentSerialization::to_nbt(&component)
                    && let Some(hover) = fields.remove("hover_event")
                {
                    return hover;
                }
            }
            json_tag_object(values)
        }
        Value::Number(number) => number
            .as_i64()
            .map(|value| i32::try_from(value).map_or(Tag::Long(value), Tag::Int))
            .unwrap_or_else(|| Tag::Double(number.as_f64().unwrap_or_default().to_bits())),
        Value::Null => Tag::End,
    }
}

fn json_tag_object(values: Map<String, Value>) -> Tag {
    Tag::Compound(
        values
            .into_iter()
            .filter(|(_, value)| !value.is_null())
            .map(|(key, value)| (key, json_tag(value)))
            .collect(),
    )
}

#[derive(Clone, Default)]
struct Style {
    color: Option<String>,
    decorations: Decorations,
    unset: Decorations,
    click: Option<ClickEvent>,
    hover: Option<HoverEvent>,
}

impl Style {
    fn span(&self, value: Content) -> Span {
        Span {
            value,
            color: self.color.clone(),
            style: self.decorations,
            unset: self.unset,
            click: self.click.clone(),
            hover: self.hover.clone(),
        }
    }
}

pub(super) fn from_json(input: &str) -> Result<TextComponent, Error> {
    let value = serde_json::from_str(input).map_err(|_| invalid("invalid text component JSON"))?;
    let mut spans = Vec::new();
    read_component(&value, &Style::default(), &mut spans)?;
    Ok(spans)
}

pub(super) fn from_nbt(tag: &Tag) -> Option<TextComponent> {
    let component = ComponentSerialization::from_nbt(tag).ok()?;
    let value = ComponentSerialization::to_json(&component).ok()?;
    let mut spans = Vec::new();
    read_component(&value, &Style::default(), &mut spans).ok()?;
    Some(spans)
}

fn read_component(
    value: &Value,
    parent: &Style,
    spans: &mut TextComponent,
) -> Result<Style, Error> {
    let malformed = || invalid("invalid JSON text component");
    let fields = match value {
        Value::String(text) => {
            spans.push(parent.span(Content::Plain(text.clone())));
            return Ok(parent.clone());
        }
        Value::Array(children) => {
            let (first, rest) = children.split_first().ok_or_else(malformed)?;
            let style = read_component(first, parent, spans)?;
            for child in rest {
                read_component(child, &style, spans)?;
            }
            return Ok(style);
        }
        Value::Object(fields) => fields,
        _ => return Err(malformed()),
    };

    let mut style = parent.clone();
    if let Some(color) = fields.get("color") {
        style.color = Some(color.as_str().ok_or_else(malformed)?.to_owned());
    }
    for (name, flag) in DECORATIONS {
        if let Some(value) = fields.get(name) {
            set_decoration(&mut style, flag, value.as_bool().ok_or_else(malformed)?);
        }
    }
    if let Some(click) = fields
        .get("click_event")
        .or_else(|| fields.get("clickEvent"))
    {
        let action = click["action"].as_str().ok_or_else(malformed)?;
        let key = match action {
            "open_url" => "url",
            "run_command" | "suggest_command" => "command",
            _ => "value",
        };
        let value = click
            .get(key)
            .or_else(|| click.get("value"))
            .and_then(Value::as_str)
            .ok_or_else(malformed)?;
        style.click = Some(click_event(action, value.into()).ok_or_else(malformed)?);
    }
    if let Some(hover) = fields
        .get("hover_event")
        .or_else(|| fields.get("hoverEvent"))
    {
        style.hover = Some(read_hover(hover)?);
    }

    if let Some(key) = fields.get("translate") {
        let key = key.as_str().ok_or_else(malformed)?;
        let mut args = Vec::new();
        if let Some(with) = fields.get("with") {
            for value in with.as_array().ok_or_else(malformed)? {
                args.push(component_argument(value)?);
            }
        }
        spans.push(style.span(Content::Translatable((key.into(), args))));
    } else {
        let text = fields
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(malformed)?;
        // The empty text on a parent with children is a style carrier.
        if !text.is_empty() || !fields.contains_key("extra") {
            spans.push(style.span(Content::Plain(text.into())));
        }
    }

    if let Some(extra) = fields.get("extra") {
        for child in extra.as_array().ok_or_else(malformed)? {
            read_component(child, &style, spans)?;
        }
    }
    Ok(style)
}

fn component_argument(value: &Value) -> Result<String, Error> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(_) | Value::Bool(_) => Ok(value.to_string()),
        _ => {
            let mut spans = Vec::new();
            read_component(value, &Style::default(), &mut spans)?;
            Ok(to_plain(&spans))
        }
    }
}

fn read_hover(hover: &Value) -> Result<HoverEvent, Error> {
    let malformed = || invalid("invalid JSON hover event");
    let action = hover["action"].as_str().ok_or_else(malformed)?;
    let value = hover.get("value").or_else(|| hover.get("contents"));
    Ok(match action {
        "show_text" => HoverEvent::ShowText(component_argument(value.ok_or_else(malformed)?)?),
        "show_item" | "show_entity" => {
            let payload = match value {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Object(fields)) => Value::Object(fields.clone()).to_string(),
                None => {
                    let mut fields = hover.as_object().ok_or_else(malformed)?.clone();
                    fields.remove("action");
                    Value::Object(fields).to_string()
                }
                _ => return Err(malformed()),
            };
            if action == "show_item" {
                HoverEvent::ShowItem(payload)
            } else {
                HoverEvent::ShowEntity(payload)
            }
        }
        _ => return Err(malformed()),
    })
}

fn decoration(name: &str) -> Option<(&'static str, Decorations)> {
    let name = match name {
        "b" => "bold",
        "i" | "em" => "italic",
        "u" => "underlined",
        "st" => "strikethrough",
        "obf" => "obfuscated",
        name => name,
    };
    DECORATIONS.into_iter().find(|(key, _)| *key == name)
}

fn color(name: &str) -> Option<String> {
    let name = match name {
        "grey" => "gray",
        "dark_grey" => "dark_gray",
        name => name,
    };
    (TextColor::named(name).is_some()
        || name
            .strip_prefix('#')
            .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())))
    .then(|| name.to_owned())
}

fn color_tag(name: &str) -> bool {
    matches!(name, "color" | "colour" | "c")
}

#[derive(PartialEq, Eq)]
enum Scope {
    Color { name: String, explicit: bool },
    Decoration(&'static str),
    Click,
    Hover,
}

fn read_tag(input: &str) -> Option<(usize, Vec<String>)> {
    let mut fields = Vec::new();
    let mut value = String::new();
    let mut quote = None;
    let mut chars = input.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        match (quote, ch) {
            (Some(delimiter), '\\')
                if chars
                    .peek()
                    .is_some_and(|&(_, next)| next == delimiter || next == '\\') =>
            {
                value.push(chars.next()?.1);
            }
            (Some(delimiter), ch) if delimiter == ch => quote = None,
            (None, '\'' | '"') if value.is_empty() => quote = Some(ch),
            (None, ':') => fields.push(std::mem::take(&mut value)),
            (None, '>') => {
                fields.push(value);
                return Some((index, fields));
            }
            (None, '<') => return None,
            _ => value.push(ch),
        }
    }
    None
}

fn closing_scope(name: &str) -> Option<Scope> {
    let name = name.strip_prefix('!').unwrap_or(name);
    if let Some((key, _)) = decoration(name) {
        return Some(Scope::Decoration(key));
    }
    match name {
        "click" => Some(Scope::Click),
        "hover" => Some(Scope::Hover),
        name if color_tag(name) => Some(Scope::Color {
            name: String::new(),
            explicit: true,
        }),
        name => color(name).map(|color| Scope::Color {
            name: color.to_ascii_lowercase(),
            explicit: false,
        }),
    }
}

fn open_scope(name: &str, args: &[String], parent: &Style) -> Option<(Scope, Style)> {
    let mut style = parent.clone();
    if let Some((key, flag)) = decoration(name.strip_prefix('!').unwrap_or(name)) {
        let enabled = match args {
            [] => !name.starts_with('!'),
            [value] if value.eq_ignore_ascii_case("true") => !name.starts_with('!'),
            [value] if value.eq_ignore_ascii_case("false") => false,
            _ => return None,
        };
        set_decoration(&mut style, flag, enabled);
        return Some((Scope::Decoration(key), style));
    }
    let scope = match (name, args) {
        ("click", [action, value @ ..]) if !value.is_empty() => {
            style.click = Some(click_event(&action.to_ascii_lowercase(), value.join(":"))?);
            Scope::Click
        }
        ("hover", [action, value @ ..]) if !value.is_empty() => {
            let value = value.join(":");
            style.hover = Some(match action.to_ascii_lowercase().as_str() {
                "show_text" => HoverEvent::ShowText(value),
                "show_item" => HoverEvent::ShowItem(value),
                "show_entity" => HoverEvent::ShowEntity(value),
                _ => return None,
            });
            Scope::Hover
        }
        (name, [value]) if color_tag(name) => {
            let parsed = color(value).or_else(|| color(&value.to_ascii_lowercase()))?;
            style.color = Some(parsed.to_owned());
            Scope::Color {
                name: parsed.to_ascii_lowercase(),
                explicit: true,
            }
        }
        (name, []) => {
            let parsed = color(name)?;
            style.color = Some(parsed.to_owned());
            Scope::Color {
                name: parsed,
                explicit: false,
            }
        }
        _ => return None,
    };
    Some((scope, style))
}

fn flush(spans: &mut TextComponent, plain: &mut String, style: &Style) {
    if !plain.is_empty() {
        spans.push(style.span(Content::Plain(std::mem::take(plain))));
    }
}

pub(super) fn from_mini_message(input: &str) -> Result<TextComponent, Error> {
    let mut spans = Vec::new();
    let mut scopes = Vec::<(Scope, Style)>::new();
    let root = Style::default();
    let mut plain = String::new();
    let mut rest = input;
    while let Some(ch) = rest.chars().next() {
        rest = &rest[ch.len_utf8()..];
        if ch == '\\' && rest.starts_with(['<', '\\']) {
            plain.push(char::from(rest.as_bytes()[0]));
            rest = &rest[1..];
            continue;
        }
        if ch != '<' {
            plain.push(ch);
            continue;
        }
        let Some((end, fields)) = read_tag(rest) else {
            plain.push('<');
            continue;
        };
        let (name, args) = fields.split_first().expect("tag name");
        let name = name.to_ascii_lowercase();
        let active = scopes.last().map_or(&root, |(_, style)| style);
        if name == "reset" && args.is_empty() {
            flush(&mut spans, &mut plain, active);
            scopes.clear();
        } else if let Some(index) = name
            .strip_prefix('/')
            .filter(|_| args.is_empty())
            .and_then(closing_scope)
            .and_then(|closing| {
                scopes
                    .iter()
                    .rposition(|(scope, _)| match (scope, &closing) {
                        (
                            Scope::Color { name, explicit },
                            Scope::Color {
                                name: closing_name,
                                explicit: closing_explicit,
                            },
                        ) => {
                            if *closing_explicit {
                                *explicit
                            } else {
                                name == closing_name
                            }
                        }
                        _ => *scope == closing,
                    })
            })
        {
            flush(&mut spans, &mut plain, active);
            scopes.truncate(index);
        } else if let Some((scope, style)) = open_scope(&name, args, active) {
            flush(&mut spans, &mut plain, active);
            scopes.push((scope, style));
        } else if let ("lang" | "translate" | "tr", [key, args @ ..]) = (name.as_str(), args) {
            flush(&mut spans, &mut plain, active);
            spans.push(active.span(Content::Translatable((key.clone(), args.to_vec()))));
        } else {
            plain.push('<');
            plain.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    flush(
        &mut spans,
        &mut plain,
        scopes.last().map_or(&root, |(_, style)| style),
    );
    Ok(spans)
}

fn mini_argument(output: &mut String, value: &str) {
    output.push('\'');
    for ch in value.chars() {
        if matches!(ch, '\'' | '\\') {
            output.push('\\');
        }
        output.push(ch);
    }
    output.push('\'');
}

pub(super) fn to_mini_message(spans: &[Span]) -> String {
    let mut output = String::new();
    for span in spans {
        let mut closing = Vec::new();
        if let Some(color) = &span.color {
            let _ = write!(output, "<color:{color}>");
            closing.push("color");
        }
        for (name, flag) in DECORATIONS {
            if span.style.contains(flag) {
                let _ = write!(output, "<{name}>");
                closing.push(name);
            } else if span.unset.contains(flag) {
                let _ = write!(output, "<!{name}>");
                closing.push(name);
            }
        }
        if let Some(click) = &span.click {
            let (action, _, value) = click_fields(click);
            let _ = write!(output, "<click:{action}:");
            mini_argument(&mut output, value);
            output.push('>');
            closing.push("click");
        }
        if let Some(hover) = &span.hover {
            let (action, value) = hover_fields(hover);
            let _ = write!(output, "<hover:{action}:");
            mini_argument(&mut output, value);
            output.push('>');
            closing.push("hover");
        }
        match &span.value {
            Content::Plain(text) => {
                for ch in text.chars() {
                    if matches!(ch, '<' | '\\') {
                        output.push('\\');
                    }
                    output.push(ch);
                }
            }
            Content::Translatable((key, args)) => {
                output.push_str("<lang:");
                mini_argument(&mut output, key);
                for arg in args {
                    output.push(':');
                    mini_argument(&mut output, arg);
                }
                output.push('>');
            }
        }
        for name in closing.into_iter().rev() {
            let _ = write!(output, "</{name}>");
        }
    }
    output
}
