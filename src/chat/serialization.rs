//! The same recursive codec serves JSON and the unnamed NBT roots in packets.

pub(super) mod value;
use value::{Fields, Node};

use super::contents::*;
use super::events::{ClickEvent, EntityTooltipInfo, HoverEvent, ItemTooltip};
use super::{Component, FontDescription, Style};
use crate::nbt::{self, Compound, Limits, Tag};
use serde_json::Value;
use std::{error::Error, fmt, io};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError(String);

impl CodecError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl Error for CodecError {}

type Result<T> = std::result::Result<T, CodecError>;

pub struct ComponentSerialization;

impl ComponentSerialization {
    pub fn from_json(json: &Value) -> Result<Component> {
        decode_component(&Node::from_json(json), 0)
    }

    pub fn to_json(component: &Component) -> Result<Value> {
        Ok(encode_component(component, 0)?.into_json())
    }

    pub fn from_nbt(tag: &Tag) -> Result<Component> {
        decode_component(&Node::from_nbt(tag), 0)
    }

    pub fn to_nbt(component: &Component) -> Result<Tag> {
        encode_component(component, 0)?.into_nbt()
    }

    pub fn from_json_restricted(json: &Value, max_flat_size: usize) -> Result<Component> {
        let component = Self::from_json(json)?;
        if Self::to_json(&component)
            .is_ok_and(|canonical| flat_json_size(&canonical) > max_flat_size)
        {
            return Err(CodecError::new("component exceeds its flat size limit"));
        }
        Ok(component)
    }

