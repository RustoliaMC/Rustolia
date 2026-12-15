//! Brigadier character classes, token boundaries and syntax error context.

use super::Result;
use std::{error::Error, fmt, str::FromStr};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyntaxError {
    pub key: &'static str,
    pub arguments: Vec<String>,
    /// Java UTF-16 cursor, when the exception was created with reader context.
    pub cursor: Option<usize>,
    pub input: Option<String>,
}

impl SyntaxError {
    pub fn plain(key: &'static str, arguments: Vec<String>) -> Self {
        Self {
            key,
            arguments,
            cursor: None,
            input: None,
        }
    }

    pub fn context(&self) -> Option<String> {
        let cursor = self.cursor?;
        let input = self.input.as_ref()?.encode_utf16().collect::<Vec<_>>();
        let start = cursor.saturating_sub(10);
        let prefix = if start > 0 { "..." } else { "" };
        Some(format!(
            "{prefix}{}<--[HERE]",
            String::from_utf16_lossy(&input[start..cursor])
        ))
    }

    pub fn message(&self) -> String {
        super::reader::messages::render(self.key, &self.arguments)
    }
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())?;
        if let (Some(cursor), Some(context)) = (self.cursor, self.context()) {
            write!(f, " at position {cursor}: {context}")?;
        }
        Ok(())
    }
}

impl Error for SyntaxError {}

mod messages;

#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    input: &'a str,
    offset: usize,
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a str) -> Self {
        Self { input, offset: 0 }
    }

    pub fn input(&self) -> &'a str {
        self.input
    }

    /// Byte offset for slicing and resetting this UTF-8 input.
    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn cursor(&self) -> usize {
        self.input[..self.offset].encode_utf16().count()
    }

    pub fn reset(&mut self, offset: usize) {
        assert!(self.input.is_char_boundary(offset));
        self.offset = offset;
    }

    pub fn remaining(&self) -> &'a str {
        &self.input[self.offset..]
    }

    pub fn peek(&self) -> Option<char> {
        self.remaining().chars().next()
    }

    pub fn read(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.offset += ch.len_utf8();
        Some(ch)
    }

    pub fn eat(&mut self, ch: char) -> bool {
        if self.peek() != Some(ch) {
            return false;
        }
        self.offset += ch.len_utf8();
        true
    }

    pub fn expect(&mut self, ch: char) -> Result<()> {
        if self.eat(ch) {
            Ok(())
        } else {
            Err(self.error("reader.expected_symbol", vec![ch.to_string()]))
        }
    }

    pub fn take_while(&mut self, test: impl Fn(char) -> bool) -> &'a str {
        let start = self.offset;
        while self.peek().is_some_and(&test) {
            self.read();
        }
        &self.input[start..self.offset]
    }

    pub fn skip_whitespace(&mut self) {
        self.take_while(|ch| {
            matches!(ch, '\u{0009}'..='\u{000d}' | '\u{001c}'..='\u{0020}'
            | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}'
            | '\u{2028}' | '\u{2029}' | '\u{205f}' | '\u{3000}')
        });
    }

    pub fn read_unquoted(&mut self) -> &'a str {
        self.take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '+'))
    }

    pub fn read_string(&mut self) -> Result<String> {
        if matches!(self.peek(), Some('\'' | '"')) {
            self.read_quoted()
        } else {
            Ok(self.read_unquoted().into())
        }
    }

    pub fn read_quoted(&mut self) -> Result<String> {
        let Some(quote) = self.peek() else {
            return Ok(String::new());
        };
        if !matches!(quote, '\'' | '"') {
            return Err(self.error("reader.expected_start", vec![]));
        }
        self.read();
        let mut result = String::new();
        while let Some(ch) = self.read() {
            if ch == quote {
                return Ok(result);
            }
            if ch == '\\' {
                let before = self.offset;
                let Some(escaped) = self.read() else { break };
                if escaped != quote && escaped != '\\' {
                    self.reset(before);
                    return Err(self.error("reader.invalid_escape", vec![escaped.to_string()]));
                }
                result.push(escaped);
            } else {
                result.push(ch);
            }
        }
        Err(self.error("reader.expected_end", vec![]))
    }

    pub fn read_bool(&mut self) -> Result<bool> {
        let start = self.offset;
        let value = self.read_string()?;
        match value.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            "" => Err(self.error("reader.expected_bool", vec![])),
            _ => {
                self.reset(start);
                Err(self.error("reader.invalid_bool", vec![value]))
            }
        }
    }

    pub fn read_int(&mut self) -> Result<i32> {
        self.number("reader.expected_int", "reader.invalid_int")
    }

    pub fn read_long(&mut self) -> Result<i64> {
        self.number("reader.expected_long", "reader.invalid_long")
    }

    pub fn read_float(&mut self) -> Result<f32> {
        self.number("reader.expected_float", "reader.invalid_float")
    }

    pub fn read_double(&mut self) -> Result<f64> {
        self.number("reader.expected_double", "reader.invalid_double")
    }

    fn number<T: FromStr>(&mut self, expected: &'static str, invalid: &'static str) -> Result<T> {
        let start = self.offset;
        let number = self.take_while(|ch| ch.is_ascii_digit() || matches!(ch, '.' | '-'));
        if number.is_empty() {
            return Err(self.error(expected, vec![]));
        }
        number.parse().map_err(|_| {
            self.reset(start);
            self.error(invalid, vec![number.into()])
        })
    }

    pub fn error(&self, key: &'static str, arguments: Vec<String>) -> SyntaxError {
        SyntaxError {
            key,
            arguments,
            cursor: Some(self.cursor()),
            input: Some(self.input.into()),
        }
    }
}
