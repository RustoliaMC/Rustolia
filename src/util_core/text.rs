//! Serialized names, strict JSON, and Minecraft string handling.

use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::{self, Read};

pub trait StringRepresentable {
    fn serialized_name(&self) -> &str;
}

pub const PRE_BUILT_MAP_THRESHOLD: usize = 16;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DuplicateName(pub String);

pub struct StringRepresentableCodec<T, F = fn(&T) -> String> {
    values: Vec<T>,
    names: Option<HashMap<String, usize>>,
    converter: F,
}

impl<T: StringRepresentable> StringRepresentableCodec<T> {
    pub fn new(values: Vec<T>) -> Result<Self, DuplicateName> {
        Self::with_mapping(values, |value| value.serialized_name().to_owned())
    }
}

impl<T: StringRepresentable, F: Fn(&T) -> String> StringRepresentableCodec<T, F> {
    pub fn with_mapping(values: Vec<T>, converter: F) -> Result<Self, DuplicateName> {
        let names = if values.len() > PRE_BUILT_MAP_THRESHOLD {
            let mut names = HashMap::with_capacity(values.len());
            for (index, value) in values.iter().enumerate() {
                let name = converter(value);
                if names.insert(name.clone(), index).is_some() {
                    return Err(DuplicateName(name));
                }
            }
            Some(names)
        } else {
            None
        };
        Ok(Self {
            values,
            names,
            converter,
        })
    }
    pub fn by_name(&self, name: &str) -> Option<&T> {
        if let Some(names) = &self.names {
            return self.values.get(*names.get(name)?);
        }
        self.values
            .iter()
            .find(|value| (self.converter)(value) == name)
    }
    pub fn by_id(&self, id: i32) -> Option<&T> {
        self.values.get(usize::try_from(id).ok()?)
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.iter().map(T::serialized_name)
    }
    pub fn encode_id(&self, value: &T) -> Option<usize>
    where
        T: PartialEq,
    {
        super::support::util::index_lookup(&self.values, value)
    }
}

#[derive(Clone, Debug)]
pub struct CompilableString<T> {
    source: String,
    compiled: T,
}
impl<T> CompilableString<T> {
    pub fn compile<E>(
        source: String,
        compiler: impl FnOnce(&str) -> Result<T, E>,
    ) -> Result<Self, E> {
        let compiled = compiler(&source)?;
        Ok(Self { source, compiled })
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn compiled(&self) -> &T {
        &self.compiled
    }
}
impl<T> PartialEq for CompilableString<T> {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}
impl<T> Eq for CompilableString<T> {}
impl<T> Hash for CompilableString<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.source.hash(state);
    }
}
impl<T> fmt::Display for CompilableString<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum CommandParseError<E> {
    Syntax(E),
    TrailingData(String),
    InvalidCursor,
}
pub fn compile_command<T, E>(
    source: &str,
    parse: impl FnOnce(&str) -> Result<(T, usize), E>,
) -> Result<T, CommandParseError<E>> {
    let (result, cursor) = parse(source).map_err(CommandParseError::Syntax)?;
    if cursor == source.len() {
        return Ok(result);
    }
    let (parsed, rest) = source
        .split_at_checked(cursor)
        .ok_or(CommandParseError::InvalidCursor)?;
    Err(CommandParseError::TrailingData(format!("{parsed}[{rest}]")))
}

/// Pass regular-expression search predicates for the optional identifier parts.
pub struct IdentifierPattern<N, P> {
    namespace: Option<N>,
    path: Option<P>,
}
impl<N: Fn(&str) -> bool, P: Fn(&str) -> bool> IdentifierPattern<N, P> {
    pub fn new(namespace: Option<N>, path: Option<P>) -> Self {
        Self { namespace, path }
    }
    pub fn matches_namespace(&self, namespace: &str) -> bool {
        self.namespace
            .as_ref()
            .is_none_or(|matches| matches(namespace))
    }
    pub fn matches_path(&self, path: &str) -> bool {
        self.path.as_ref().is_none_or(|matches| matches(path))
    }
    pub fn matches(&self, namespace: &str, path: &str) -> bool {
        self.matches_namespace(namespace) && self.matches_path(path)
    }
}

