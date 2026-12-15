use std::borrow::Cow;

use super::{BlockDataError, BlockSchema, PropertyValue, Result};

pub(super) fn valid_material(id: &str) -> bool {
    let Some((namespace, path)) = id.split_once(':') else {
        return false;
    };
    fn common(c: char) -> bool {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-')
    }
    !namespace.is_empty()
        && namespace.chars().all(common)
        && !path.is_empty()
        && path.chars().all(|c| common(c) || c == '/')
}

pub(super) fn parse(schema: &BlockSchema, input: &str) -> Result<Vec<(usize, PropertyValue)>> {
    let mut reader = Reader {
        remaining: input,
        input_len: input.len(),
    };
    let id = reader.take_while(|c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | ':' | '/' | '.' | '-')
    });
    let (namespace, path) = match id.split_once(':') {
        Some(("", path)) => ("minecraft", path),
        Some(parts) => parts,
        None => ("minecraft", id),
    };
    if schema.material.split_once(':') != Some((namespace, path)) {
        return Err(BlockDataError::InvalidMaterial(id.into()));
    }

    let mut specified = Vec::new();
    if reader.eat('[') {
        reader.skip_whitespace();
        while !reader.eat(']') {
            reader.skip_whitespace();
            let key = reader.string()?;
            let index = schema.index(&key)?;
            let property = &schema.properties[index];
            if specified.iter().any(|&(seen, _)| seen == index) {
                return Err(BlockDataError::DuplicateProperty(property.name));
            }
            reader.skip_whitespace();
            reader.expect('=')?;
            reader.skip_whitespace();
            let text = reader.string()?;
            let value = property
                .kind
                .parse(&text)
                .ok_or_else(|| BlockDataError::InvalidValue {
                    property: property.name,
                    value: text.into_owned(),
                })?;
            specified.push((index, value));
            reader.skip_whitespace();
            if !reader.eat(',') {
                reader.expect(']')?;
                break;
            }
        }
    }

    if !reader.remaining.is_empty() {
        return Err(reader.error());
    }
    Ok(specified)
}

struct Reader<'a> {
    remaining: &'a str,
    input_len: usize,
}

impl<'a> Reader<'a> {
    fn eat(&mut self, ch: char) -> bool {
        if let Some(rest) = self.remaining.strip_prefix(ch) {
            self.remaining = rest;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, ch: char) -> Result<()> {
        self.eat(ch).then_some(()).ok_or_else(|| self.error())
    }

    fn take_while(&mut self, predicate: impl Fn(char) -> bool) -> &'a str {
        let end = self
            .remaining
            .find(|ch| !predicate(ch))
            .unwrap_or(self.remaining.len());
        let (prefix, rest) = self.remaining.split_at(end);
        self.remaining = rest;
        prefix
    }

    fn skip_whitespace(&mut self) {
        // Brigadier uses Character.isWhitespace, which excludes the three no-break spaces.
        self.take_while(|ch| {
            (ch.is_whitespace() && !matches!(ch, '\u{0085}' | '\u{00a0}' | '\u{2007}' | '\u{202f}'))
                || matches!(ch, '\u{001c}'..='\u{001f}')
        });
    }

    fn string(&mut self) -> Result<Cow<'a, str>> {
        let quote = if self.eat('"') {
            '"'
        } else if self.eat('\'') {
            '\''
        } else {
            return Ok(Cow::Borrowed(self.take_while(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '+')
            })));
        };

        let first = self.take_while(|ch| ch != quote && ch != '\\');
        if self.eat(quote) {
            return Ok(Cow::Borrowed(first));
        }
        let mut value = String::from(first);
        while self.eat('\\') {
            if self.eat(quote) {
                value.push(quote);
            } else if self.eat('\\') {
                value.push('\\');
            } else {
                return Err(self.error());
            }
            value.push_str(self.take_while(|ch| ch != quote && ch != '\\'));
            if self.eat(quote) {
                return Ok(Cow::Owned(value));
            }
        }
        Err(self.error())
    }

    fn error(&self) -> BlockDataError {
        BlockDataError::InvalidSyntax {
            offset: self.input_len - self.remaining.len(),
        }
    }
}

pub(super) fn parse_integer(text: &str) -> Option<i32> {
    if text.is_ascii() {
        return text.parse().ok();
    }

    // Integer.parseInt accepts BMP decimal digits in quoted Brigadier tokens.
    const ZEROES: &[u32] = &[
        0x0030, 0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66,
        0x0ce6, 0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946,
        0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0,
        0xa9f0, 0xaa50, 0xabf0, 0xff10,
    ];
    let mut ascii = String::with_capacity(text.len());
    for (index, ch) in text.chars().enumerate() {
        if index == 0 && matches!(ch, '-' | '+') {
            ascii.push(ch);
        } else {
            let digit = ZEROES
                .iter()
                .find_map(|zero| (ch as u32).checked_sub(*zero).filter(|&digit| digit < 10))?;
            ascii.push(char::from(b'0' + digit as u8));
        }
    }
    ascii.parse().ok()
}
