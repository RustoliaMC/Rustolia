//! The JSON representation used by legacy text and buffet generator options.
use super::{MapTag, NbtValue};
use std::{collections::BTreeMap, fmt::Write};

pub(super) fn rewrite(data: &mut MapTag, key: &str, edit: fn(&str) -> String) {
    if let Some(value) = data.get_mut(key)
        && let Some(old) = value.as_str()
    {
        *value = edit(old).into();
    }
}

pub(super) fn rewrite_list(data: &mut MapTag, key: &str, edit: fn(&str) -> String) {
    if let Some(list) = data.list_mut(key)
        && list.iter().all(|tag| tag.as_str().is_some())
    {
        for value in list {
            if let Some(old) = value.as_str() {
                *value = edit(old).into();
            }
        }
    }
}

pub(super) fn plain(input: &str) -> String {
    let mut out = String::from("{\"text\":");
    quote(input, &mut out);
    out.push('}');
    out
}

pub(super) fn lenient(input: &str) -> String {
    if input.is_empty() || input == "null" {
        return plain("");
    }
    if matches!(
        (input.as_bytes().first(), input.as_bytes().last()),
        (Some(b'"'), Some(b'"')) | (Some(b'{'), Some(b'}')) | (Some(b'['), Some(b']'))
    ) && let Some(value) = parse(input)
    {
        if let Json::String(text) = value {
            return plain(&text);
        }
        let mut out = String::new();
        value.write(&mut out);
        return out;
    }
    plain(input)
}

