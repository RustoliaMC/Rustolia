use crate::nbt::{Compound, NbtString, Tag, snbt};
use std::{fmt::Write, io};

use super::{as_compound, invalid, number, string_value};

pub(super) fn parse(text: &str) -> io::Result<Compound> {
    // Template files can exceed the command SNBT codec's size and node limits.
    let mut decoder = Decoder {
        rest: text,
        left: 4_000_000,
    };
    let Tag::Compound(result) = decoder.value(0)? else {
        return Err(invalid("expected SNBT compound"));
    };
    if !decoder.rest.trim().is_empty() {
        return Err(invalid("trailing SNBT data"));
    }
    Ok(result)
}

struct Decoder<'a> {
    rest: &'a str,
    left: usize,
}

impl<'a> Decoder<'a> {
    fn eat(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(c) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> io::Result<()> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(invalid(format!("expected SNBT delimiter {c:?}")))
        }
    }

    fn token(&mut self) -> io::Result<&'a str> {
        self.rest = self.rest.trim_start();
        let len = if let Some(quote @ ('\'' | '"')) = self.rest.chars().next() {
            let mut escaped = false;
            let mut end = None;
            for (idx, c) in self.rest.char_indices().skip(1) {
                if !escaped && c == quote {
                    end = Some(idx + 1);
                    break;
                }
                escaped = !escaped && c == '\\';
            }
            end.ok_or_else(|| invalid("unclosed SNBT string"))?
        } else {
            self.rest
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || b"._+-".contains(c))
                .count()
        };
        if len == 0 {
            return Err(invalid("expected SNBT token"));
        }
        let (token, rest) = self.rest.split_at(len);
        self.rest = rest;
        Ok(token)
    }

    fn value(&mut self, depth: usize) -> io::Result<Tag> {
        self.left = self
            .left
            .checked_sub(1)
            .ok_or_else(|| invalid("too many SNBT values"))?;
        if depth >= crate::nbt::MAX_DEPTH {
            return Err(invalid("SNBT nested too deeply"));
        }
        if self.eat('{') {
            let mut result = Compound::new();
            while !self.eat('}') {
                let token = self.token()?;
                let key = if token.starts_with(['"', '\'']) {
                    let Tag::String(key) = snbt::value(token)? else {
                        unreachable!()
                    };
                    key
                } else {
                    token.into()
                };
                self.expect(':')?;
                result.insert(key, self.value(depth + 1)?);
                if !self.eat(',') {
                    self.expect('}')?;
                    break;
                }
            }
            return Ok(Tag::Compound(result));
        }
        if self.eat('[') {
            let original = self.rest;
            let kind = self
                .token()
                .ok()
                .filter(|kind| matches!(*kind, "B" | "I" | "L") && self.eat(';'));
            if let Some(kind) = kind {
                return self.array(kind);
            }
            self.rest = original;
            let mut values = Vec::new();
            while !self.eat(']') {
                values.push(self.value(depth + 1)?);
                if !self.eat(',') {
                    self.expect(']')?;
                    break;
                }
            }
            return Ok(Tag::List(values));
        }
        let token = self.token()?;
        if matches!(token, "bool" | "uuid") && self.eat('(') {
            let argument = self.value(depth + 1)?;
            self.expect(')')?;
            if token == "bool" {
                return Ok(Tag::Byte(i8::from(
                    number(&argument).ok_or_else(|| invalid("bool requires a number"))? != 0.0,
                )));
            }
            let uuid = string_value(&argument)?;
            let mut bits = 0u128;
            let fields: Vec<_> = uuid.split('-').collect();
            if fields.len() != 5 {
                return Err(invalid("invalid SNBT UUID"));
            }
            for (field, length) in fields.into_iter().zip([8, 4, 4, 4, 12]) {
                if field.is_empty() || field.len() > length {
                    return Err(invalid("invalid SNBT UUID"));
                }
                bits = (bits << (length * 4))
                    | u64::from_str_radix(field, 16).map_err(|_| invalid("invalid SNBT UUID"))?
                        as u128;
            }
            return Ok(Tag::IntArray(
                [96, 64, 32, 0].map(|shift| (bits >> shift) as i32).to_vec(),
            ));
        }
        snbt::value(token)
    }

    fn array(&mut self, kind: &str) -> io::Result<Tag> {
        let mut value = match kind {
            "B" => Tag::ByteArray(Vec::new()),
            "I" => Tag::IntArray(Vec::new()),
            _ => Tag::LongArray(Vec::new()),
        };
        while !self.eat(']') {
            self.left = self
                .left
                .checked_sub(1)
                .ok_or_else(|| invalid("too many SNBT values"))?;
            let token = self.token()?;
            let field = snbt::value(&format!("[{kind};{token}]"))?;
            match (&mut value, field) {
                (Tag::ByteArray(values), Tag::ByteArray(field)) => values.extend(field),
                (Tag::IntArray(values), Tag::IntArray(field)) => values.extend(field),
                (Tag::LongArray(values), Tag::LongArray(field)) => values.extend(field),
                _ => unreachable!(),
            }
            if !self.eat(',') {
                self.expect(']')?;
                break;
            }
        }
        Ok(value)
    }
}

