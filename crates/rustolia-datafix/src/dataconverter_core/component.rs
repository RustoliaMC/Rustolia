//! JSON text component helpers used by legacy conversions.

use serde_json::{Map, Value, json};

pub const EMPTY: &str = r#"{"text":""}"#;

pub fn plain(text: &str) -> String {
    json!({ "text": text }).to_string()
}

pub fn translatable(key: &str) -> String {
    json!({ "translate": key }).to_string()
}

pub fn translation(input: &str) -> Option<String> {
    let component = parse(input)?;
    match component.get("translate")? {
        Value::String(value) => Some(value.clone()),
        value @ (Value::Bool(_) | Value::Number(_)) => Some(value.to_string()),
        _ => None,
    }
}

fn stable(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_unstable_by(|(left, _), (right, _)| {
                left.encode_utf16().cmp(right.encode_utf16())
            });
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, stable(value)))
                    .collect(),
            )
        }
        Value::Array(values) => Value::Array(values.into_iter().map(stable).collect()),
        value => value,
    }
}

pub fn convert_from_lenient(input: &str) -> String {
    if input.is_empty() || input == "null" {
        return EMPTY.into();
    }
    let bytes = input.as_bytes();
    let delimiters = (bytes.first().copied(), bytes.last().copied());
    if matches!(
        delimiters,
        (Some(b'"'), Some(b'"')) | (Some(b'{'), Some(b'}')) | (Some(b'['), Some(b']'))
    ) && let Some(value) = parse(input)
    {
        return match value {
            Value::String(value) => plain(&value),
            value => stable(value).to_string(),
        };
    }
    plain(input)
}

pub fn is_valid_json(input: &str) -> bool {
    parse(input).is_some()
}

fn parse(input: &str) -> Option<Value> {
    if let Ok(value) = serde_json::from_str(input) {
        return Some(value);
    }
    let mut reader = Lenient(input.strip_prefix('\u{feff}').unwrap_or(input));
    reader.whitespace()?;
    if let Some(rest) = reader.0.strip_prefix(")]}'\n") {
        reader.0 = rest;
        reader.whitespace()?;
    }
    if reader.0.is_empty() {
        return Some(Value::Null);
    }
    let value = reader.value(0)?;
    if value.is_null() {
        return Some(value);
    }
    reader.whitespace()?;
    reader.0.is_empty().then_some(value)
}

struct Lenient<'a>(&'a str);

impl Lenient<'_> {
    fn take(&mut self, token: char) -> bool {
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn whitespace(&mut self) -> Option<()> {
        loop {
            self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
            if let Some(comment) = self.0.strip_prefix("/*") {
                self.0 = comment.split_once("*/")?.1;
            } else if let Some(comment) = self
                .0
                .strip_prefix("//")
                .or_else(|| self.0.strip_prefix('#'))
            {
                self.0 = comment
                    .find(['\n', '\r'])
                    .map_or("", |offset| &comment[offset..]);
            } else {
                return Some(());
            }
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > super::types::MAX_DEPTH {
            return None;
        }
        self.whitespace()?;
        match self.0.chars().next()? {
            '{' => self.object(depth + 1),
            '[' => self.array(depth + 1),
            '"' | '\'' => self.quoted().map(Value::String),
            _ => {
                let token = self.literal()?;
                Some(if token.eq_ignore_ascii_case("null") {
                    Value::Null
                } else if token.eq_ignore_ascii_case("true") {
                    Value::Bool(true)
                } else if token.eq_ignore_ascii_case("false") {
                    Value::Bool(false)
                } else {
                    token
                        .parse()
                        .map_or_else(|_| Value::String(token.into()), Value::Number)
                })
            }
        }
    }

    fn literal(&mut self) -> Option<&str> {
        let end = self
            .0
            .find(|ch: char| {
                matches!(
                    ch,
                    ' ' | '\t'
                        | '\r'
                        | '\n'
                        | '\x0c'
                        | '/'
                        | '\\'
                        | ';'
                        | '#'
                        | '='
                        | '{'
                        | '}'
                        | '['
                        | ']'
                        | ':'
                        | ','
                )
            })
            .unwrap_or(self.0.len());
        if end == 0 {
            return None;
        }
        let (token, rest) = self.0.split_at(end);
        self.0 = rest;
        Some(token)
    }

    fn object(&mut self, depth: usize) -> Option<Value> {
        self.take('{');
        self.whitespace()?;
        let mut fields = Map::new();
        if self.take('}') {
            return Some(Value::Object(fields));
        }
        loop {
            self.whitespace()?;
            let name = if self.0.starts_with(['"', '\'']) {
                self.quoted()?
            } else {
                self.literal()?.to_owned()
            };
            self.whitespace()?;
            if self.take('=') {
                self.take('>');
            } else if !self.take(':') {
                return None;
            }
            fields.insert(name, self.value(depth)?);
            self.whitespace()?;
            if self.take('}') {
                return Some(Value::Object(fields));
            }
            if !self.take(',') && !self.take(';') {
                return None;
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        self.take('[');
        self.whitespace()?;
        let mut values = Vec::new();
        if self.take(']') {
            return Some(Value::Array(values));
        }
        loop {
            self.whitespace()?;
            values.push(if self.0.starts_with([',', ';', ']']) {
                Value::Null
            } else {
                self.value(depth)?
            });
            self.whitespace()?;
            if self.take(']') {
                return Some(Value::Array(values));
            }
            if !self.take(',') && !self.take(';') {
                return None;
            }
        }
    }

    fn quoted(&mut self) -> Option<String> {
        let quote = self.char()?;
        let mut result = String::new();
        loop {
            match self.char()? {
                ch if ch == quote => return Some(result),
                '\\' => match self.char()? {
                    quote @ ('"' | '\'' | '\\' | '/' | '\n') => result.push(quote),
                    't' => result.push('\t'),
                    'r' => result.push('\r'),
                    'b' => result.push('\x08'),
                    'f' => result.push('\x0c'),
                    'n' => result.push('\n'),
                    'u' => {
                        let unit = self.utf16_unit()?;
                        if (0xd800..=0xdbff).contains(&unit) {
                            self.0 = self.0.strip_prefix("\\u")?;
                            let pair = [unit, self.utf16_unit()?];
                            result.push_str(&String::from_utf16(&pair).ok()?);
                        } else {
                            result.push(char::from_u32(u32::from(unit))?);
                        }
                    }
                    _ => return None,
                },
                ch => result.push(ch),
            }
        }
    }

    fn utf16_unit(&mut self) -> Option<u16> {
        let unit = u16::from_str_radix(self.0.get(..4)?, 16).ok()?;
        self.0 = &self.0[4..];
        Some(unit)
    }

    fn char(&mut self) -> Option<char> {
        let value = self.0.chars().next()?;
        self.0 = &self.0[value.len_utf8()..];
        Some(value)
    }
}
