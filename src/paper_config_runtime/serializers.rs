use super::{ConfigError, Node, Result, packet_ids::SERVERBOUND, tree::Map, types::EngineMode};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    str::FromStr,
    sync::OnceLock,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identifier {
    namespace: String,
    path: String,
}

impl Identifier {
    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn serialize(&self, omit_minecraft_namespace: bool) -> String {
        if omit_minecraft_namespace && self.namespace == "minecraft" {
            self.path.clone()
        } else {
            self.to_string()
        }
    }
}

impl FromStr for Identifier {
    type Err = ConfigError;

    fn from_str(input: &str) -> Result<Self> {
        let (namespace, path) = input.split_once(':').unwrap_or(("minecraft", input));
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        let allowed = |byte: u8| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
        };
        // The assembled server caps the maximum encoded UTF-8 size at 65535.
        if namespace == ".."
            || !namespace.bytes().all(allowed)
            || !path.bytes().all(|byte| allowed(byte) || byte == b'/')
            || namespace.len().saturating_add(1).saturating_add(path.len()) > 65_535 / 3
        {
            return Err(ConfigError::new(format!(
                "Could not create a key from {input}"
            )));
        }
        Ok(Self {
            namespace: namespace.to_owned(),
            path: path.to_owned(),
        })
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.namespace, self.path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RegistryKind {
    Block,
    Item,
    EntityType,
    DataComponentType,
    Feature,
}

/// Registry identities are injected from the host's active registry access.
#[derive(Debug, Clone, Default)]
pub struct Registries(BTreeMap<RegistryKind, BTreeSet<Identifier>>);

impl Registries {
    pub fn replace(&mut self, kind: RegistryKind, ids: impl IntoIterator<Item = Identifier>) {
        self.0.insert(kind, ids.into_iter().collect());
    }

    fn registry(&self, kind: RegistryKind) -> Option<&BTreeSet<Identifier>> {
        static BUILT_INS: OnceLock<BTreeMap<RegistryKind, BTreeSet<Identifier>>> = OnceLock::new();
        self.0.get(&kind).or_else(|| {
            BUILT_INS
                .get_or_init(|| {
                    super::registry_keys::BUILT_INS
                        .iter()
                        .map(|(kind, entries)| {
                            let ids = entries.split_ascii_whitespace().map(|path| Identifier {
                                namespace: "minecraft".to_owned(),
                                path: path.to_owned(),
                            });
                            (*kind, ids.collect())
                        })
                        .collect()
                })
                .get(&kind)
        })
    }

    pub fn entries(&self, kind: RegistryKind) -> impl Iterator<Item = &Identifier> {
        self.registry(kind).into_iter().flatten()
    }

