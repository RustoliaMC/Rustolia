//! Text decoders for legacy hover payloads and trial-spawner configurations.
use super::*;

pub(super) fn json(input: &str) -> Option<NbtValue> {
    if input.trim().is_empty() {
        Some(NbtValue::End)
    } else {
        Parser {
            rest: input,
            snbt: false,
        }
        .parse()
    }
}

pub(super) fn snbt(input: &str) -> Option<MapTag> {
    match (Parser {
        rest: input,
        snbt: true,
    })
    .parse()?
    {
        NbtValue::Compound(map) => Some(map),
        _ => None,
    }
}

pub(super) fn particle_properties(input: &str) -> Option<MapTag> {
    let mut parser = Parser {
        rest: input,
        snbt: true,
    };
    parser.consume('[').then_some(())?;
    let mut properties = MapTag::new();
    if !parser.consume(']') {
        loop {
            let key = parser.brigadier_string()?;
            parser.consume('=').then_some(())?;
            let value = parser.brigadier_string()?;
            properties.set(key, value);
            if parser.consume(']') {
                break;
            }
            parser.consume(',').then_some(())?;
        }
    }
    Some(properties)
}

struct Parser<'a> {
    rest: &'a str,
    snbt: bool,
}

impl<'a> Parser<'a> {
    fn parse(mut self) -> Option<NbtValue> {
        let value = self.value(0)?;
        self.rest.trim_start().is_empty().then_some(value)
    }

    fn peek(&mut self) -> Option<char> {
        self.rest = self.rest.trim_start();
        self.rest.chars().next()
    }

