//! Command SNBT. Accept complete compounds within explicit text, value and
//! nesting limits. Unsupported operations or escapes fail the whole input.
#[cfg(test)]
mod comparison;
mod number;
mod pretty;

use super::{Compound, NbtString, Tag};
pub use pretty::pretty;
use std::io;

const MAX_VALUES: usize = 32_768;
const MAX_DEPTH: usize = 64;

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn plain(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'+' | b'-')
}

/// Parse a complete compound argument (at most 128 KiB, 32,768 values,
/// 64 nested collections). Reject strings that could not be saved.
pub fn compound(input: &str) -> io::Result<Compound> {
    if input.len() > 128 * 1024 {
        return Err(invalid("SNBT input too large"));
    }
    let mut parser = Parser {
        rest: input,
        left: MAX_VALUES,
    };
    if !parser.eat('{') {
        return Err(invalid("expected SNBT compound"));
    }
    let result = parser.map(1)?;
    if !parser.rest.trim().is_empty() {
        return Err(invalid("trailing data after SNBT compound"));
    }
    Ok(result)
}

/// NbtTagArgument accepts a single value of any type, including scalars.
pub(crate) fn value(input: &str) -> io::Result<Tag> {
    let (value, rest) = prefix(input)?;
    if !rest.trim().is_empty() {
        return Err(invalid("trailing data after SNBT value"));
    }
    Ok(value)
}

/// ItemParser needs the cursor immediately after a component's SNBT value.
/// Delimiters inside strings, lists and maps belong to this parser.
pub(crate) fn prefix(input: &str) -> io::Result<(Tag, &str)> {
    if input.len() > 128 * 1024 {
        return Err(invalid("SNBT input too large"));
    }
    let mut parser = Parser {
        rest: input,
        left: MAX_VALUES,
    };
    let value = parser.value(0)?;
    Ok((value, parser.rest))
}

struct Parser<'a> {
    rest: &'a str,
    left: usize,
}

impl<'a> Parser<'a> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, token: char) -> bool {
        self.space();
        if let Some(next) = self.rest.strip_prefix(token) {
            self.rest = next;
            true
        } else {
            false
        }
    }

    fn bare(&mut self) -> io::Result<&'a str> {
        let len = self.rest.bytes().take_while(|&b| plain(b)).count();
        if len == 0 || len > u16::MAX as usize {
            return Err(invalid("expected SNBT token"));
        }
        let (word, next) = self.rest.split_at(len);
        self.rest = next;
        Ok(word)
    }

    fn next(&mut self) -> io::Result<char> {
        let mut chars = self.rest.chars();
        let value = chars
            .next()
            .ok_or_else(|| invalid("unterminated SNBT string"))?;
        self.rest = chars.as_str();
        Ok(value)
    }

    fn string(&mut self) -> io::Result<NbtString> {
        self.space();
        if !self.rest.starts_with(['"', '\'']) {
            return Ok(self.bare()?.into());
        }
        let quote = self.next()?;
        let mut units = Vec::new();
        loop {
            let mut c = self.next()?;
            if c == quote {
                break;
            }
            if c == '\\' {
                c = match self.next()? {
                    c @ ('"' | '\'' | '\\') => c,
                    'b' => '\u{8}',
                    't' => '\t',
                    'n' => '\n',
                    'f' => '\u{c}',
                    'r' => '\r',
                    kind @ ('x' | 'u' | 'U') => {
                        let len = match kind {
                            'x' => 2,
                            'u' => 4,
                            _ => 8,
                        };
                        let mut code = 0;
                        for _ in 0..len {
                            let digit = self
                                .next()?
                                .to_digit(16)
                                .ok_or_else(|| invalid("invalid SNBT hex escape"))?;
                            code = code * 16 + digit;
                        }
                        if code <= 0xffff {
                            units.push(code as u16);
                            continue;
                        }
                        char::from_u32(code).ok_or_else(|| invalid("invalid SNBT code point"))?
                    }
                    _ => return Err(invalid("unsupported SNBT escape")),
                };
            }
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
        let value = NbtString::from_utf16(&units);
        value
            .write(&mut Vec::new(), false)
            .map_err(|_| invalid("SNBT string too long"))?;
        Ok(value)
    }

    fn count(&mut self) -> io::Result<()> {
        self.left = self
            .left
            .checked_sub(1)
            .ok_or_else(|| invalid("too many SNBT values"))?;
        Ok(())
    }

    fn map(&mut self, depth: usize) -> io::Result<Compound> {
        let mut result = Compound::new();
        while !self.eat('}') {
            let key = self.string()?;
            if key.as_utf16().is_empty() || !self.eat(':') {
                return Err(invalid("expected SNBT key and colon"));
            }
            result.insert(key, self.value(depth)?);
            if !self.eat(',') && !self.rest.starts_with('}') {
                return Err(invalid("expected comma or end of compound"));
            }
        }
        Ok(result)
    }

    fn list(&mut self, depth: usize) -> io::Result<Tag> {
        self.space();
        let original = self.rest;
        let kind = if self.eat('B') {
            8
        } else if self.eat('I') {
            32
        } else if self.eat('L') {
            64
        } else {
            0
        };
        let mut result = if kind > 0 && self.eat(';') {
            match kind {
                8 => Tag::ByteArray(Vec::new()),
                32 => Tag::IntArray(Vec::new()),
                _ => Tag::LongArray(Vec::new()),
            }
        } else {
            self.rest = original;
            Tag::List(Vec::new())
        };
        while !self.eat(']') {
            if let Tag::List(entries) = &mut result {
                entries.push(self.value(depth)?);
            } else {
                self.count()?;
                let n = number::integer(self.bare()?, kind)?.0;
                match &mut result {
                    Tag::ByteArray(v) => v.push(n as u8),
                    Tag::IntArray(v) => v.push(n as i32),
                    Tag::LongArray(v) => v.push(n),
                    _ => unreachable!(),
                }
            }
            if !self.eat(',') && !self.rest.starts_with(']') {
                return Err(invalid("expected comma or end of list"));
            }
        }
        Ok(result)
    }

    fn value(&mut self, depth: usize) -> io::Result<Tag> {
        self.count()?;
        self.space();
        if depth >= MAX_DEPTH && self.rest.starts_with(['{', '[']) {
            return Err(invalid("SNBT nesting too deep"));
        }
        if self.eat('{') {
            return Ok(Tag::Compound(self.map(depth + 1)?));
        }
        if self.eat('[') {
            return self.list(depth + 1);
        }
        if self.rest.starts_with(['"', '\'']) {
            return Ok(Tag::String(self.string()?));
        }
        let word = self.bare()?;
        if matches!(word.as_bytes()[0], b'+' | b'-' | b'.' | b'0'..=b'9') {
            return number::tag(word);
        }
        if word.eq_ignore_ascii_case("true") || word.eq_ignore_ascii_case("false") {
            return Ok(Tag::Byte(i8::from(word.eq_ignore_ascii_case("true"))));
        }
        Ok(Tag::String(word.into()))
    }
}