    pub fn resolve(&self, kind: RegistryKind, text: &str) -> Result<Identifier> {
        let id: Identifier = text.parse()?;
        if self
            .registry(kind)
            .is_none_or(|entries| !entries.contains(&id))
        {
            return Err(ConfigError::new(format!(
                "{id} does not exist in registry {kind:?}"
            )));
        }
        Ok(id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryHolder {
    pub registry: RegistryKind,
    pub key: Identifier,
}

impl RegistryHolder {
    pub fn parse(registries: &Registries, registry: RegistryKind, key: &str) -> Result<Self> {
        Ok(Self {
            registry,
            key: registries.resolve(registry, key)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerboundPacket {
    path: &'static str,
    pub class_name: &'static str,
}

impl ServerboundPacket {
    pub fn parse(value: &str) -> Result<Self> {
        let error = || ConfigError::new(format!("Could not deserialize a packet from {value}"));
        let id: Identifier = value.parse().map_err(|_| error())?;
        if id.namespace() != "minecraft" {
            return Err(error());
        }
        let index = SERVERBOUND
            .binary_search_by_key(&id.path(), |(path, _)| *path)
            .map_err(|_| error())?;
        let (path, class_name) = SERVERBOUND[index];
        Ok(Self { path, class_name })
    }

    pub fn from_class_name(class_name: &str) -> Option<Self> {
        SERVERBOUND
            .iter()
            .find(|(_, name)| *name == class_name)
            .map(|&(path, class_name)| Self { path, class_name })
    }

    pub fn id(self) -> String {
        format!("minecraft:{}", self.path)
    }
}

pub fn enum_value<'a>(value: &str, choices: &'a [&str]) -> Result<&'a str> {
    let lookup = |name: &str| {
        choices
            .iter()
            .copied()
            .find(|choice| choice.eq_ignore_ascii_case(name))
            .or_else(|| {
                choices.iter().copied().find(|choice| {
                    choice.chars().filter(|ch| *ch != '_').eq(name
                        .chars()
                        .filter(|ch| *ch != '_')
                        .map(|ch| ch.to_ascii_uppercase()))
                })
            })
    };
    lookup(value)
        .or_else(|| lookup(&value.replace('-', "_")))
        .ok_or_else(|| {
            let mut listed = choices
                .iter()
                .take(10)
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            if choices.len() > 10 {
                listed.push_str(", ...");
            }
            ConfigError::new(format!(
                "Invalid enum constant provided, expected one of [{listed}], but got {value}"
            ))
        })
}

pub const MOB_CATEGORIES: &[&str] = &[
    "monster",
    "creature",
    "ambient",
    "axolotls",
    "underground_water_creature",
    "water_creature",
    "water_ambient",
    "misc",
];

pub fn mob_category(value: &str) -> Result<&str> {
    if MOB_CATEGORIES.contains(&value) {
        Ok(value)
    } else {
        Err(ConfigError::new(format!("Invalid mob category {value}")))
    }
}

pub fn engine_mode(node: &Node) -> Result<EngineMode> {
    let Node::Integer(id) = node else {
        return Err(ConfigError::new("Engine mode must be an integer"));
    };
    i32::try_from(*id)
        .ok()
        .and_then(|id| EngineMode::try_from(id).ok())
        .ok_or_else(|| ConfigError::new(format!("{id} is not a valid id for engine mode")))
}

/// MiniMessage as a configuration value, including legacy section-code conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component(pub String);

const COLORS: &[&str] = &[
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

const DECORATIONS: &[&str] = &[
    "obfuscated",
    "bold",
    "strikethrough",
    "underlined",
    "italic",
];

fn close_tags(tags: &mut Vec<String>, start: usize, output: &mut String) {
    for name in tags.drain(start..).rev() {
        output.push_str("</");
        output.push_str(&name);
        output.push('>');
    }
}

fn push_literal(output: &mut String, ch: char) {
    if matches!(ch, '<' | '\\') {
        output.push('\\');
    }
    output.push(ch);
}

impl Component {
    pub fn parse(node: &Node) -> Result<Self> {
        let input = node
            .scalar_text()
            .ok_or_else(|| ConfigError::new("Expected a MiniMessage scalar"))?;
        let mut output = String::new();
        let mut open = Vec::<String>::new();
        let mut ends_with_close = None;
        let mut rest = input.as_str();
        while let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
            if ch == '<'
                && let Some((end, tag)) = tag_token(rest)
            {
                let (close, tag) = tag
                    .strip_prefix('/')
                    .map_or((false, tag), |tag| (true, tag));
                let self_closing = tag.ends_with('/');
                let tag = tag.strip_suffix('/').unwrap_or(tag);
                let (name, arguments) = tag
                    .split_once(':')
                    .map_or((tag, ""), |(name, args)| (name, args));
                let lower = name.to_ascii_lowercase();
                let name = canonical_tag(&lower);
                if name == "reset" && !close {
                    let start = *ends_with_close.get_or_insert(output.len());
                    close_tags(&mut open, 0, &mut output);
                    ends_with_close = Some(start);
                    rest = &rest[end + 1..];
                    continue;
                }
                if known_tag(name) {
                    if close {
                        if let Some(index) = open.iter().rposition(|opening| opening == name) {
                            ends_with_close.get_or_insert(output.len());
                            close_tags(&mut open, index, &mut output);
                            rest = &rest[end + 1..];
                            continue;
                        }
                    } else {
                        output.push('<');
                        output.push_str(name);
                        if !arguments.is_empty() {
                            output.push(':');
                            output.push_str(arguments);
                        }
                        if self_closing && !is_inserting_tag(name) {
                            output.push('/');
                        }
                        output.push('>');
                        if !is_inserting_tag(name) && !self_closing {
                            open.push(name.to_owned());
                        }
                        ends_with_close = None;
                        rest = &rest[end + 1..];
                        continue;
                    }
                }
            }
            ends_with_close = None;
            if ch == '\\' && rest.starts_with(['\\', '<']) {
                let Some(literal) = rest.chars().next() else {
                    break;
                };
                push_literal(&mut output, literal);
                rest = &rest[literal.len_utf8()..];
            } else {
                push_literal(&mut output, ch);
            }
        }
        if let Some(length) = ends_with_close {
            output.truncate(length);
        }
        Ok(Self(output))
    }

    pub fn as_minimessage(&self) -> &str {
        &self.0
    }

    pub fn from_legacy(input: &str) -> Self {
        let mut remaining = input;
        let mut output = String::new();
        let mut active = Vec::<String>::new();
        let mut desired = Vec::<String>::new();
        let mut pending = false;
        while let Some(ch) = remaining.chars().next() {
            if let Some((bytes, code)) = legacy_code(remaining) {
                match code {
                    LegacyCode::Reset => desired.clear(),
                    LegacyCode::Color(color) => {
                        desired.clear();
                        desired.push(color);
                    }
                    LegacyCode::Decoration(style) => {
                        if !desired.iter().any(|tag| tag == style) {
                            desired.push(style.to_owned());
                        }
                    }
                }
                remaining = &remaining[bytes..];
                pending = true;
                continue;
            }
            if pending {
                write_legacy_styles(&mut output, &mut active, &desired);
                pending = false;
            }
            push_literal(&mut output, ch);
            remaining = &remaining[ch.len_utf8()..];
        }
        if pending && !desired.is_empty() {
            write_legacy_styles(&mut output, &mut active, &desired);
        }
        Self(output)
    }
}

fn canonical_tag(name: &str) -> &str {
    match name {
        "b" => "bold",
        "i" | "em" => "italic",
        "u" | "underline" => "underlined",
        "st" => "strikethrough",
        "obf" => "obfuscated",
        "colour" | "c" => "color",
        "translate" | "tr" => "lang",
        "translate_or" | "tr_or" => "lang_or",
        "selector" => "sel",
        "br" => "newline",
        _ => name,
    }
}

fn known_tag(name: &str) -> bool {
    let base = name.strip_prefix('!').unwrap_or(name);
    COLORS.contains(&base)
        || DECORATIONS.contains(&base)
        || is_inserting_tag(base)
        || matches!(
            base,
            "color"
                | "shadow"
                | "font"
                | "click"
                | "hover"
                | "insertion"
                | "gradient"
                | "rainbow"
                | "transition"
                | "pride"
                | "reset"
                | "fallback"
        )
        || base
            .strip_prefix('#')
            .is_some_and(|rgb| rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_inserting_tag(name: &str) -> bool {
    matches!(
        name,
        "lang" | "lang_or" | "key" | "sel" | "score" | "nbt" | "newline" | "sprite" | "head"
    )
}

fn tag_token(rest: &str) -> Option<(usize, &str)> {
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            }
        } else if matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else if ch == '<' {
            return None;
        } else if ch == '>' {
            return Some((index, &rest[..index]));
        }
    }
    None
}

enum LegacyCode {
    Reset,
    Color(String),
    Decoration(&'static str),
}

fn legacy_code(input: &str) -> Option<(usize, LegacyCode)> {
    let mut chars = input.char_indices();
    let (_, marker) = chars.next()?;
    if !matches!(marker, '&' | '§') {
        return None;
    }
    let (index, code) = chars.next()?;
    let end = index + code.len_utf8();
    let code = code.to_ascii_lowercase();
    if let Some(color) = code.to_digit(16) {
        return Some((end, LegacyCode::Color(COLORS[color as usize].to_owned())));
    }
    if code == 'x' {
        let mut hex = String::from("#");
        let mut end = end;
        for _ in 0..6 {
            let (_, marker) = chars.next()?;
            let (index, digit) = chars.next()?;
            if !matches!(marker, '§' | '&') || !digit.is_ascii_hexdigit() {
                return None;
            }
            hex.push(digit.to_ascii_uppercase());
            end = index + digit.len_utf8();
        }
        return Some((end, LegacyCode::Color(hex)));
    }
    if code == 'r' {
        return Some((end, LegacyCode::Reset));
    }
    let index = "klmno".find(code)?;
    Some((end, LegacyCode::Decoration(DECORATIONS[index])))
}

fn write_legacy_styles(output: &mut String, active: &mut Vec<String>, desired: &[String]) {
    let shared = active
        .iter()
        .zip(desired)
        .take_while(|(left, right)| left == right)
        .count();
    close_tags(active, shared, output);
    for style in &desired[shared..] {
        output.push('<');
        output.push_str(style);
        output.push('>');
    }
    active.extend_from_slice(&desired[shared..]);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbtPath(String);

impl NbtPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for NbtPath {
    type Err = ConfigError;

    fn from_str(text: &str) -> Result<Self> {
        let mut path = NbtReader { rest: text };
        let invalid = || ConfigError::new(format!("Invalid NBT path '{text}'"));
        let mut first = true;
        while let Some(ch) = path.peek().filter(|ch| *ch != ' ') {
            let matched = match ch {
                '[' => {
                    path.next();
                    if path.eat(']') {
                        true
                    } else if path.peek() == Some('{') {
                        path.compound(0) && path.eat(']')
                    } else {
                        let index = path.take_while(|ch| ch == '-' || ch.is_ascii_digit());
                        index.parse::<i32>().is_ok() && path.eat(']')
                    }
                }
                '{' => first && path.compound(0),
                _ => {
                    let name = if matches!(ch, '"' | '\'') {
                        path.quoted(true)
                    } else {
                        !path
                            .take_while(|ch| {
                                !matches!(ch, ' ' | '"' | '\'' | '[' | ']' | '.' | '{' | '}')
                            })
                            .is_empty()
                    };
                    name && (path.peek() != Some('{') || path.compound(0))
                }
            };
            if !matched {
                return Err(invalid());
            }
            first = false;
            if path.peek().is_some_and(|ch| !matches!(ch, ' ' | '[' | '{')) && !path.eat('.') {
                return Err(invalid());
            }
        }
        Ok(Self(text[..text.len() - path.rest.len()].to_owned()))
    }
}

struct NbtReader<'a> {
    rest: &'a str,
}

impl<'a> NbtReader<'a> {
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }
    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.rest = &self.rest[ch.len_utf8()..];
        Some(ch)
    }
    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.next();
            true
        } else {
            false
        }
    }
    fn take_while(&mut self, predicate: impl Fn(char) -> bool) -> &'a str {
        let start = self.rest;
        while self.peek().is_some_and(&predicate) {
            self.next();
        }
        &start[..start.len() - self.rest.len()]
    }
    fn spaces(&mut self) {
        self.take_while(char::is_whitespace);
    }
    fn quoted(&mut self, path_name: bool) -> bool {
        let Some(quote) = self.next() else {
            return false;
        };
        let mut nonempty = false;
        while let Some(ch) = self.next() {
            if ch == quote {
                return nonempty || !path_name;
            }
            if ch == '\\' {
                let Some(escaped) = self.next() else {
                    return false;
                };
                if path_name && escaped != quote && escaped != '\\' {
                    return false;
                }
            }
            nonempty = true;
        }
        false
    }
    fn token(&mut self) -> &'a str {
        self.take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '+' | '-'))
    }
    fn compound(&mut self, depth: usize) -> bool {
        if depth >= 128 || !self.eat('{') {
            return false;
        }
        loop {
            self.spaces();
            if self.eat('}') {
                return true;
            }
            let named = if matches!(self.peek(), Some('"' | '\'')) {
                self.quoted(false)
            } else {
                !self.token().is_empty()
            };
            self.spaces();
            if !named || !self.eat(':') || !self.value(depth + 1) {
                return false;
            }
            self.spaces();
            if !self.eat(',') {
                return self.eat('}');
            }
        }
    }
    fn value(&mut self, depth: usize) -> bool {
        if depth >= 128 {
            return false;
        }
        self.spaces();
        match self.peek() {
            Some('{') => self.compound(depth),
            Some('"' | '\'') => self.quoted(false),
            Some('[') => {
                self.next();
                if self
                    .rest
                    .as_bytes()
                    .get(..2)
                    .is_some_and(|prefix| matches!(prefix, b"B;" | b"I;" | b"L;"))
                {
                    self.rest = &self.rest[2..];
                }
                loop {
                    self.spaces();
                    if self.eat(']') {
                        return true;
                    }
                    if !self.value(depth + 1) {
                        return false;
                    }
                    self.spaces();
                    if !self.eat(',') {
                        return self.eat(']');
                    }
                }
            }
            _ => !self.token().is_empty(),
        }
    }
}