    fn consume(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.rest = &self.rest[c.len_utf8()..];
            true
        } else {
            false
        }
    }

    fn char(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    fn quoted(&mut self) -> Option<String> {
        let delimiter = self.char()?;
        let mut s = String::new();
        loop {
            match self.char()? {
                c if c == delimiter => return Some(s),
                '\\' => {
                    let escaped = self.char()?;
                    let c = match escaped {
                        c if c == delimiter || c == '\\' => c,
                        '/' if !self.snbt => '/',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '\'' | '"' if self.snbt => escaped,
                        's' if self.snbt => ' ',
                        'x' if self.snbt => char::from_u32(self.hex(2)?)?,
                        'U' if self.snbt => char::from_u32(self.hex(8)?)?,
                        'u' => {
                            let first = self.hex(4)?;
                            let code = if (0xd800..=0xdbff).contains(&first) {
                                self.rest = self.rest.strip_prefix("\\u")?;
                                let second = self.hex(4)?;
                                if !(0xdc00..=0xdfff).contains(&second) {
                                    return None;
                                }
                                0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                            } else {
                                first
                            };
                            char::from_u32(code)?
                        }
                        _ => return None,
                    };
                    s.push(c);
                }
                c if c.is_control() && !self.snbt => return None,
                c => s.push(c),
            }
        }
    }

    fn brigadier_string(&mut self) -> Option<String> {
        if matches!(self.peek(), Some('"' | '\'')) {
            return self.quoted();
        }
        let end = self
            .rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || "_-.+".contains(c)))
            .unwrap_or(self.rest.len());
        let raw = self.rest[..end].to_owned();
        self.rest = &self.rest[end..];
        Some(raw)
    }

    fn hex(&mut self, digits: usize) -> Option<u32> {
        let raw = self.rest.get(..digits)?;
        let n = u32::from_str_radix(raw, 16).ok()?;
        self.rest = &self.rest[digits..];
        Some(n)
    }

    fn token(&mut self, key: bool) -> Option<&'a str> {
        self.peek()?;
        let end = self
            .rest
            .find(|c: char| {
                c.is_whitespace()
                    || ",]}[{".contains(c)
                    || self.snbt && "()".contains(c)
                    || key && c == ':'
            })
            .unwrap_or(self.rest.len());
        (end > 0).then_some(())?;
        let raw = &self.rest[..end];
        self.rest = &self.rest[end..];
        Some(raw)
    }

    fn value(&mut self, depth: usize) -> Option<NbtValue> {
        if depth >= 256 {
            return None;
        }
        match self.peek()? {
            '{' => {
                self.consume('{');
                let mut map = MapTag::new();
                if !self.consume('}') {
                    loop {
                        let key = match self.peek()? {
                            '"' => self.quoted()?,
                            '\'' if self.snbt => self.quoted()?,
                            _ => self.token(true)?.to_owned(),
                        };
                        self.consume(':').then_some(())?;
                        let value = self.value(depth + 1)?;
                        if value != NbtValue::End {
                            map.set(key, value);
                        }
                        if self.consume('}') {
                            break;
                        }
                        self.consume(',').then_some(())?;
                        if self.snbt && self.consume('}') {
                            break;
                        }
                    }
                }
                Some(map.into())
            }
            '[' => {
                self.consume('[');
                self.peek()?;
                let array_type = if self.snbt {
                    ["B;", "I;", "L;"]
                        .into_iter()
                        .find(|p| self.rest.starts_with(p))
                } else {
                    None
                };
                let width = match array_type {
                    Some("B;") => 8,
                    Some("I;") => 32,
                    Some("L;") => 64,
                    _ => 0,
                };
                if width != 0 {
                    self.rest = &self.rest[2..];
                }
                let mut list = Vec::new();
                if !self.consume(']') {
                    loop {
                        let value = if width == 0 {
                            self.value(depth + 1)?
                        } else {
                            snbt_integer(self.token(false)?, Some(width))?
                        };
                        if value != NbtValue::End {
                            list.push(value);
                        }
                        if self.consume(']') {
                            break;
                        }
                        self.consume(',').then_some(())?;
                        if self.snbt && self.consume(']') {
                            break;
                        }
                    }
                }
                match array_type {
                    Some("B;") => Some(NbtValue::ByteArray(
                        list.into_iter()
                            .map(|v| match v {
                                NbtValue::Byte(n) => Some(n as u8),
                                _ => None,
                            })
                            .collect::<Option<_>>()?,
                    )),
                    Some("I;") => Some(NbtValue::IntArray(
                        list.into_iter()
                            .map(|v| match v {
                                NbtValue::Int(n) => Some(n),
                                NbtValue::Short(n) => Some(i32::from(n)),
                                NbtValue::Byte(n) => Some(i32::from(n)),
                                _ => None,
                            })
                            .collect::<Option<_>>()?,
                    )),
                    Some("L;") => Some(NbtValue::LongArray(
                        list.into_iter()
                            .map(|v| match v {
                                NbtValue::Long(n) => Some(n),
                                NbtValue::Int(n) => Some(i64::from(n)),
                                NbtValue::Short(n) => Some(i64::from(n)),
                                NbtValue::Byte(n) => Some(i64::from(n)),
                                _ => None,
                            })
                            .collect::<Option<_>>()?,
                    )),
                    _ => Some(list.into()),
                }
            }
            '"' | '\'' => self.quoted().map(NbtValue::from),
            _ => {
                let token = self.token(false)?;
                if !self.snbt {
                    return Some(json_scalar(token));
                }
                if self.consume('(') {
                    let argument = self.value(depth + 1)?;
                    self.consume(',');
                    self.consume(')').then_some(())?;
                    match token {
                        "bool" => Some((argument.as_f64()? != 0.0).into()),
                        "uuid" => Some(uuid_array(argument.as_str()?)?.into()),
                        _ => None,
                    }
                } else {
                    snbt_scalar(token)
                }
            }
        }
    }
}

fn snbt_scalar(s: &str) -> Option<NbtValue> {
    if s.eq_ignore_ascii_case("true") {
        return Some(true.into());
    }
    if s.eq_ignore_ascii_case("false") {
        return Some(false.into());
    }
    if !s.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) {
        return s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
            .then(|| s.into());
    }
    if let Some(integer) = snbt_integer(s, None) {
        return Some(integer);
    }
    let numeric = s.replace('_', "");
    if let Some(raw) = numeric.strip_suffix(['f', 'F']) {
        return raw
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .map(NbtValue::from);
    }
    if let Some(raw) = numeric.strip_suffix(['d', 'D']) {
        return raw
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(NbtValue::from);
    }
    if numeric.contains(['.', 'e', 'E']) {
        numeric
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(NbtValue::from)
    } else {
        None
    }
}

