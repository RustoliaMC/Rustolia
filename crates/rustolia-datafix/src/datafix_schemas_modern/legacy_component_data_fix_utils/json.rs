//! The Gson reader modes used by the legacy converter. UTF-16 preserves Java's
//! key ordering and allows round-tripping isolated surrogate escapes in NBT.

use std::borrow::Cow;
use std::collections::BTreeMap;

const NESTING_LIMIT: u16 = 255;

pub(super) enum Json<'a> {
    Null,
    Boolean(bool),
    Number(&'a [u16]),
    String(Vec<u16>),
    Array(Vec<Self>),
    Object(BTreeMap<Vec<u16>, Self>),
}

impl Json<'_> {
    pub(super) fn primitive_string(&self) -> Option<Cow<'_, [u16]>> {
        match self {
            Self::String(s) => Some(Cow::Borrowed(s)),
            Self::Number(s) => Some(Cow::Borrowed(s)),
            Self::Boolean(b) => Some(Cow::Owned(
                if *b { "true" } else { "false" }.encode_utf16().collect(),
            )),
            _ => None,
        }
    }

    pub(super) fn write(&self, out: &mut Vec<u16>) {
        match self {
            Self::Null => out.extend("null".encode_utf16()),
            Self::Boolean(b) => out.extend(if *b { "true" } else { "false" }.encode_utf16()),
            Self::Number(text) => out.extend(*text),
            Self::String(text) => quote(text, out),
            Self::Array(values) => {
                out.push(u16::from(b'['));
                for (index, value) in values.iter().enumerate() {
                    separator(index, out);
                    value.write(out);
                }
                out.push(u16::from(b']'));
            }
            Self::Object(fields) => {
                out.push(u16::from(b'{'));
                for (index, (name, value)) in fields.iter().enumerate() {
                    separator(index, out);
                    quote(name, out);
                    out.push(u16::from(b':'));
                    value.write(out);
                }
                out.push(u16::from(b'}'));
            }
        }
    }
}

fn separator(index: usize, out: &mut Vec<u16>) {
    if index > 0 {
        out.push(u16::from(b','));
    }
}

pub(super) fn quote(text: &[u16], out: &mut Vec<u16>) {
    out.push(u16::from(b'"'));
    for &unit in text {
        let escaped = match unit {
            8 => "\\b",
            9 => "\\t",
            10 => "\\n",
            12 => "\\f",
            13 => "\\r",
            34 => "\\\"",
            92 => "\\\\",
            0..=31 | 0x2028 | 0x2029 => {
                out.extend(format!("\\u{unit:04x}").encode_utf16());
                continue;
            }
            _ => {
                out.push(unit);
                continue;
            }
        };
        out.extend(escaped.encode_utf16());
    }
    out.push(u16::from(b'"'));
}

pub(super) fn parse(input: &[u16], lenient: bool) -> Option<Json<'_>> {
    let input = input.strip_prefix(&[0xfeff]).unwrap_or(input);
    let mut parser = Parser { input, lenient };
    parser.skip_space()?;
    if lenient {
        let prefix = [41, 93, 125, 39, 10]; // )]}' followed by LF
        if let Some(tail) = parser.input.strip_prefix(&prefix) {
            parser.input = tail;
            parser.skip_space()?;
            if parser.input.is_empty() {
                return None;
            }
        }
    }
    if parser.input.is_empty() {
        return Some(Json::Null);
    }
    let value = parser.value(0)?;
    // Gson skips the end-of-document check for a JSON null. For the lenient
    // entry point it restores the reader mode before inspecting trailing data.
    if !matches!(value, Json::Null) {
        parser.lenient = false;
        parser.skip_space()?;
        if !parser.input.is_empty() {
            return None;
        }
    }
    Some(value)
}