/// Controls Paper's lenient map serializer, strict annotation and canonical key write-back.
#[derive(Debug, Clone, Copy, Default)]
pub struct MapOptions {
    pub throw_exceptions: bool,
    pub write_key_back: bool,
    pub clear_invalids: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedMap {
    pub entries: Map,
    pub warnings: Vec<ConfigError>,
    pub old_keys: BTreeSet<String>,
}

impl MapOptions {
    pub fn decode(
        self,
        node: &Node,
        mut key_codec: impl FnMut(&str) -> Result<String>,
        mut value_codec: impl FnMut(&Node) -> Result<Node>,
    ) -> Result<DecodedMap> {
        let mut decoded = DecodedMap::default();
        if let Some(map) = node.as_map() {
            for (raw_key, value) in map {
                match key_codec(raw_key)
                    .and_then(|key| value_codec(value).map(|value| (key, value)))
                {
                    Ok((key, value)) => {
                        if self.write_key_back && key != *raw_key {
                            decoded.old_keys.insert(raw_key.clone());
                        }
                        decoded.entries.insert(key, value);
                    }
                    Err(error) if self.throw_exceptions => return Err(error.at(&[raw_key])),
                    Err(error) => decoded.warnings.push(error.at(&[raw_key])),
                }
            }
        } else if self.throw_exceptions {
            return Err(ConfigError::new("Expected a map"));
        }
        Ok(decoded)
    }