pub mod string_util {
    pub fn format_tick_duration(ticks: i32, tick_rate: f32) -> String {
        let seconds = (ticks as f32 / tick_rate).floor() as i32;
        let minutes = seconds / 60;
        let hours = minutes / 60;
        if hours > 0 {
            format!("{hours:02}:{:02}:{:02}", minutes % 60, seconds % 60)
        } else {
            format!("{:02}:{:02}", minutes % 60, seconds % 60)
        }
    }
    pub fn strip_color(input: &str) -> String {
        let mut result = String::with_capacity(input.len());
        let mut chars = input.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '§'
                && chars.peek().is_some_and(
                    |ch| matches!(ch.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r'),
                )
            {
                chars.next();
            } else {
                result.push(ch);
            }
        }
        result
    }
    pub fn is_null_or_empty(value: Option<&str>) -> bool {
        value.is_none_or(str::is_empty)
    }
    pub fn truncate_utf16(units: &[u16], max: usize, dots: bool) -> Vec<u16> {
        if units.len() <= max {
            return units.to_vec();
        }
        if dots && max > 3 {
            return units[..max - 3]
                .iter()
                .copied()
                .chain("...".encode_utf16())
                .collect();
        }
        units[..max].to_vec()
    }
    pub fn truncate_string(value: &str, max: usize, dots: bool) -> String {
        String::from_utf16_lossy(&truncate_utf16(
            &value.encode_utf16().collect::<Vec<_>>(),
            max,
            dots,
        ))
    }
    fn vertical(ch: char) -> bool {
        matches!(
            ch,
            '\n' | '\r' | '\x0b' | '\x0c' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    }
    pub fn line_count(value: &str) -> usize {
        if value.is_empty() {
            return 0;
        }
        let mut chars = value.chars().peekable();
        let mut lines = 1;
        while let Some(ch) = chars.next() {
            if vertical(ch) {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines += 1;
            }
        }
        lines
    }
    pub fn ends_with_new_line(value: &str) -> bool {
        value.ends_with(vertical)
    }
    pub fn trim_chat_message(value: &str) -> String {
        truncate_string(value, 256, false)
    }
    pub const fn is_allowed_chat_character(ch: u32) -> bool {
        ch != 167 && ch >= 32 && ch != 127
    }
    pub fn is_valid_player_name(name: &str) -> bool {
        name.len() <= 16 && name.bytes().all(|c| (33..127).contains(&c))
    }
    pub fn is_reasonable_player_name(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 16
            && name
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'.'))
    }
    pub fn filter_text(input: &str, multiline: bool) -> String {
        input
            .chars()
            .filter(|&ch| is_allowed_chat_character(ch as u32) || (multiline && ch == '\n'))
            .collect()
    }
    pub fn is_whitespace(ch: char) -> bool {
        matches!(ch, '\t'..='\r' | '\u{1c}'..=' ' | '\u{a0}' | '\u{1680}' |
            '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
    }
    pub fn is_blank(input: Option<&str>) -> bool {
        input.is_none_or(|text| text.chars().all(is_whitespace))
    }
}

/// Java strings and object keys use UTF-16, including unpaired surrogates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(Vec<u16>),
    Array(Vec<JsonValue>),
    Object(Vec<(Vec<u16>, JsonValue)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsonSyntaxError {
    pub offset: usize,
    pub message: &'static str,
}

impl fmt::Display for JsonSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}
impl std::error::Error for JsonSyntaxError {}

pub struct StrictJsonParser;
impl StrictJsonParser {
    pub const MAX_DEPTH: usize = 255;

    pub fn parse(text: &str) -> Result<JsonValue, JsonSyntaxError> {
        let mut parser = Parser {
            text,
            pos: if text.starts_with('\u{feff}') { 3 } else { 0 },
        };
        parser.whitespace();
        if parser.peek().is_none() {
            return Ok(JsonValue::Null);
        }
        let result = parser.value(Self::MAX_DEPTH)?;
        parser.whitespace();
        if result != JsonValue::Null && parser.peek().is_some() {
            return Err(parser.error("trailing JSON data"));
        }
        Ok(result)
    }