pub(super) fn format(compound: Compound) -> io::Result<String> {
    let mut output = String::new();
    render(
        &Tag::Compound(compound),
        &mut Vec::new(),
        false,
        &mut output,
    )?;
    output.push('\n');
    Ok(output)
}

fn quoted(text: &NbtString, key: bool, output: &mut String) -> io::Result<()> {
    let text = String::from_utf16(text.as_utf16())
        .map_err(|_| invalid("unpaired UTF-16 surrogate in SNBT"))?;
    if key
        && !text.is_empty()
        && text
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"._+-".contains(&ch))
    {
        output.push_str(&text);
        return Ok(());
    }
    let quote = if text.chars().find(|ch| matches!(ch, '"' | '\'')) == Some('"') {
        '\''
    } else {
        '"'
    };
    output.push(quote);
    for ch in text.chars() {
        match ch {
            '\u{8}' => output.push_str("\\b"),
            '\t' => output.push_str("\\t"),
            '\n' => output.push_str("\\n"),
            '\u{c}' => output.push_str("\\f"),
            '\r' => output.push_str("\\r"),
            c if c < ' ' => write!(output, "\\x{:02X}", c as u8).expect("writing String"),
            ch => {
                if ch == quote || ch == '\\' {
                    output.push('\\');
                }
                output.push(ch);
            }
        }
    }
    output.push(quote);
    Ok(())
}

fn floats(text: String, suffix: char, output: &mut String) {
    if let Some((mantissa, exponent)) = text.split_once('e') {
        let exponent = exponent.parse::<i32>().expect("Rust float exponent");
        if (-3..7).contains(&exponent) {
            let negative = mantissa.starts_with('-');
            let digits = mantissa.trim_start_matches('-').replace('.', "");
            let decimal = exponent + 1;
            if negative {
                output.push('-');
            }
            if decimal <= 0 {
                output.push_str("0.");
                output.push_str(&"0".repeat((-decimal) as usize));
                output.push_str(&digits);
            } else {
                let decimal = decimal as usize;
                if decimal >= digits.len() {
                    output.push_str(&digits);
                    output.push_str(&"0".repeat(decimal - digits.len()));
                    output.push_str(".0");
                } else {
                    output.push_str(&digits[..decimal]);
                    output.push('.');
                    output.push_str(&digits[decimal..]);
                }
            }
        } else {
            output.push_str(mantissa);
            if !mantissa.contains('.') {
                output.push_str(".0");
            }
            write!(output, "E{exponent}").expect("writing String");
        }
    } else {
        output.push_str(match text.as_str() {
            "inf" => "Infinity",
            "-inf" => "-Infinity",
            _ => &text,
        });
    }
    output.push(suffix);
}

