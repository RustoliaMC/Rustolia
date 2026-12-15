//! Gson's lenient event-log reader accepts multiple top-level JSON values.

use serde_json::{Map, Value};
use std::{
    collections::VecDeque,
    io::{self, BufReader, Read},
};

pub(super) struct JsonValues<R> {
    reader: BufReader<R>,
    pending: VecDeque<u8>,
    started: bool,
}

impl<R: Read> JsonValues<R> {
    pub(super) fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            pending: VecDeque::new(),
            started: false,
        }
    }

    pub(super) fn read_next(&mut self) -> io::Result<Option<Value>> {
        if !self.started {
            if self.prefix(b"\xef\xbb\xbf")? {
                self.pending.drain(..3);
            }
            self.skip_space()?;
            if self.prefix(b")]}'\n")? {
                self.pending.drain(..5);
            }
        }
        self.skip_space()?;
        if self.peek(0)?.is_none() {
            return Ok(None);
        }
        self.started = true;
        self.value(0).map(Some)
    }

    fn peek(&mut self, index: usize) -> io::Result<Option<u8>> {
        while self.pending.len() <= index {
            let mut byte = [0];
            match self.reader.read(&mut byte) {
                Ok(0) => break,
                Ok(_) => self.pending.push_back(byte[0]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(self.pending.get(index).copied())
    }

    fn next(&mut self) -> io::Result<u8> {
        self.peek(0)?;
        self.pending
            .pop_front()
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "Truncated JSON event"))
    }

    fn prefix(&mut self, prefix: &[u8]) -> io::Result<bool> {
        for (index, &byte) in prefix.iter().enumerate() {
            if self.peek(index)? != Some(byte) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn skip_space(&mut self) -> io::Result<()> {
        loop {
            match self.peek(0)? {
                Some(b' ' | b'\n' | b'\r' | b'\t') => {
                    self.next()?;
                }
                Some(b'#') => self.skip_line()?,
                Some(b'/') => match self.peek(1)? {
                    Some(b'/') => self.skip_line()?,
                    Some(b'*') => {
                        self.pending.drain(..2);
                        while !self.prefix(b"*/")? {
                            self.next()?;
                        }
                        self.pending.drain(..2);
                    }
                    _ => return Ok(()),
                },
                _ => return Ok(()),
            }
        }
    }

    fn skip_line(&mut self) -> io::Result<()> {
        while self
            .peek(0)?
            .is_some_and(|byte| !matches!(byte, b'\n' | b'\r'))
        {
            self.next()?;
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> io::Result<Value> {
        self.skip_space()?;
        match self.peek(0)? {
            Some(b'{' | b'[') if depth == 255 => Err(invalid("JSON event nesting exceeds limit")),
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"' | b'\'') => self.quoted().map(Value::String),
            Some(_) => {
                let literal = self.literal()?;
                if literal.eq_ignore_ascii_case("null") {
                    Ok(Value::Null)
                } else if literal.eq_ignore_ascii_case("true") {
                    Ok(Value::Bool(true))
                } else if literal.eq_ignore_ascii_case("false") {
                    Ok(Value::Bool(false))
                } else if let Ok(number) = literal.parse::<serde_json::Number>() {
                    Ok(Value::Number(number))
                } else {
                    Ok(Value::String(literal))
                }
            }
            None => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Missing JSON event value",
            )),
        }
    }

    fn object(&mut self, depth: usize) -> io::Result<Value> {
        self.next()?;
        self.skip_space()?;
        let mut fields = Map::new();
        if self.peek(0)? == Some(b'}') {
            self.next()?;
            return Ok(Value::Object(fields));
        }
        loop {
            self.skip_space()?;
            let name = match self.peek(0)? {
                Some(b'"' | b'\'') => self.quoted()?,
                _ => self.literal()?,
            };
            self.skip_space()?;
            match self.next()? {
                b':' => {}
                b'=' => {
                    if self.peek(0)? == Some(b'>') {
                        self.next()?;
                    }
                }
                _ => return Err(invalid("Expected JSON event field separator")),
            }
            fields.insert(name, self.value(depth)?);
            self.skip_space()?;
            match self.next()? {
                b'}' => return Ok(Value::Object(fields)),
                b',' | b';' => {}
                _ => return Err(invalid("Expected JSON event object separator")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> io::Result<Value> {
        self.next()?;
        self.skip_space()?;
        let mut values = Vec::new();
        if self.peek(0)? == Some(b']') {
            self.next()?;
            return Ok(Value::Array(values));
        }
        loop {
            self.skip_space()?;
            let value = match self.peek(0)? {
                Some(b',' | b';' | b']') => Value::Null,
                _ => self.value(depth)?,
            };
            values.push(value);
            self.skip_space()?;
            match self.next()? {
                b']' => return Ok(Value::Array(values)),
                b',' | b';' => {}
                _ => return Err(invalid("Expected JSON event array separator")),
            }
        }
    }

    fn literal(&mut self) -> io::Result<String> {
        let mut bytes = Vec::new();
        while self.peek(0)?.is_some_and(|byte| {
            !matches!(
                byte,
                b' ' | b'\t'
                    | b'\r'
                    | b'\n'
                    | 12
                    | b'{'
                    | b'}'
                    | b'['
                    | b']'
                    | b':'
                    | b','
                    | b';'
                    | b'='
                    | b'#'
                    | b'/'
                    | b'\\',
            )
        }) {
            bytes.push(self.next()?);
        }
        if bytes.is_empty() {
            return Err(invalid("Expected JSON event literal"));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn quoted(&mut self) -> io::Result<String> {
        let quote = self.next()?;
        let mut text = Vec::new();
        let mut raw = Vec::new();
        loop {
            let byte = self.next()?;
            if byte == quote || byte == b'\\' {
                text.extend(String::from_utf8_lossy(&raw).encode_utf16());
                raw.clear();
                if byte == quote {
                    return Ok(String::from_utf16_lossy(&text));
                }
                match self.next()? {
                    b'u' => {
                        let mut value = 0u16;
                        for _ in 0..4 {
                            let digit = char::from(self.next()?)
                                .to_digit(16)
                                .ok_or_else(|| invalid("Invalid JSON event Unicode escape"))?;
                            value = value * 16 + digit as u16;
                        }
                        text.push(value);
                    }
                    b't' => text.push(9),
                    b'b' => text.push(8),
                    b'n' | b'\n' => text.push(10),
                    b'r' => text.push(13),
                    b'f' => text.push(12),
                    escaped @ (b'\'' | b'"' | b'\\' | b'/') => text.push(u16::from(escaped)),
                    _ => return Err(invalid("Invalid JSON event escape")),
                }
            } else {
                raw.push(byte);
            }
        }
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