fn quote(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\u{0}'..='\u{1f}' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

enum Json {
    Null,
    Boolean(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Boolean(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Number(value) => out.push_str(value),
            Self::String(value) => quote(value, out),
            Self::Array(values) => {
                out.push('[');
                for (i, value) in values.iter().enumerate() {
                    if i != 0 {
                        out.push(',');
                    }
                    value.write(out);
                }
                out.push(']');
            }
            Self::Object(values) => {
                out.push('{');
                for (i, (key, value)) in values.iter().enumerate() {
                    if i != 0 {
                        out.push(',');
                    }
                    quote(key, out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }

    fn into_tag(self, json: bool) -> Option<NbtValue> {
        Some(match self {
            Self::Null => return None,
            Self::Boolean(value) if json => NbtValue::Boolean(value),
            Self::Boolean(value) => value.into(),
            Self::Number(value) if json => NbtValue::JsonNumber(value),
            Self::Number(value) => {
                if let Some(n) = exact_i64(&value) {
                    if let Ok(n) = i8::try_from(n) {
                        n.into()
                    } else if let Ok(n) = i16::try_from(n) {
                        n.into()
                    } else if let Ok(n) = i32::try_from(n) {
                        n.into()
                    } else {
                        n.into()
                    }
                } else {
                    // Canvas's boxed Float/Double conditional promotes both operands
                    // to double in JsonTypeUtil.convertBDToGeneric.
                    value.parse::<f64>().ok()?.into()
                }
            }
            Self::String(value) => value.into(),
            Self::Array(values) => values
                .into_iter()
                .filter_map(|value| value.into_tag(json))
                .collect::<Vec<_>>()
                .into(),
            Self::Object(values) => values
                .into_iter()
                .filter_map(|(key, value)| Some((key, value.into_tag(json)?)))
                .collect::<MapTag>()
                .into(),
        })
    }
}

pub(super) fn json_tag(input: &str, json: bool) -> Option<NbtValue> {
    parse(input)?.into_tag(json)
}

fn exact_i64(s: &str) -> Option<i64> {
    if let Ok(number) = s.parse() {
        return Some(number);
    }
    let (negative, s) = s
        .strip_prefix('-')
        .map_or((false, s), |value| (true, value));
    let (mantissa, exponent) = match s.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    let shift = i64::from(exponent) - i64::try_from(fraction.len()).ok()?;
    let magnitude = if shift < 0 {
        let split = digits.len().checked_sub(usize::try_from(-shift).ok()?)?;
        if !digits[split..].bytes().all(|b| b == b'0') {
            return None;
        }
        digits[..split].parse::<i128>().ok()?
    } else {
        let factor = 10i128.checked_pow(u32::try_from(shift).ok()?)?;
        digits.parse::<i128>().ok()?.checked_mul(factor)?
    };
    i64::try_from(if negative { -magnitude } else { magnitude }).ok()
}

fn parse(input: &str) -> Option<Json> {
    let mut parser = Parser(input);
    let value = parser.value(0)?;
    parser.peek().is_none().then_some(value)
}

struct Parser<'a>(&'a str);

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        self.0 = self.0.trim_start();
        self.0.chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.0.chars().next()?;
        self.0 = &self.0[c.len_utf8()..];
        Some(c)
    }

    fn consume(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.next();
            true
        } else {
            false
        }
    }

    fn token(&mut self) -> Option<&str> {
        let end = self
            .0
            .find(|c: char| c.is_whitespace() || ",:{}[]".contains(c))
            .unwrap_or(self.0.len());
        if end == 0 {
            return None;
        }
        let token = &self.0[..end];
        self.0 = &self.0[end..];
        Some(token)
    }

    fn hex(&mut self) -> Option<u32> {
        let n = u32::from_str_radix(self.0.get(..4)?, 16).ok()?;
        self.0 = &self.0[4..];
        Some(n)
    }

    fn quoted(&mut self) -> Option<String> {
        let delimiter = self.next()?;
        let mut text = String::new();
        loop {
            let c = self.next()?;
            if c == delimiter {
                return Some(text);
            }
            let c = if c == '\\' {
                match self.next()? {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'u' => {
                        let first = self.hex()?;
                        if (0xd800..=0xdbff).contains(&first) {
                            self.0 = self.0.strip_prefix("\\u")?;
                            let second = self.hex()?;
                            if !(0xdc00..=0xdfff).contains(&second) {
                                return None;
                            }
                            char::from_u32(0x10000 + ((first - 0xd800) << 10) + second - 0xdc00)?
                        } else {
                            char::from_u32(first)?
                        }
                    }
                    c @ ('"' | '\'' | '\\' | '/' | '\n') => c,
                    _ => return None,
                }
            } else {
                c
            };
            text.push(c);
        }
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth >= 128 {
            return None;
        }
        match self.peek()? {
            '{' => {
                self.next();
                let mut map = BTreeMap::new();
                if !self.consume('}') {
                    loop {
                        let key = match self.peek()? {
                            '"' | '\'' => self.quoted()?,
                            _ => self.token()?.to_owned(),
                        };
                        if !self.consume(':') {
                            return None;
                        }
                        map.insert(key, self.value(depth + 1)?);
                        if self.consume('}') {
                            break;
                        }
                        if !self.consume(',') {
                            return None;
                        }
                    }
                }
                Some(Json::Object(map))
            }
            '[' => {
                self.next();
                let mut list = Vec::new();
                if !self.consume(']') {
                    loop {
                        let value = if matches!(self.peek(), Some(',' | ']')) {
                            Json::Null
                        } else {
                            self.value(depth + 1)?
                        };
                        list.push(value);
                        if self.consume(']') {
                            break;
                        }
                        if !self.consume(',') {
                            return None;
                        }
                    }
                }
                Some(Json::Array(list))
            }
            '"' | '\'' => Some(Json::String(self.quoted()?)),
            _ => {
                let token = self.token()?;
                Some(match token {
                    "null" => Json::Null,
                    "true" => Json::Boolean(true),
                    "false" => Json::Boolean(false),
                    _ if token.parse::<f64>().is_ok_and(f64::is_finite) => {
                        Json::Number(token.into())
                    }
                    _ => Json::String(token.into()),
                })
            }
        }
    }
}