    pub fn write(self, backing: &mut Node, decoded: DecodedMap) {
        if self.clear_invalids
            || self.throw_exceptions
            || decoded.entries.is_empty()
            || backing.as_map().is_none()
        {
            *backing = Node::Map(decoded.entries);
        } else if let Some(map) = backing.as_map_mut() {
            for key in decoded.old_keys {
                map.remove(&key);
            }
            map.extend(decoded.entries);
        }
    }
}

pub fn decode_table(
    node: &Node,
    mut row_codec: impl FnMut(&str) -> Result<String>,
    mut column_codec: impl FnMut(&str) -> Result<String>,
    mut value_codec: impl FnMut(&Node) -> Result<Node>,
) -> Result<DecodedMap> {
    let mut table = DecodedMap::default();
    if let Some(rows) = node.as_map() {
        for (key, columns) in rows {
            let row = row_codec(key).map_err(|error| error.at(&[key]))?;
            let decoded =
                MapOptions::default().decode(columns, &mut column_codec, &mut value_codec)?;
            table
                .warnings
                .extend(decoded.warnings.into_iter().map(|error| error.at(&[key])));
            if !decoded.entries.is_empty() {
                table.entries.insert(row, Node::Map(decoded.entries));
            }
        }
    }
    Ok(table)
}