struct Parser<'a> {
    input: &'a [u16],
    lenient: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u16> {
        self.input.first().copied()
    }

    fn take(&mut self) -> Option<u16> {
        let (&unit, tail) = self.input.split_first()?;
        self.input = tail;
        Some(unit)
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.peek() == Some(u16::from(byte)) {
            self.take();
            true
        } else {
            false
        }
    }

    fn skip_space(&mut self) -> Option<()> {
        loop {
            match self.input {
                [9 | 10 | 13 | 32, tail @ ..] => self.input = tail,
                [35, tail @ ..] | [47, 47, tail @ ..] if self.lenient => {
                    let end = tail
                        .iter()
                        .position(|c| matches!(c, 10 | 13))
                        .unwrap_or(tail.len());
                    self.input = &tail[end..];
                }
                [47, 42, tail @ ..] if self.lenient => {
                    let end = tail.windows(2).position(|pair| pair == [42, 47])?;
                    self.input = &tail[end + 2..];
                }
                _ => return Some(()),
            }
        }
    }

    fn value(&mut self, depth: u16) -> Option<Json<'a>> {
        self.skip_space()?;
        match self.peek()? {
            91 if depth < NESTING_LIMIT => {
                self.take();
                self.array(depth + 1).map(Json::Array)
            }
            123 if depth < NESTING_LIMIT => {
                self.take();
                self.object(depth + 1).map(Json::Object)
            }
            quote @ 34 => {
                self.take();
                self.string(quote).map(Json::String)
            }
            quote @ 39 if self.lenient => {
                self.take();
                self.string(quote).map(Json::String)
            }
            _ => self.primitive(),
        }
    }

    fn string(&mut self, quote: u16) -> Option<Vec<u16>> {
        let mut value = Vec::new();
        loop {
            let unit = self.take()?;
            if unit == quote {
                return Some(value);
            }
            value.push(match unit {
                92 => self.escape()?,
                0..=31 if !self.lenient => return None,
                _ => unit,
            });
        }
    }

    fn escape(&mut self) -> Option<u16> {
        Some(match self.take()? {
            117 => {
                let mut value = 0;
                for _ in 0..4 {
                    let unit = self.take()?;
                    let digit = char::from_u32(u32::from(unit))?.to_digit(16)?;
                    value = (value << 4) | digit as u16;
                }
                value
            }
            116 => 9,
            98 => 8,
            110 => 10,
            114 => 13,
            102 => 12,
            unit @ (39 | 10) if self.lenient => unit,
            unit @ (34 | 47 | 92) => unit,
            _ => return None,
        })
    }

    fn literal(&mut self) -> &'a [u16] {
        let length = self
            .input
            .iter()
            .position(|c| {
                matches!(
                    c,
                    9 | 10 | 12 | 13 | 32 | 35 | 44 | 47 | 58 | 59 | 61 | 91 | 92 | 93 | 123 | 125
                )
            })
            .unwrap_or(self.input.len());
        let (token, tail) = self.input.split_at(length);
        self.input = tail;
        token
    }

    fn primitive(&mut self) -> Option<Json<'a>> {
        let text = self.literal();
        if text.is_empty() {
            return None;
        }
        let eq = |word: &str| {
            text.len() == word.len()
                && text.iter().zip(word.bytes()).all(|(&actual, expected)| {
                    actual == u16::from(expected)
                        || (self.lenient && actual == u16::from(expected.to_ascii_uppercase()))
                })
        };
        let token = if eq("null") {
            Json::Null
        } else if eq("true") {
            Json::Boolean(true)
        } else if eq("false") {
            Json::Boolean(false)
        } else if is_number(text) {
            Json::Number(text)
        } else if self.lenient {
            Json::String(text.to_vec())
        } else {
            return None;
        };
        if !self.lenient && matches!(self.peek(), Some(35 | 47 | 59 | 61 | 92)) {
            return None;
        }
        Some(token)
    }

    fn array(&mut self, depth: u16) -> Option<Vec<Json<'a>>> {
        let mut values = Vec::new();
        self.skip_space()?;
        if self.consume(b']') {
            return Some(values);
        }
        loop {
            self.skip_space()?;
            if self.lenient && matches!(self.peek(), Some(44 | 59 | 93)) {
                values.push(Json::Null);
            } else {
                values.push(self.value(depth)?);
            }
            self.skip_space()?;
            if self.consume(b']') {
                return Some(values);
            }
            if !self.consume(b',') && !(self.lenient && self.consume(b';')) {
                return None;
            }
        }
    }

    fn object(&mut self, depth: u16) -> Option<BTreeMap<Vec<u16>, Json<'a>>> {
        let mut fields = BTreeMap::new();
        self.skip_space()?;
        if self.consume(b'}') {
            return Some(fields);
        }
        loop {
            self.skip_space()?;
            let name = match self.peek()? {
                quote @ 34 => {
                    self.take();
                    self.string(quote)?
                }
                quote @ 39 if self.lenient => {
                    self.take();
                    self.string(quote)?
                }
                _ if self.lenient => {
                    let name = self.literal();
                    if name.is_empty() {
                        return None;
                    }
                    name.to_vec()
                }
                _ => return None,
            };
            self.skip_space()?;
            if !self.consume(b':') {
                if !self.lenient || !self.consume(b'=') {
                    return None;
                }
                self.consume(b'>');
            }
            fields.insert(name, self.value(depth)?);
            self.skip_space()?;
            if self.consume(b'}') {
                return Some(fields);
            }
            if !self.consume(b',') && !(self.lenient && self.consume(b';')) {
                return None;
            }
        }
    }
}

fn is_number(text: &[u16]) -> bool {
    // JsonReader recognizes a number only when the entire token fits its buffer.
    if text.len() >= 1024 {
        return false;
    }
    let text = text.strip_prefix(&[45]).unwrap_or(text);
    let [first @ 48..=57, rest @ ..] = text else {
        return false;
    };
    // Gson's leading-zero check uses a wrapping Java long accumulator.
    let mut integer = -i64::from(first - 48);
    let mut rest = rest;
    while let [digit @ 48..=57, tail @ ..] = rest {
        if integer == 0 {
            return false;
        }
        integer = integer.wrapping_mul(10).wrapping_sub(i64::from(digit - 48));
        rest = tail;
    }
    if let Some(fraction) = rest.strip_prefix(&[46]) {
        rest = skip_digits(fraction);
        if rest.len() == fraction.len() {
            return false;
        }
    }
    if let [69 | 101, exponent @ ..] = rest {
        let digits = match exponent {
            [43 | 45, digits @ ..] => digits,
            _ => exponent,
        };
        return !digits.is_empty() && skip_digits(digits).is_empty();
    }
    rest.is_empty()
}

fn skip_digits(input: &[u16]) -> &[u16] {
    let count = input
        .iter()
        .take_while(|&&unit| (48..=57).contains(&unit))
        .count();
    &input[count..]
}