fn array<T: std::fmt::Display>(
    output: &mut String,
    kind: char,
    suffix: &str,
    values: impl Iterator<Item = T>,
) {
    write!(output, "[{kind};").expect("writing String");
    for (index, value) in values.enumerate() {
        if index > 0 {
            output.push(',');
        }
        write!(output, " {value}{suffix}").expect("writing String");
    }
    output.push(']');
}

fn separator(output: &mut String, index: usize, inline: bool, depth: usize) {
    if index > 0 {
        output.push(',');
    }
    if !inline {
        output.push('\n');
        for _ in 0..depth {
            output.push_str("    ");
        }
    } else if index > 0 {
        output.push(' ');
    }
}

fn close(output: &mut String, delimiter: char, nonempty: bool, inline: bool, depth: usize) {
    if nonempty && !inline {
        separator(output, 0, false, depth);
    }
    output.push(delimiter);
}

fn render(tag: &Tag, path: &mut Vec<String>, inline: bool, output: &mut String) -> io::Result<()> {
    if path.len() > crate::nbt::MAX_DEPTH * 2 {
        return Err(invalid("SNBT nested too deeply"));
    }
    match tag {
        Tag::End => return Err(invalid("unexpected end tag")),
        Tag::Byte(v) => write!(output, "{v}b").unwrap(),
        Tag::Short(v) => write!(output, "{v}s").unwrap(),
        Tag::Int(v) => write!(output, "{v}").unwrap(),
        Tag::Long(v) => write!(output, "{v}L").unwrap(),
        Tag::Float(v) => floats(format!("{:e}", f32::from_bits(*v)), 'f', output),
        Tag::Double(v) => floats(format!("{:e}", f64::from_bits(*v)), 'd', output),
        Tag::String(v) => quoted(v, false, output)?,
        Tag::ByteArray(v) => array(output, 'B', "B", v.iter().map(|v| *v as i8)),
        Tag::IntArray(v) => array(output, 'I', "", v.iter()),
        Tag::LongArray(v) => array(output, 'L', "L", v.iter()),
        Tag::List(values) => {
            path.push("[]".into());
            let inline = inline || path.join(".") == "{}.size.[]";
            let depth = path
                .iter()
                .filter(|segment| matches!(segment.as_str(), "[]" | "{}"))
                .count();
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                separator(output, index, inline, depth);
                render(value, path, inline, output)?;
            }
            close(output, ']', !values.is_empty(), inline, depth - 1);
            path.pop();
        }
        Tag::Compound(_) => {
            let values = as_compound(tag)?;
            path.push("{}".into());
            let context = path.join(".");
            let inline = inline
                || matches!(
                    context.as_str(),
                    "{}.data.[].{}" | "{}.palette.[].{}" | "{}.entities.[].{}"
                );
            let order: &[&str] = match context.as_str() {
                "{}" => &[
                    "DataVersion",
                    "author",
                    "size",
                    "data",
                    "entities",
                    "palette",
                    "palettes",
                ],
                "{}.data.[].{}" => &["pos", "state", "nbt"],
                "{}.entities.[].{}" => &["blockPos", "pos"],
                _ => &[],
            };
            let depth = path
                .iter()
                .filter(|segment| matches!(segment.as_str(), "[]" | "{}"))
                .count();
            let mut entries: Vec<_> = values.iter().collect();
            let rank = |key: &NbtString| {
                order
                    .iter()
                    .position(|candidate| key == candidate)
                    .unwrap_or(order.len())
            };
            entries.sort_by(|(a, _), (b, _)| {
                rank(a)
                    .cmp(&rank(b))
                    .then_with(|| a.as_utf16().cmp(b.as_utf16()))
            });
            output.push('{');
            for (index, (key, value)) in entries.into_iter().enumerate() {
                separator(output, index, inline, depth);
                quoted(key, true, output)?;
                output.push_str(": ");
                path.push(
                    String::from_utf16(key.as_utf16())
                        .map_err(|_| invalid("invalid UTF-16 SNBT key"))?,
                );
                render(value, path, inline, output)?;
                path.pop();
            }
            close(output, '}', !values.is_empty(), inline, depth - 1);
            path.pop();
        }
    }
    Ok(())
}