    pub fn from_reader(mut reader: impl Read) -> io::Result<JsonValue> {
        let mut text = String::new();
        reader.read_to_string(&mut text)?;
        Self::parse(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}
impl Parser<'_> {
    fn error(&self, message: &'static str) -> JsonSyntaxError {
        JsonSyntaxError {
            offset: self.pos,
            message,
        }
    }
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }
    fn eat(&mut self, token: u8) -> bool {
        if self.peek() == Some(token) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn require(&mut self, token: u8) -> Result<(), JsonSyntaxError> {
        if self.eat(token) {
            Ok(())
        } else {
            Err(self.error("unexpected JSON token"))
        }
    }
    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }
    fn value(&mut self, depth: usize) -> Result<JsonValue, JsonSyntaxError> {
        self.whitespace();
        match self.peek() {
            Some(b'n') => self.literal("null", JsonValue::Null),
            Some(b't') => self.literal("true", JsonValue::Bool(true)),
            Some(b'f') => self.literal("false", JsonValue::Bool(false)),
            Some(b'"') => self.string().map(JsonValue::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b'[') if depth > 0 => self.array(depth - 1),
            Some(b'{') if depth > 0 => self.object(depth - 1),
            Some(b'[' | b'{') => Err(self.error("JSON nesting limit exceeded")),
            _ => Err(self.error("expected JSON value")),
        }
    }
    fn literal(&mut self, literal: &str, value: JsonValue) -> Result<JsonValue, JsonSyntaxError> {
        if !self.text[self.pos..].starts_with(literal) {
            return Err(self.error("invalid JSON literal"));
        }
        self.pos += literal.len();
        if self.peek().is_some_and(|b| {
            !matches!(
                b,
                b' ' | b'\t' | b'\n' | b'\r' | b',' | b'}' | b']' | b'[' | b'{' | b':'
            )
        }) {
            return Err(self.error("invalid JSON literal"));
        }
        Ok(value)
    }
    fn array(&mut self, depth: usize) -> Result<JsonValue, JsonSyntaxError> {
        self.require(b'[')?;
        let mut values = Vec::new();
        self.whitespace();
        if !self.eat(b']') {
            loop {
                values.push(self.value(depth)?);
                self.whitespace();
                if self.eat(b']') {
                    break;
                }
                self.require(b',')?;
            }
        }
        Ok(JsonValue::Array(values))
    }
    fn object(&mut self, depth: usize) -> Result<JsonValue, JsonSyntaxError> {
        self.require(b'{')?;
        let mut entries: Vec<(Vec<u16>, JsonValue)> = Vec::new();
        let mut positions = HashMap::<Vec<u16>, usize>::new();
        self.whitespace();
        if !self.eat(b'}') {
            loop {
                self.whitespace();
                let key = self.string()?;
                self.whitespace();
                self.require(b':')?;
                let value = self.value(depth)?;
                if let Some(&index) = positions.get(&key) {
                    entries[index].1 = value;
                } else {
                    positions.insert(key.clone(), entries.len());
                    entries.push((key, value));
                }
                self.whitespace();
                if self.eat(b'}') {
                    break;
                }
                self.require(b',')?;
            }
        }
        Ok(JsonValue::Object(entries))
    }
    fn string(&mut self) -> Result<Vec<u16>, JsonSyntaxError> {
        self.require(b'"')?;
        let mut value = Vec::new();
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(value);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let escape = self.peek().ok_or_else(|| self.error("incomplete escape"))?;
                    self.pos += 1;
                    let unit = match escape {
                        b'"' | b'\\' | b'/' => u16::from(escape),
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => 10,
                        b'r' => 13,
                        b't' => 9,
                        b'u' => {
                            let mut code = 0;
                            for _ in 0..4 {
                                let digit = self
                                    .peek()
                                    .and_then(|b| char::from(b).to_digit(16))
                                    .ok_or_else(|| self.error("invalid Unicode escape"))?;
                                code = (code << 4) | digit as u16;
                                self.pos += 1;
                            }
                            code
                        }
                        _ => return Err(self.error("invalid JSON escape")),
                    };
                    value.push(unit);
                }
                None | Some(0..=31) => {
                    return Err(self.error("unterminated string or unescaped control character"));
                }
                Some(_) => {
                    let ch = self.text[self.pos..]
                        .chars()
                        .next()
                        .expect("position precedes a character");
                    value.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
                    self.pos += ch.len_utf8();
                }
            }
        }
    }
    fn number(&mut self) -> Result<JsonValue, JsonSyntaxError> {
        let start = self.pos;
        self.eat(b'-');
        if !self.eat(b'0') {
            self.digits()?;
        }
        if self.eat(b'.') {
            self.digits()?;
        }
        if self.eat(b'e') || self.eat(b'E') {
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            self.digits()?;
        }
        Ok(JsonValue::Number(self.text[start..self.pos].to_owned()))
    }
    fn digits(&mut self) -> Result<(), JsonSyntaxError> {
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            Err(self.error("expected decimal digit"))
        } else {
            Ok(())
        }
    }
}
