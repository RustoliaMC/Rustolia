use super::{AdventureCodecs, AdventureError, Component};
use crate::nbt::{self, NbtString, Tag};
use std::fmt::{Display, LowerExp, Write};

/// Paper's NBT_CODEC uses complete SNBT values, including primitives.
pub struct NbtCodec;

impl NbtCodec {
    pub fn decode(input: &str) -> Result<Tag, AdventureError> {
        // The shared parser exposes the compound entry point. Wrapping a value
        // still checks the complete input and preserves the underlying tag type.
        if input.len() > 128 * 1024 {
            return Err(AdventureError(
                "SNBT input exceeds the shared parser limit".into(),
            ));
        }
        check_single_value(input)?;
        let input = rewrite_operations(input, 0)?;
        parse_single_value(&input)
    }

    pub fn encode(tag: &Tag) -> Result<String, AdventureError> {
        let mut out = String::new();
        render(tag, &mut out, 0)?;
        Ok(out)
    }
}

fn parse_single_value(input: &str) -> Result<Tag, AdventureError> {
    let mut root = nbt::snbt::compound(&format!("{{value:{input}}}"))?;
    if root.len() != 1 {
        return Err(AdventureError("expected one SNBT value".into()));
    }
    root.remove("value")
        .ok_or_else(|| AdventureError("missing SNBT value".into()))
}