fn snbt_integer(raw: &str, array_width: Option<u32>) -> Option<NbtValue> {
    let negative = raw.starts_with('-');
    let digits = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    let (digits, radix) = if let Some(digits) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (digits, 16)
    } else if let Some(digits) = digits
        .strip_prefix("0b")
        .or_else(|| digits.strip_prefix("0B"))
        .filter(|d| d.starts_with(['0', '1']))
    {
        (digits, 2)
    } else {
        (digits, 10)
    };
    let split = digits
        .find(|c: char| c != '_' && !c.is_digit(radix))
        .unwrap_or(digits.len());
    let (digits, suffix) = digits.split_at(split);
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || radix == 10 && digits.len() > 1 && digits.starts_with('0')
    {
        return None;
    }
    let suffix = suffix.to_ascii_lowercase();
    let signed = match suffix.as_bytes() {
        [b'u', _] => false,
        [b's', _] => true,
        _ => radix == 10,
    };
    let width = match suffix.as_str() {
        "" => array_width.unwrap_or(32),
        "b" | "ub" | "sb" => 8,
        "s" | "us" | "ss" => 16,
        "i" | "ui" | "si" => 32,
        "l" | "ul" | "sl" => 64,
        _ => return None,
    };
    if array_width.is_some_and(|limit| width > limit) || negative && !signed {
        return None;
    }
    let magnitude = i128::from_str_radix(&digits.replace('_', ""), radix).ok()?;
    let value = if negative { -magnitude } else { magnitude };
    let bounds = if signed {
        -(1i128 << (width - 1))..(1i128 << (width - 1))
    } else {
        0..(1i128 << width)
    };
    bounds.contains(&value).then(|| match width {
        8 => NbtValue::Byte(value as i8),
        16 => NbtValue::Short(value as i16),
        32 => NbtValue::Int(value as i32),
        _ => NbtValue::Long(value as i64),
    })
}

fn uuid_array(s: &str) -> Option<Vec<i32>> {
    let mut groups = s.split('-');
    let a = u32::from_str_radix(groups.next()?, 16).ok()?;
    let b = u16::from_str_radix(groups.next()?, 16).ok()?;
    let c = u16::from_str_radix(groups.next()?, 16).ok()?;
    let d = u16::from_str_radix(groups.next()?, 16).ok()?;
    let e = u64::from_str_radix(groups.next()?, 16).ok()?;
    if groups.next().is_some() || e >= 1 << 48 {
        return None;
    }
    Some(vec![
        a as i32,
        (u32::from(b) << 16 | u32::from(c)) as i32,
        (u32::from(d) << 16 | (e >> 32) as u32) as i32,
        e as i32,
    ])
}

fn json_scalar(s: &str) -> NbtValue {
    match s {
        "true" => return true.into(),
        "false" => return false.into(),
        "null" => return NbtValue::End,
        _ => {}
    }
    if let Some(n) = json_integer(s) {
        if let Ok(n) = i8::try_from(n) {
            return n.into();
        }
        if let Ok(n) = i16::try_from(n) {
            return n.into();
        }
        if let Ok(n) = i32::try_from(n) {
            return n.into();
        }
        return n.into();
    }
    if let Ok(n) = s.parse::<f64>() {
        if n.is_finite() {
            return n.into();
        }
    }
    s.into()
}

fn json_integer(s: &str) -> Option<i64> {
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let negative = s.starts_with('-');
    let s = s.strip_prefix('-').unwrap_or(s);
    let (base, exponent) = match s.split_once(['e', 'E']) {
        Some((base, exponent)) => (base, exponent.parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (whole, fraction) = base.split_once('.').unwrap_or((base, ""));
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    let shift = i64::from(exponent) - i64::try_from(fraction.len()).ok()?;
    let magnitude = if shift < 0 {
        let index = digits.len().checked_sub(usize::try_from(-shift).ok()?)?;
        if !digits[index..].bytes().all(|b| b == b'0') {
            return None;
        }
        digits[..index].parse::<i128>().ok()?
    } else {
        let factor = 10i128.checked_pow(u32::try_from(shift).ok()?)?;
        digits.parse::<i128>().ok()?.checked_mul(factor)?
    };
    i64::try_from(if negative { -magnitude } else { magnitude }).ok()
}
