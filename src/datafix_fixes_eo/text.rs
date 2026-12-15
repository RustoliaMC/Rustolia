use super::registry::Rule;
use super::{Dynamic as D, Options, Target};

pub(super) fn apply(_: Rule, _: Target, tag: &mut D, _: &Options<'_>) {
    let mut pending = vec![tag];
    while let Some(node) = pending.pop() {
        if let D::List(list) = node {
            pending.extend(list.iter_mut());
            continue;
        }
        if let Some(event) = node
            .get_mut("hoverEvent")
            .filter(|event| event.get("value").is_some())
        {
            if event.str("action") == "show_text" {
                event.rename("value", "contents");
            } else {
                *event = D::compound([
                    ("action", D::string("show_text")),
                    (
                        "contents",
                        D::compound([(
                            "text",
                            D::string(format!("Legacy hoverEvent: {}", json(event))),
                        )]),
                    ),
                ]);
            }
        }
        if let Some(fields) = node.as_map_mut() {
            for (key, value) in fields {
                match key.as_str() {
                    "extra" | "separator" => pending.push(value),
                    "hoverEvent" if value.str("action") == "show_text" => {
                        if let Some(contents) = value.get_mut("contents") {
                            pending.push(contents);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

pub(super) fn quote(value: &str) -> String {
    use std::fmt::Write;
    let mut output = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{8}' => output.push_str("\\b"),
            '\u{c}' => output.push_str("\\f"),
            c if c <= '\u{1f}' || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(output, "\\u{:04x}", c as u32);
            }
            c => output.push(c),
        }
    }
    output.push('"');
    output
}

fn json(value: &D) -> String {
    fn encode(value: &D, depth: u32) -> String {
        if depth == 256 {
            return "null".into();
        }
        match value {
            D::End => "null".into(),
            D::String(value) => quote(value),
            D::List(values) => format!(
                "[{}]",
                values
                    .iter()
                    .map(|v| encode(v, depth + 1))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            D::Compound(values) => format!(
                "{{{}}}",
                values
                    .iter()
                    .map(|(k, v)| { format!("{}:{}", quote(k), encode(v, depth + 1)) })
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            D::ByteArray(v) => array(v),
            D::IntArray(v) => array(v),
            D::LongArray(v) => array(v),
            _ => number_string(value).unwrap_or_else(|| "null".into()),
        }
    }
    encode(value, 0)
}

fn array(values: &[impl ToString]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    )
}

pub(super) fn number_string(value: &D) -> Option<String> {
    fn floating(value: f64, shortest: String, scientific: String) -> String {
        if value.is_nan() {
            return "NaN".into();
        }
        if value.is_infinite() {
            return if value.is_sign_negative() {
                "-Infinity"
            } else {
                "Infinity"
            }
            .into();
        }
        let decimal = |s: &str| {
            if s.contains('.') {
                s.to_owned()
            } else {
                format!("{s}.0")
            }
        };
        if value != 0.0
            && !(0.001..10_000_000.0).contains(&value.abs())
            && let Some((digits, exponent)) = scientific.split_once('e')
        {
            return format!("{}E{exponent}", decimal(digits));
        }
        decimal(&shortest)
    }
    Some(match value {
        D::Byte(n) => n.to_string(),
        D::Short(n) => n.to_string(),
        D::Int(n) => n.to_string(),
        D::Long(n) => n.to_string(),
        D::Float(bits) => {
            let n = f32::from_bits(*bits);
            floating(n.into(), n.to_string(), format!("{n:e}"))
        }
        D::Double(bits) => {
            let n = f64::from_bits(*bits);
            floating(n, n.to_string(), format!("{n:e}"))
        }
        _ => return None,
    })
}

pub(super) fn parse_json(input: &str, lenient: bool) -> Option<D> {
    let mut parser = Parser { input, lenient };
    if lenient {
        parser.space()?;
        parser.input = parser.input.strip_prefix(")]}'\n").unwrap_or(parser.input);
    }
    parser.space()?;
    if parser.input.is_empty() {
        return Some(D::End);
    }
    let value = parser.value(0)?;
    if value == D::End {
        return Some(value);
    }
    parser.space()?;
    parser.input.is_empty().then_some(value)
}

struct Parser<'a> {
    input: &'a str,
    lenient: bool,
}

impl<'a> Parser<'a> {
    fn space(&mut self) -> Option<()> {
        loop {
            self.input = self.input.trim_start_matches([' ', '\n', '\r', '\t']);
            if !self.lenient {
                return Some(());
            }
            if let Some(rest) = self.input.strip_prefix("/*") {
                self.input = rest.split_once("*/")?.1;
            } else if let Some(rest) = self
                .input
                .strip_prefix("//")
                .or_else(|| self.input.strip_prefix('#'))
            {
                self.input = rest.split_once('\n').map_or("", |(_, rest)| rest);
            } else {
                return Some(());
            }
        }
    }

    fn consume(&mut self, token: char) -> bool {
        if let Some(rest) = self.input.strip_prefix(token) {
            self.input = rest;
            true
        } else {
            false
        }
    }

    fn next(&mut self) -> Option<char> {
        let c = self.input.chars().next()?;
        self.input = self.input.get(c.len_utf8()..)?;
        Some(c)
    }

    fn value(&mut self, depth: u32) -> Option<D> {
        if depth >= 128 {
            return None;
        }
        self.space()?;
        if self.consume('{') {
            let mut map = D::empty_map();
            self.space()?;
            if self.consume('}') {
                return Some(map);
            }
            loop {
                self.space()?;
                let key = self.key()?;
                self.space()?;
                if !self.consume(':') {
                    if !self.lenient || !self.consume('=') {
                        return None;
                    }
                    self.consume('>');
                }
                map.set(&key, self.value(depth + 1)?);
                self.space()?;
                if self.consume('}') {
                    return Some(map);
                }
                if !self.consume(',') && !(self.lenient && self.consume(';')) {
                    return None;
                }
            }
        }
        if self.consume('[') {
            let mut list = Vec::new();
            self.space()?;
            if self.consume(']') {
                return Some(D::List(list));
            }
            loop {
                if self.lenient && self.input.starts_with([',', ';', ']']) {
                    list.push(D::End);
                } else {
                    list.push(self.value(depth + 1)?);
                }
                self.space()?;
                if self.consume(']') {
                    return Some(D::List(list));
                }
                if !self.consume(',') && !(self.lenient && self.consume(';')) {
                    return None;
                }
                self.space()?;
            }
        }
        if self.input.starts_with('"') || (self.lenient && self.input.starts_with('\'')) {
            return self.key().map(D::String);
        }
        let token = self.token()?;
        match token.to_ascii_lowercase().as_str() {
            "true" if self.lenient || token == "true" => Some(D::boolean(true)),
            "false" if self.lenient || token == "false" => Some(D::boolean(false)),
            "null" if self.lenient || token == "null" => Some(D::End),
            _ => parse_number(token).or_else(|| self.lenient.then(|| D::string(token))),
        }
    }

    fn token(&mut self) -> Option<&'a str> {
        let end = self
            .input
            .find(|c: char| c.is_whitespace() || "{}[],:;=\\/#".contains(c))
            .unwrap_or(self.input.len());
        if end == 0 {
            return None;
        }
        let (token, rest) = self.input.split_at(end);
        self.input = rest;
        Some(token)
    }

    fn key(&mut self) -> Option<String> {
        let delimiter = if self.consume('"') {
            '"'
        } else if self.lenient && self.consume('\'') {
            '\''
        } else if self.lenient {
            return self.token().map(str::to_owned);
        } else {
            return None;
        };
        let mut result = String::new();
        loop {
            match self.next()? {
                c if c == delimiter => return Some(result),
                '\\' => result.push(match self.next()? {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '\'' if self.lenient => '\'',
                    '\n' if self.lenient => '\n',
                    'u' => {
                        let high = self.hex()?;
                        if (0xd800..=0xdbff).contains(&high)
                            && let Some(rest) = self.input.strip_prefix("\\u")
                        {
                            let original = self.input;
                            self.input = rest;
                            if let Some(low @ 0xdc00..=0xdfff) = self.hex() {
                                result.push(char::from_u32(
                                    0x10000 + ((high - 0xd800) << 10) + low - 0xdc00,
                                )?);
                                continue;
                            }
                            self.input = original;
                        }
                        char::from_u32(high).unwrap_or(char::REPLACEMENT_CHARACTER)
                    }
                    _ => return None,
                }),
                c if self.lenient || c > '\u{1f}' => result.push(c),
                _ => return None,
            }
        }
    }

    fn hex(&mut self) -> Option<u32> {
        let hex = self.input.get(..4)?;
        if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        self.input = self.input.get(4..)?;
        u32::from_str_radix(hex, 16).ok()
    }
}

fn parse_number(input: &str) -> Option<D> {
    let mut parts = input.splitn(2, ['e', 'E']);
    let base = parts.next()?;
    let integer = base.strip_prefix('-').unwrap_or(base);
    let mut digits = integer.splitn(2, '.');
    let whole = digits.next()?;
    let fraction = digits.next();
    let exponent = parts.next();
    let valid_digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !valid_digits(whole)
        || (whole.len() > 1 && whole.starts_with('0'))
        || fraction.is_some_and(|p| !valid_digits(p))
        || exponent.is_some_and(|exp| !valid_digits(exp.strip_prefix(['+', '-']).unwrap_or(exp)))
    {
        return None;
    }
    if let Some(value) = exact_integer(base.starts_with('-'), whole, fraction, exponent) {
        return Some(if let Ok(n) = i8::try_from(value) {
            D::Byte(n)
        } else if let Ok(n) = i16::try_from(value) {
            D::Short(n)
        } else if let Ok(n) = i32::try_from(value) {
            D::Int(n)
        } else {
            D::Long(value)
        });
    }
    let n = input.parse::<f64>().ok()?;
    Some(if (n as f32) as f64 == n {
        D::float(n as f32)
    } else {
        D::double(n)
    })
}

// JsonOps chooses the narrowest integral NBT tag whenever the decimal
// is exactly representable as a signed long, including exponent notation.
fn exact_integer(
    negative: bool,
    whole: &str,
    fraction: Option<&str>,
    exponent: Option<&str>,
) -> Option<i64> {
    let fraction = fraction.unwrap_or_default();
    let digits = format!("{whole}{fraction}");
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        return Some(0);
    }
    let exponent = exponent.unwrap_or("0").parse::<i64>().ok()?;
    let fractional = i64::try_from(fraction.len()).ok()?;
    let shift = exponent.checked_sub(fractional)?;
    let (significant, trailing) = if shift < 0 {
        let remove = usize::try_from(shift.checked_neg()?).ok()?;
        let end = trimmed.len().checked_sub(remove)?;
        let (significant, tail) = trimmed.split_at(end);
        if !tail.bytes().all(|b| b == b'0') {
            return None;
        }
        (significant, 0)
    } else {
        (trimmed, usize::try_from(shift).ok()?)
    };
    if significant.len().checked_add(trailing)? > 19 {
        return None;
    }
    let value = significant.parse::<i128>().ok()? * 10_i128.pow(trailing as u32);
    i64::try_from(if negative { -value } else { value }).ok()
}