    /// Validate registry references against the active protocol snapshot.
    /// Item payload and inline dialog codecs are supplied by the caller.
    pub fn validate_registries(
        component: &Component,
        registry: &crate::registry::RegistrySnapshot,
    ) -> Result<()> {
        fn require(
            registry: &crate::registry::RegistrySnapshot,
            table: &str,
            id: &str,
        ) -> Result<()> {
            let id = identifier(id)?;
            if registry.entries(table).is_some() && registry.id(table, &id).is_none() {
                return Err(CodecError::new(format!("unknown {table} entry {id}")));
            }
            Ok(())
        }

        let mut remaining = vec![component];
        while let Some(component) = remaining.pop() {
            remaining.extend(&component.siblings);
            match &component.contents {
                ComponentContents::Translatable(value) => {
                    remaining.extend(value.args.iter().filter_map(|arg| match arg {
                        TranslationArg::Component(component) => Some(component),
                        _ => None,
                    }));
                }
                ComponentContents::Selector(value) => remaining.extend(value.separator.as_deref()),
                ComponentContents::Nbt(value) => remaining.extend(value.separator.as_deref()),
                ComponentContents::Object(value) => remaining.extend(value.fallback.as_deref()),
                _ => {}
            }
            match component.style.hover_event.as_deref() {
                Some(HoverEvent::ShowText(text)) => remaining.push(text),
                Some(HoverEvent::ShowEntity(entity)) => {
                    require(registry, "minecraft:entity_type", &entity.id)?;
                    remaining.extend(entity.name.as_ref());
                }
                Some(HoverEvent::ShowItem(item)) => {
                    require(registry, "minecraft:item", &item.id)?;
                    for (key, _) in item.components.iter() {
                        let key = key.to_string_lossy();
                        require(
                            registry,
                            "minecraft:data_component_type",
                            key.strip_prefix('!').unwrap_or(&key),
                        )?;
                    }
                }
                None => {}
            }
            if let Some(ClickEvent::ShowDialog(dialog)) = &component.style.click_event {
                match dialog {
                    Tag::String(id) => {
                        require(registry, "minecraft:dialog", &id.to_string_lossy())?
                    }
                    Tag::Compound(fields) => {
                        if let Some(Tag::String(id)) = fields.get("type") {
                            require(registry, "minecraft:dialog_type", &id.to_string_lossy())?;
                        }
                    }
                    _ => {
                        return Err(CodecError::new(
                            "expected a dialog identifier or definition",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn read_network(input: &mut &[u8], limits: Limits) -> io::Result<Component> {
        let (tag, count) = nbt::read_network_prefix(input, limits).map_err(io::Error::other)?;
        let component = Self::from_nbt(&tag).map_err(io::Error::other)?;
        *input = &input[count..];
        Ok(component)
    }

    pub fn write_network(component: &Component) -> io::Result<Vec<u8>> {
        let tag = Self::to_nbt(component).map_err(io::Error::other)?;
        nbt::write_network(&tag).map_err(io::Error::other)
    }

    pub fn read_optional_network(
        input: &mut &[u8],
        limits: Limits,
    ) -> io::Result<Option<Component>> {
        let (&present, rest) = input.split_first().ok_or(io::ErrorKind::UnexpectedEof)?;
        let mut rest = rest;
        let result = if present != 0 {
            Some(Self::read_network(&mut rest, limits)?)
        } else {
            None
        };
        *input = rest;
        Ok(result)
    }

    pub fn write_optional_network(component: Option<&Component>) -> io::Result<Vec<u8>> {
        let mut out = vec![u8::from(component.is_some())];
        if let Some(component) = component {
            out.extend(Self::write_network(component)?);
        }
        Ok(out)
    }
}

fn flat_json_size(json: &Value) -> usize {
    // Gson's writer also escapes these Unicode line separators.
    json.to_string()
        .chars()
        .map(|c| match c {
            '\u{2028}' | '\u{2029}' => 6,
            _ => c.len_utf16(),
        })
        .sum()
}

fn check_depth(depth: usize) -> Result<()> {
    if depth > nbt::MAX_DEPTH {
        return Err(CodecError::new("component nesting exceeds the codec limit"));
    }
    Ok(())
}

pub(super) fn decode_component(node: &Node, depth: usize) -> Result<Component> {
    check_depth(depth)?;
    if let Node::String(text) = node {
        return Ok(Component::create(ComponentContents::Plain(
            PlainTextContents::from_nbt(text),
        )));
    }
    if let Node::List(list) = node {
        let (first, rest) = list
            .split_first()
            .ok_or_else(|| CodecError::new("empty component list"))?;
        let mut component = decode_component(first, depth + 1)?;
        for next in rest {
            component.append(decode_component(next, depth + 1)?);
        }
        return Ok(component);
    }
    let fields = node.fields()?;
    let contents = fields.dispatch(
        "type",
        &[
            "text",
            "translatable",
            "keybind",
            "score",
            "selector",
            "nbt",
            "object",
        ],
        |kind| decode_contents(fields, kind, depth + 1),
    )?;
    let siblings = fields
        .optional("extra", |node| {
            let list = node.list()?;
            if list.is_empty() {
                return Err(CodecError::new("empty extra list"));
            }
            list.iter()
                .map(|child| decode_component(child, depth + 1))
                .collect()
        })?
        .unwrap_or_default();
    Ok(Component {
        contents,
        siblings,
        style: decode_style(fields, depth + 1)?,
    })
}

fn decode_contents(fields: &Fields, kind: &str, depth: usize) -> Result<ComponentContents> {
    Ok(match kind {
        "text" => {
            let Node::String(text) = fields.required("text")? else {
                return Err(CodecError::new("expected a string"));
            };
            ComponentContents::Plain(PlainTextContents::from_nbt(text))
        }
        "translatable" => ComponentContents::Translatable(TranslatableContents {
            key: fields.string("translate")?,
            fallback: fields.lenient("fallback", Node::string),
            args: fields
                .optional("with", |value| {
                    value
                        .collection()?
                        .iter()
                        .map(|arg| decode_arg(arg, depth))
                        .collect()
                })?
                .unwrap_or_default(),
        }),
        "keybind" => ComponentContents::Keybind(KeybindContents::new(fields.string("keybind")?)),
        "score" => {
            let score = fields.required("score")?.fields()?;
            ComponentContents::Score(ScoreContents {
                name: score.string("name")?,
                objective: score.string("objective")?,
            })
        }
        "selector" => ComponentContents::Selector(SelectorContents {
            selector: fields
                .required("selector")?
                .and_then_string(validate_selector)?,
            separator: fields
                .optional("separator", |v| decode_component(v, depth).map(Box::new))?,
        }),
        "nbt" => {
            let path = fields
                .required("nbt")?
                .and_then_string(super::resolution::validate_nbt_path)?;
            let interpret = fields.lenient("interpret", Node::boolean).unwrap_or(false);
            let plain = fields.lenient("plain", Node::boolean).unwrap_or(false);
            if interpret && plain {
                return Err(CodecError::new("interpret and plain cannot both be true"));
            }
            let source = fields.dispatch("source", &["entity", "block", "storage"], |kind| {
                Ok(match kind {
                    "entity" => DataSource::Entity(EntityDataSource(
                        fields.required(kind)?.and_then_string(validate_selector)?,
                    )),
                    "block" => DataSource::Block(BlockDataSource(
                        fields.required(kind)?.and_then_string(validate_block)?,
                    )),
                    "storage" => {
                        DataSource::Storage(StorageDataSource(fields.required(kind)?.identifier()?))
                    }
                    _ => return Err(CodecError::new("unknown NBT data source")),
                })
            })?;
            ComponentContents::Nbt(NbtContents {
                path,
                interpret,
                plain,
                source,
                separator: fields
                    .lenient("separator", |v| decode_component(v, depth).map(Box::new)),
            })
        }
        "object" => {
            let info = fields.dispatch("object", &["atlas", "player"], |kind| {
                Ok(match kind {
                    "atlas" => ObjectInfo::Atlas(AtlasSprite {
                        atlas: fields
                            .optional("atlas", Node::identifier)?
                            .unwrap_or_else(|| AtlasSprite::DEFAULT_ATLAS.into()),
                        sprite: fields.required("sprite")?.identifier()?,
                    }),
                    "player" => ObjectInfo::Player(PlayerSprite {
                        player: decode_profile(fields.required("player")?)?,
                        hat: fields.optional("hat", Node::boolean)?.unwrap_or(true),
                    }),
                    _ => return Err(CodecError::new("unknown object type")),
                })
            })?;
            ComponentContents::Object(ObjectContents {
                info,
                fallback: fields
                    .optional("fallback", |v| decode_component(v, depth).map(Box::new))?,
            })
        }
        _ => return Err(CodecError::new("unknown component type")),
    })
}

fn decode_arg(arg: &Node, depth: usize) -> Result<TranslationArg> {
    Ok(match arg {
        Node::String(value) => text_argument(value.clone()),
        Node::Bool(value) => TranslationArg::Boolean(*value),
        Node::Number(_) => TranslationArg::NbtNumber(arg.clone().into_nbt()?),
        Node::Atom(value) if matches!(value.id(), 1..=6) => {
            TranslationArg::NbtNumber(value.clone())
        }
        _ => {
            let component = decode_component(arg, depth)?;
            match &component.contents {
                ComponentContents::Plain(text) if component.try_collapse_to_string().is_some() => {
                    text_argument(text.as_nbt_string())
                }
                _ => TranslationArg::Component(component),
            }
        }
    })
}

fn text_argument(text: nbt::NbtString) -> TranslationArg {
    match String::from_utf16(text.as_utf16()) {
        Ok(text) => TranslationArg::String(text),
        Err(_) => TranslationArg::Utf16(text),
    }
}

pub(super) fn encode_component(component: &Component, depth: usize) -> Result<Node> {
    check_depth(depth)?;
    if let ComponentContents::Plain(text) = &component.contents
        && component.try_collapse_to_string().is_some()
    {
        return Ok(Node::String(text.as_nbt_string()));
    }
    let mut fields = Fields::default();
    match &component.contents {
        ComponentContents::Plain(text) => fields.put("text", Node::String(text.as_nbt_string())),
        ComponentContents::Translatable(text) => {
            fields.put("translate", Node::text(&text.key));
            if let Some(fallback) = &text.fallback {
                fields.put("fallback", Node::text(fallback));
            }
            if !text.args.is_empty() {
                let args = text
                    .args
                    .iter()
                    .map(|arg| match arg {
                        TranslationArg::String(text) => Ok(Node::text(text)),
                        TranslationArg::Utf16(text) => Ok(Node::String(text.clone())),
                        TranslationArg::Boolean(value) => Ok(Node::Bool(*value)),
                        TranslationArg::Number(value) => Ok(Node::Number(value.clone())),
                        TranslationArg::NbtNumber(value) if matches!(value.id(), 1..=6) => {
                            Ok(Node::Atom(value.clone()))
                        }
                        TranslationArg::NbtNumber(_) | TranslationArg::Null => {
                            Err(CodecError::new("invalid primitive translation argument"))
                        }
                        TranslationArg::Component(child) => encode_component(child, depth + 1),
                    })
                    .collect::<Result<_>>()?;
                fields.put("with", Node::List(args));
            }
        }
        ComponentContents::Keybind(key) => fields.put("keybind", Node::text(&key.name)),
        ComponentContents::Score(score) => {
            let mut inner = Fields::default();
            inner.put("name", Node::text(&score.name));
            inner.put("objective", Node::text(&score.objective));
            fields.put("score", Node::Map(inner));
        }
        ComponentContents::Selector(selector) => {
            fields.put("selector", Node::text(&selector.selector));
            put_component(
                &mut fields,
                "separator",
                selector.separator.as_deref(),
                depth,
            )?;
        }
        ComponentContents::Nbt(contents) => {
            if contents.interpret && contents.plain {
                return Err(CodecError::new("interpret and plain cannot both be true"));
            }
            fields.put("nbt", Node::text(&contents.path));
            if contents.interpret {
                fields.put("interpret", Node::Bool(true));
            }
            if contents.plain {
                fields.put("plain", Node::Bool(true));
            }
            put_component(
                &mut fields,
                "separator",
                contents.separator.as_deref(),
                depth,
            )?;
            let (key, value) = match &contents.source {
                DataSource::Entity(source) => ("entity", Node::text(&source.0)),
                DataSource::Block(source) => ("block", Node::text(&source.0)),
                DataSource::Storage(source) => ("storage", Node::text(identifier(&source.0)?)),
            };
            fields.put(key, value);
        }
        ComponentContents::Object(object) => {
            match &object.info {
                ObjectInfo::Atlas(sprite) => {
                    let atlas = identifier(&sprite.atlas)?;
                    if atlas != AtlasSprite::DEFAULT_ATLAS {
                        fields.put("atlas", Node::text(atlas));
                    }
                    fields.put("sprite", Node::text(identifier(&sprite.sprite)?));
                }
                ObjectInfo::Player(sprite) => {
                    fields.put(
                        "player",
                        Node::from_nbt(&Tag::Compound(sprite.player.clone())),
                    );
                    if !sprite.hat {
                        fields.put("hat", Node::Bool(false));
                    }
                }
            }
            put_component(&mut fields, "fallback", object.fallback.as_deref(), depth)?;
        }
    }
    if !component.siblings.is_empty() {
        fields.put(
            "extra",
            Node::List(
                component
                    .siblings
                    .iter()
                    .map(|v| encode_component(v, depth + 1))
                    .collect::<Result<_>>()?,
            ),
        );
    }
    encode_style(&component.style, &mut fields, depth + 1)?;
    Ok(Node::Map(fields))
}

fn put_component(
    fields: &mut Fields,
    key: &str,
    child: Option<&Component>,
    depth: usize,
) -> Result<()> {
    if let Some(child) = child {
        fields.put(key, encode_component(child, depth + 1)?);
    }
    Ok(())
}

pub(super) fn validate_selector(text: &str) -> Result<()> {
    if !text.starts_with('@') {
        let name = if text.starts_with(['"', '\'']) {
            super::resolution::quoted_path_key(text)
                .and_then(|(name, rest)| rest.is_empty().then_some(name))
        } else {
            text.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+'))
                .then(|| text.to_owned())
        };
        return match name {
            Some(name)
                if (1..=16).contains(&name.encode_utf16().count())
                    || uuid_string(&name).is_ok() =>
            {
                Ok(())
            }
            _ => Err(CodecError::new("invalid entity name or UUID")),
        };
    }
    let mut rest = text;
    crate::commands::data::Selector::read_entities(&mut rest, true)
        .map_err(|err| CodecError::new(format!("invalid entity selector: {err}")))?;
    if !rest.is_empty() || text.ends_with(char::is_whitespace) {
        return Err(CodecError::new("trailing data in entity selector"));
    }
    Ok(())
}

fn validate_block(text: &str) -> Result<()> {
    let parts: Vec<_> = text.split(' ').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty()) {
        return Err(CodecError::new("expected three block coordinates"));
    }
    let local = parts[0].starts_with('^');
    for part in parts {
        let valid = if local {
            part.strip_prefix('^')
                .is_some_and(|p| p.is_empty() || coordinate_double(p))
        } else if let Some(relative) = part.strip_prefix('~') {
            relative.is_empty() || coordinate_double(relative)
        } else {
            !part.starts_with('+') && part.parse::<i32>().is_ok()
        };
        if !valid {
            return Err(CodecError::new("invalid block coordinate"));
        }
    }
    Ok(())
}

fn coordinate_double(value: &str) -> bool {
    value
        .bytes()
        .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'-'))
        && value.parse::<f64>().is_ok_and(f64::is_finite)
}

fn identifier(text: &str) -> Result<String> {
    let (namespace, path) = text.split_once(':').unwrap_or(("minecraft", text));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let allowed =
        |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.');
    if namespace != ".."
        && (namespace.len() + path.len() + 1) <= (u16::MAX as usize / 3)
        && namespace.bytes().all(allowed)
        && path.bytes().all(|c| allowed(c) || c == b'/')
    {
        Ok(format!("{namespace}:{path}"))
    } else {
        Err(CodecError::new("invalid resource identifier"))
    }
}

pub(super) fn decode_style_node(node: &Node) -> Result<Style> {
    decode_style(node.fields()?, 0)
}

pub(super) fn encode_style_node(style: &Style) -> Result<Node> {
    let mut fields = Fields::default();
    encode_style(style, &mut fields, 0)?;
    Ok(Node::Map(fields))
}

fn decode_style(fields: &Fields, depth: usize) -> Result<Style> {
    Ok(Style {
        color: fields.optional("color", |n| n.string()?.parse().map_err(CodecError::new))?,
        shadow_color: fields.optional("shadow_color", shadow_color)?,
        bold: fields.optional("bold", Node::boolean)?,
        italic: fields.optional("italic", Node::boolean)?,
        underlined: fields.optional("underlined", Node::boolean)?,
        strikethrough: fields.optional("strikethrough", Node::boolean)?,
        obfuscated: fields.optional("obfuscated", Node::boolean)?,
        click_event: fields.optional("click_event", decode_click)?,
        hover_event: fields.optional("hover_event", |n| decode_hover(n, depth).map(Box::new))?,
        insertion: fields.optional("insertion", Node::string)?,
        font: fields.optional("font", |n| n.identifier().map(FontDescription::Resource))?,
    })
}

fn shadow_color(node: &Node) -> Result<i32> {
    if let Ok(value) = node.int_value() {
        return Ok(value);
    }
    let channels = node.collection()?;
    let [r, g, b, a] = channels.as_ref() else {
        return Err(CodecError::new("shadow_color needs four channels"));
    };
    let chan = |value: &Node| Ok::<_, CodecError>(((value.float()? * 255.0).floor() as i32) & 255);
    Ok((chan(a)? << 24) | (chan(r)? << 16) | (chan(g)? << 8) | chan(b)?)
}

fn encode_style(style: &Style, fields: &mut Fields, depth: usize) -> Result<()> {
    if let Some(color) = style.color {
        fields.put("color", Node::text(color.to_string()));
    }
    if let Some(color) = style.shadow_color {
        fields.put("shadow_color", Node::int(color));
    }
    for (key, flag) in [
        ("bold", style.bold),
        ("italic", style.italic),
        ("underlined", style.underlined),
        ("strikethrough", style.strikethrough),
        ("obfuscated", style.obfuscated),
    ] {
        if let Some(flag) = flag {
            fields.put(key, Node::Bool(flag));
        }
    }
    if let Some(click) = &style.click_event {
        fields.put("click_event", encode_click(click)?);
    }
    if let Some(hover) = &style.hover_event {
        fields.put("hover_event", encode_hover(hover, depth)?);
    }
    if let Some(insertion) = &style.insertion {
        fields.put("insertion", Node::text(insertion));
    }
    if let Some(font) = &style.font {
        let FontDescription::Resource(id) = font else {
            return Err(CodecError::new(
                "only resource fonts have a serialized form",
            ));
        };
        fields.put("font", Node::text(identifier(id)?));
    }
    Ok(())
}

fn decode_click(node: &Node) -> Result<ClickEvent> {
    let fields = node.fields()?;
    Ok(match fields.string("action")?.as_str() {
        "open_url" => ClickEvent::OpenUrl(fields.required("url")?.and_then_string(validate_url)?),
        "run_command" => ClickEvent::RunCommand(
            fields
                .required("command")?
                .and_then_string(validate_command)?,
        ),
        "suggest_command" => ClickEvent::SuggestCommand(
            fields
                .required("command")?
                .and_then_string(validate_command)?,
        ),
        "show_dialog" => {
            ClickEvent::ShowDialog(dialog_node(fields.required("dialog")?)?.into_nbt()?)
        }
        "change_page" => ClickEvent::ChangePage(page(fields.required("page")?.int_value()?)?),
        "copy_to_clipboard" => ClickEvent::CopyToClipboard(fields.string("value")?),
        "custom" => ClickEvent::Custom {
            id: fields.required("id")?.identifier()?,
            payload: fields.optional("payload", |node| node.clone().into_nbt())?,
        },
        _ => return Err(CodecError::new("invalid or disallowed click action")),
    })
}

fn encode_click(event: &ClickEvent) -> Result<Node> {
    let mut fields = Fields::default();
    fields.put("action", Node::text(event.action().name()));
    let (key, node) = match event {
        ClickEvent::OpenUrl(url) => ("url", Node::text(url)),
        ClickEvent::OpenFile(_) => return Err(CodecError::new("open_file is disallowed")),
        ClickEvent::RunCommand(command) | ClickEvent::SuggestCommand(command) => {
            validate_command(command)?;
            ("command", Node::text(command))
        }
        ClickEvent::ShowDialog(dialog) => ("dialog", dialog_node(&Node::from_nbt(dialog))?),
        ClickEvent::ChangePage(value) => ("page", Node::int(page(*value)?)),
        ClickEvent::CopyToClipboard(value) => ("value", Node::text(value)),
        ClickEvent::Custom { id, payload } => {
            fields.put("id", Node::text(identifier(id)?));
            if let Some(payload) = payload {
                fields.put("payload", Node::from_nbt(payload));
            }
            return Ok(Node::Map(fields));
        }
    };
    fields.put(key, node);
    Ok(Node::Map(fields))
}

fn page(page: i32) -> Result<i32> {
    (page > 0)
        .then_some(page)
        .ok_or_else(|| CodecError::new("page must be positive"))
}

fn dialog_node(node: &Node) -> Result<Node> {
    match node {
        Node::String(_) => Ok(Node::text(node.identifier()?)),
        Node::Map(_) => Ok(node.clone()),
        _ => Err(CodecError::new(
            "expected a dialog identifier or definition",
        )),
    }
}

fn validate_command(command: &str) -> Result<()> {
    if command
        .chars()
        .any(|c| c < ' ' || matches!(c, '\u{7f}' | '\u{a7}'))
    {
        Err(CodecError::new("invalid chat command character"))
    } else {
        Ok(())
    }
}

fn validate_url(url: &str) -> Result<()> {
    let (scheme, rest) = url.split_once(':').unwrap_or(("", ""));
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || rest.is_empty()
        || rest == "//"
        || rest.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '}' | '|')
        })
        || rest.match_indices('%').any(|(pos, _)| {
            !rest
                .as_bytes()
                .get(pos + 1..pos + 3)
                .is_some_and(|v| v.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(CodecError::new("invalid HTTP or HTTPS URI"));
    }
    Ok(())
}

fn decode_hover(node: &Node, depth: usize) -> Result<HoverEvent> {
    let fields = node.fields()?;
    Ok(match fields.string("action")?.as_str() {
        "show_text" => HoverEvent::ShowText(decode_component(fields.required("value")?, depth)?),
        "show_entity" => HoverEvent::ShowEntity(EntityTooltipInfo {
            id: fields.required("id")?.identifier()?,
            uuid: decode_uuid(fields.required("uuid")?, true)?,
            name: fields.optional("name", |node| decode_component(node, depth))?,
        }),
        "show_item" => HoverEvent::ShowItem(ItemTooltip {
            id: fields.required("id")?.identifier()?,
            count: item_count(fields.optional("count", Node::int_value)?.unwrap_or(1))?,
            components: fields
                .optional("components", decode_compound)?
                .unwrap_or_default(),
        }),
        _ => return Err(CodecError::new("unknown hover action")),
    })
}

fn encode_hover(hover: &HoverEvent, depth: usize) -> Result<Node> {
    let mut fields = Fields::default();
    fields.put("action", Node::text(hover.action().name()));
    match hover {
        HoverEvent::ShowText(text) => fields.put("value", encode_component(text, depth)?),
        HoverEvent::ShowEntity(entity) => {
            fields.put("id", Node::text(identifier(&entity.id)?));
            fields.put("uuid", uuid_node(entity.uuid));
            if let Some(name) = &entity.name {
                fields.put("name", encode_component(name, depth)?);
            }
        }
        HoverEvent::ShowItem(item) => {
            fields.put("id", Node::text(identifier(&item.id)?));
            if item_count(item.count)? != 1 {
                fields.put("count", Node::int(item.count));
            }
            if !item.components.is_empty() {
                fields.put(
                    "components",
                    Node::from_nbt(&Tag::Compound(item.components.clone())),
                );
            }
        }
    }
    Ok(Node::Map(fields))
}

fn item_count(count: i32) -> Result<i32> {
    (1..=99)
        .contains(&count)
        .then_some(count)
        .ok_or_else(|| CodecError::new("item count out of range"))
}

fn decode_compound(node: &Node) -> Result<Compound> {
    if let Tag::Compound(compound) = node.clone().into_nbt()? {
        Ok(compound)
    } else {
        Err(CodecError::new("expected an NBT compound"))
    }
}

fn uuid_node(uuid: [u8; 16]) -> Node {
    Node::Atom(Tag::IntArray(
        uuid.as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect(),
    ))
}

fn uuid_string(text: &str) -> Result<[u8; 16]> {
    let invalid = || CodecError::new("invalid UUID");
    let mut parts = text.split('-');
    let mut bytes = [0; 16];
    let mut offset = 0;
    let lengths = [4, 2, 2, 2, 6];
    if text.len() > 36 {
        return Err(invalid());
    }
    for length in lengths {
        let part = parts.next().ok_or_else(invalid)?;
        let bits = u64::from_str_radix(part, 16).map_err(|_| invalid())?;
        bytes[offset..offset + length].copy_from_slice(&bits.to_be_bytes()[8 - length..]);
        offset += length;
    }
    if parts.next().is_some() {
        return Err(invalid());
    }
    Ok(bytes)
}

fn decode_uuid(node: &Node, lenient: bool) -> Result<[u8; 16]> {
    let mut bytes = [0; 16];
    let ints = match node {
        Node::Atom(Tag::IntArray(values)) => values.clone(),
        Node::List(values) => values.iter().map(Node::int_value).collect::<Result<_>>()?,
        Node::String(text) if lenient => return uuid_string(&text.to_string_lossy()),
        _ => return Err(CodecError::new("expected a UUID")),
    };
    if ints.len() != 4 {
        return Err(CodecError::new("UUID needs four integers"));
    }
    for (target, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(ints) {
        target.copy_from_slice(&word.to_be_bytes());
    }
    Ok(bytes)
}

fn decode_profile(node: &Node) -> Result<Compound> {
    fn name(node: &Node) -> Result<String> {
        node.and_then_string(|name| {
            if name.len() > 16 || !name.bytes().all(|c| (33..127).contains(&c)) {
                return Err(CodecError::new("invalid player profile name"));
            }
            Ok(())
        })
    }
    let mut normalized = Fields::default();
    if matches!(node, Node::String(_)) {
        normalized.put("name", Node::text(name(node)?));
    } else {
        let fields = node.fields()?;
        let modern = fields.optional("id", |n| decode_uuid(n, false))?;
        let legacy = fields.lenient("Id", |n| uuid_string(&n.string()?));
        let profile_name = fields.optional("name", name)?;
        if let Some(id) = if modern.is_some() && profile_name.is_some() {
            modern
        } else {
            legacy.or(modern)
        } {
            normalized.put("id", uuid_node(id));
        }
        if let Some(name) = profile_name {
            normalized.put("name", Node::text(name));
        }
        if let Some(props) = fields.optional("properties", profile_properties)?
            && !props.is_empty()
        {
            normalized.put("properties", Node::List(props));
        }
        for key in ["texture", "cape", "elytra"] {
            if let Some(id) = fields.optional(key, Node::identifier)? {
                normalized.put(key, Node::text(id));
            }
        }
        if let Some(model) = fields.optional("model", Node::string)? {
            if !matches!(model.as_str(), "slim" | "wide") {
                return Err(CodecError::new("unknown player model"));
            }
            normalized.put("model", Node::text(model));
        }
    }
    decode_compound(&Node::Map(normalized))
}

fn profile_properties(node: &Node) -> Result<Vec<Node>> {
    let mut props = Vec::new();
    if let Ok(map) = node.fields() {
        if map.iter().count() > 16 {
            return Err(CodecError::new("too many profile property keys"));
        }
        for (name, values) in map.iter() {
            for value in values.list()? {
                let mut property = Fields::default();
                property.put("name", Node::String(name.clone()));
                property.put("value", Node::text(value.string()?));
                props.push(Node::Map(property));
            }
        }
    } else {
        let list = node.list()?;
        if list.len() > 16 {
            return Err(CodecError::new("too many profile properties"));
        }
        for property in list {
            let fields = property.fields()?;
            let mut property = Fields::default();
            for (key, limit) in [("name", 64), ("value", 32767), ("signature", 1024)] {
                let value = if key == "signature" {
                    fields.optional(key, Node::string)?
                } else {
                    Some(fields.string(key)?)
                };
                if let Some(value) = value {
                    if value.encode_utf16().count() > limit {
                        return Err(CodecError::new("profile property exceeds length limit"));
                    }
                    property.put(key, Node::text(value));
                }
            }
            props.push(Node::Map(property));
        }
    }
    Ok(props)
}

pub(crate) use value::numeric_text;