fn rewrite_operations(input: &str, depth: usize) -> Result<String, AdventureError> {
    if depth > 64 {
        return Err(AdventureError(
            "SNBT operations exceed their nesting limit".into(),
        ));
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(ch) = rest.chars().next() {
        if matches!(ch, '\'' | '"') {
            let end = quoted_end(rest, ch)?;
            out.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if ch.is_ascii_alphabetic() {
            let token_len = rest
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || b"_.+-".contains(byte))
                .count();
            let token = &rest[..token_len];
            let tail = &rest[token_len..];
            if matches!(token, "bool" | "uuid")
                && let Some(args) = tail.trim_start().strip_prefix('(')
            {
                let close = operation_end(args)?;
                let argument = &args[..close];
                check_single_value(argument)?;
                let argument = rewrite_operations(argument, depth + 1)?;
                let tag = parse_single_value(&argument)?;
                let result = operation(token, tag)?;
                render(&result, &mut out, 0)?;
                rest = &args[close + 1..];
            } else {
                out.push_str(token);
                rest = tail;
            }
        } else {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    Ok(out)
}

fn quoted_end(input: &str, quote: char) -> Result<usize, AdventureError> {
    let mut escaped = false;
    for (index, ch) in input.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return Ok(index + ch.len_utf8());
        }
    }
    Err(AdventureError("unterminated SNBT string".into()))
}

fn operation_end(input: &str) -> Result<usize, AdventureError> {
    let mut nested = 0usize;
    let mut position = 0;
    while let Some(ch) = input[position..].chars().next() {
        match ch {
            '\'' | '"' => {
                position += quoted_end(&input[position..], ch)?;
                continue;
            }
            '(' => nested += 1,
            ')' if nested == 0 => return Ok(position),
            ')' => nested -= 1,
            _ => {}
        }
        position += ch.len_utf8();
    }
    Err(AdventureError("unterminated SNBT operation".into()))
}

fn operation(name: &str, tag: Tag) -> Result<Tag, AdventureError> {
    if name == "uuid" {
        return match tag {
            Tag::String(value) => super::super::components::profile_uuid(&value.to_string_lossy())
                .map(|uuid| Tag::IntArray(uuid.into()))
                .ok_or_else(|| AdventureError("expected UUID string".into())),
            _ => Err(AdventureError("expected UUID string".into())),
        };
    }
    let nonzero = match tag {
        Tag::Byte(n) => n != 0,
        Tag::Short(n) => n != 0,
        Tag::Int(n) => n != 0,
        Tag::Long(n) => n != 0,
        Tag::Float(n) => f32::from_bits(n) != 0.0,
        Tag::Double(n) => f64::from_bits(n) != 0.0,
        _ => {
            return Err(AdventureError(
                "expected numeric or boolean argument".into(),
            ));
        }
    };
    Ok(Tag::Byte(i8::from(nonzero)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinaryTagHolder(String);

impl BinaryTagHolder {
    pub fn from_tag(tag: &Tag) -> Result<Self, AdventureError> {
        NbtCodec::encode(tag).map(Self)
    }
    pub fn from_snbt(input: String) -> Self {
        Self(input)
    }
    pub fn get(&self) -> Result<Tag, AdventureError> {
        NbtCodec::decode(&self.0)
    }
    pub fn as_snbt(&self) -> &str {
        &self.0
    }
}

/// Display component serialization uses the same tags as AdventureCodecs.
pub struct DisplayNbtComponentSerializer;

impl DisplayNbtComponentSerializer {
    pub fn serialize(component: &Component) -> Result<String, AdventureError> {
        NbtCodec::encode(&AdventureCodecs::to_nbt(component)?)
    }
    pub fn deserialize(snbt: &str) -> Result<Component, AdventureError> {
        AdventureCodecs::from_nbt(&NbtCodec::decode(snbt)?)
    }
}

fn check_single_value(input: &str) -> Result<(), AdventureError> {
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for ch in input.chars() {
        if let Some(delimiter) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == delimiter {
                quote = None;
            }
        } else {
            match ch {
                '\'' | '"' => quote = Some(ch),
                '[' | '{' | '(' => depth += 1,
                ']' | '}' | ')' if depth != 0 => depth -= 1,
                ']' | '}' | ')' | ',' if depth == 0 => {
                    return Err(AdventureError("expected one SNBT value".into()));
                }
                _ => {}
            }
        }
    }
    if quote.is_none() && depth == 0 {
        Ok(())
    } else {
        Err(AdventureError("incomplete SNBT value".into()))
    }
}

fn quote(string: &NbtString, key: bool, out: &mut String) {
    let text = string.to_string_lossy();
    if key
        && !text.eq_ignore_ascii_case("true")
        && !text.eq_ignore_ascii_case("false")
        && text
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || b"._".contains(&byte))
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.+-".contains(&byte))
    {
        out.push_str(&text);
        return;
    }
    let delimiter = if text.chars().find(|ch| matches!(ch, '"' | '\'')) == Some('"') {
        '\''
    } else {
        '"'
    };
    out.push(delimiter);
    for ch in char::decode_utf16(string.as_utf16().iter().copied()) {
        match ch {
            Ok('\n') => out.push_str("\\n"),
            Ok('\r') => out.push_str("\\r"),
            Ok('\t') => out.push_str("\\t"),
            Ok('\x08') => out.push_str("\\b"),
            Ok('\x0c') => out.push_str("\\f"),
            Ok(ch) => {
                if ch == delimiter || ch == '\\' {
                    out.push('\\');
                }
                if ch < ' ' {
                    let _ = write!(out, "\\x{:02X}", u32::from(ch));
                } else {
                    out.push(ch);
                }
            }
            Err(ch) => {
                let _ = write!(out, "\\u{:04x}", ch.unpaired_surrogate());
            }
        }
    }
    out.push(delimiter);
}

fn array(
    out: &mut String,
    kind: char,
    values: impl IntoIterator<Item = impl Display>,
    suffix: char,
) {
    let _ = write!(out, "[{kind};");
    for (index, value) in values.into_iter().enumerate() {
        if index != 0 {
            out.push(',');
        }
        let _ = write!(out, "{value}");
        if suffix != '\0' {
            out.push(suffix);
        }
    }
    out.push(']');
}

fn real_number(number: impl Display + LowerExp) -> String {
    let scientific = format!("{number:e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return match scientific.as_str() {
            "inf" => "Infinity".into(),
            "-inf" => "-Infinity".into(),
            _ => scientific,
        };
    };
    let exponent = exponent.parse::<i32>().unwrap_or_default();
    if (-3..7).contains(&exponent) {
        let mut decimal = number.to_string();
        if !decimal.contains('.') {
            decimal.push_str(".0");
        }
        decimal
    } else if mantissa.contains('.') {
        format!("{mantissa}E{exponent}")
    } else {
        format!("{mantissa}.0E{exponent}")
    }
}

fn render(tag: &Tag, out: &mut String, depth: usize) -> Result<(), AdventureError> {
    if depth > nbt::MAX_DEPTH {
        return Err(AdventureError("SNBT exceeds its nesting limit".into()));
    }
    match tag {
        Tag::End => out.push_str("END"),
        Tag::Byte(value) => {
            let _ = write!(out, "{value}b");
        }
        Tag::Short(value) => {
            let _ = write!(out, "{value}s");
        }
        Tag::Int(value) => {
            let _ = write!(out, "{value}");
        }
        Tag::Long(value) => {
            let _ = write!(out, "{value}L");
        }
        Tag::Float(bits) => {
            let _ = write!(out, "{}f", real_number(f32::from_bits(*bits)));
        }
        Tag::Double(bits) => {
            let _ = write!(out, "{}d", real_number(f64::from_bits(*bits)));
        }
        Tag::String(value) => quote(value, false, out),
        Tag::ByteArray(values) => array(out, 'B', values.iter().map(|&v| v as i8), 'B'),
        Tag::IntArray(values) => array(out, 'I', values, '\0'),
        Tag::LongArray(values) => array(out, 'L', values, 'L'),
        Tag::List(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                render(value, out, depth + 1)?;
            }
            out.push(']');
        }
        Tag::Compound(compound) => {
            // StringTagVisitor sorts names by Java UTF-16 code unit order.
            let mut entries = compound.iter().collect::<Vec<_>>();
            entries.sort_by(|(left, _), (right, _)| left.as_utf16().cmp(right.as_utf16()));
            out.push('{');
            for (index, (key, value)) in entries.into_iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                quote(key, true, out);
                out.push(':');
                render(value, out, depth + 1)?;
            }
            out.push('}');
        }
    }
    Ok(())
}
