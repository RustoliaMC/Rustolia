//! Bounded parser for the command SNBT embedded in legacy particle strings.

mod number;

use super::{Dynamic as D, MapTag};

fn invalid(reason: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, reason)
}

pub(super) fn parse(input: &str) -> Option<D> {
    if input.len() > 128 * 1024 {
        return None;
    }
    let mut parser = Reader::new(input);
    let value = parser.value(0)?;
    parser.rest.trim().is_empty().then_some(value)
}

pub(super) struct Reader<'a> {
    pub(super) rest: &'a str,
}

impl<'a> Reader<'a> {
    pub(super) fn new(rest: &'a str) -> Self {
        Self { rest }
    }

    pub(super) fn eat(&mut self, c: char) -> bool {
        if let Some(rest) = self.rest.strip_prefix(c) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    pub(super) fn space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn next(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = self.rest.get(c.len_utf8()..)?;
        Some(c)
    }

    pub(super) fn bare(&mut self) -> Option<&'a str> {
        let len = self
            .rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || b"_.+-".contains(c))
            .count();
        if len == 0 {
            return None;
        }
        let (word, rest) = self.rest.split_at(len);
        self.rest = rest;
        Some(word)
    }

    pub(super) fn brigadier_string(&mut self) -> Option<String> {
        if !self.rest.starts_with(['"', '\'']) {
            return Some(self.bare().unwrap_or_default().into());
        }
        self.quoted(false)
    }

    fn quoted(&mut self, snbt: bool) -> Option<String> {
        let quote = self.next()?;
        let mut result = String::new();
        loop {
            let c = self.next()?;
            if c == quote {
                return Some(result);
            }
            if c == '\\' {
                let escape = self.next()?;
                result.push(match escape {
                    '\\' => '\\',
                    c if c == quote || snbt && matches!(c, '"' | '\'') => c,
                    'b' if snbt => '\u{8}',
                    's' if snbt => ' ',
                    'f' if snbt => '\u{c}',
                    'n' if snbt => '\n',
                    'r' if snbt => '\r',
                    't' if snbt => '\t',
                    kind @ ('x' | 'u' | 'U') if snbt => {
                        let width = match kind {
                            'x' => 2,
                            'u' => 4,
                            _ => 8,
                        };
                        let code = u32::from_str_radix(self.rest.get(..width)?, 16).ok()?;
                        self.rest = self.rest.get(width..)?;
                        char::from_u32(code)?
                    }
                    _ => return None,
                });
            } else {
                result.push(c);
            }
        }
    }

    fn value(&mut self, depth: usize) -> Option<D> {
        if depth > 128 {
            return None;
        }
        self.space();
        if self.eat('{') {
            let mut map = MapTag::new();
            while !self.collection_end('}') {
                let key = if self.rest.starts_with(['"', '\'']) {
                    self.quoted(true)?
                } else {
                    self.bare()?.into()
                };
                self.space();
                if key.is_empty() || !self.eat(':') {
                    return None;
                }
                let value = self.value(depth + 1)?;
                map.insert(key, value);
                self.space();
                if self.eat('}') {
                    break;
                }
                if !self.eat(',') {
                    return None;
                }
            }
            return Some(D::Compound(map));
        }
        if self.eat('[') {
            self.space();
            let original = self.rest;
            let width = match self.rest.chars().next() {
                Some('B' | 'I' | 'L') => {
                    let kind = self.next()?;
                    self.space();
                    if self.eat(';') {
                        match kind {
                            'B' => 8,
                            'I' => 32,
                            _ => 64,
                        }
                    } else {
                        self.rest = original;
                        0
                    }
                }
                _ => 0,
            };
            let (mut list, mut array) = (Vec::new(), Vec::new());
            while !self.collection_end(']') {
                if width == 0 {
                    list.push(self.value(depth + 1)?);
                } else {
                    array.push(number::integer(self.bare()?, width).ok()?.0);
                }
                self.space();
                if self.eat(']') {
                    break;
                }
                if !self.eat(',') {
                    return None;
                }
            }
            return Some(match width {
                8 => D::ByteArray(array.into_iter().map(|n| n as i8).collect()),
                32 => D::IntArray(array.into_iter().map(|n| n as i32).collect()),
                64 => D::LongArray(array),
                _ => D::List(list),
            });
        }
        if self.rest.starts_with(['"', '\'']) {
            return self.quoted(true).map(D::String);
        }
        let word = self.bare()?;
        if self.rest.starts_with('(') {
            return self.operation(word, depth);
        }
        match word {
            v if v.eq_ignore_ascii_case("true") => Some(true.into()),
            v if v.eq_ignore_ascii_case("false") => Some(false.into()),
            _ if word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.')) => {
                number::tag(word).ok()
            }
            _ => Some(word.into()),
        }
    }

    fn collection_end(&mut self, c: char) -> bool {
        self.space();
        self.eat(c)
    }

    fn operation(&mut self, word: &str, depth: usize) -> Option<D> {
        self.eat('(');
        let first = self.value(depth + 1)?;
        let result = match word {
            "bool" => D::from(first.as_bool()?),
            "uuid" => {
                let value = first.as_str()?;
                let parts: Vec<_> = value.split('-').collect();
                if parts.iter().map(|p| p.len()).ne([8, 4, 4, 4, 12]) {
                    return None;
                }
                let digits = parts.concat();
                D::IntArray(
                    (0..4)
                        .map(|i| {
                            u32::from_str_radix(digits.get(i * 8..i * 8 + 8)?, 16)
                                .ok()
                                .map(|v| v as i32)
                        })
                        .collect::<Option<Vec<_>>>()?,
                )
            }
            _ => return None,
        };
        self.space();
        self.eat(')').then_some(result)
    }
}
