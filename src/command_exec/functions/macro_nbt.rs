//! Macro argument conversion and compact SNBT for collection substitutions.

pub(super) mod decimal;

use crate::nbt::{NbtString, Tag};
use std::fmt::Display;

pub(super) fn stringify(tag: &Tag) -> NbtString {
    match tag {
        Tag::Byte(value) => value.to_string().into(),
        Tag::Short(value) => value.to_string().into(),
        Tag::Long(value) => value.to_string().into(),
        Tag::Float(bits) => decimal::format(f64::from(f32::from_bits(*bits))).into(),
        Tag::Double(bits) => decimal::format(f64::from_bits(*bits)).into(),
        Tag::String(value) => value.clone(),
        _ => {
            let mut output = Vec::new();
            snbt(tag, &mut output);
            NbtString::from_utf16(&output)
        }
    }
}

fn append(out: &mut Vec<u16>, text: &str) {
    out.extend(text.encode_utf16());
}

fn quote(out: &mut Vec<u16>, value: &NbtString) {
    let quote = match value
        .as_utf16()
        .iter()
        .copied()
        .find(|&unit| matches!(unit, 34 | 39))
    {
        Some(34) => 39,
        _ => 34,
    };
    out.push(quote);
    for &unit in value.as_utf16() {
        match unit {
            8 => append(out, "\\b"),
            9 => append(out, "\\t"),
            10 => append(out, "\\n"),
            12 => append(out, "\\f"),
            13 => append(out, "\\r"),
            0..=31 => append(out, &format!("\\x{unit:02X}")),
            _ => {
                if unit == quote || unit == 92 {
                    out.push(92);
                }
                out.push(unit);
            }
        }
    }
    out.push(quote);
}

fn unquoted_key(key: &NbtString) -> bool {
    let units = key.as_utf16();
    let letter = |unit: u16| matches!(unit, 65..=90 | 97..=122 | 46 | 95);
    let is_boolean = |word: &[u8]| {
        units.len() == word.len()
            && units
                .iter()
                .zip(word)
                .all(|(&unit, ascii)| (unit as u8).eq_ignore_ascii_case(ascii))
    };
    units.first().is_some_and(|&unit| letter(unit))
        && units
            .iter()
            .copied()
            .all(|unit| letter(unit) || matches!(unit, 43 | 45 | 48..=57))
        && !is_boolean(b"true")
        && !is_boolean(b"false")
}

fn separated<T>(
    out: &mut Vec<u16>,
    entries: impl IntoIterator<Item = T>,
    mut render: impl FnMut(&mut Vec<u16>, T),
) {
    for (index, entry) in entries.into_iter().enumerate() {
        if index != 0 {
            out.push(u16::from(b','));
        }
        render(out, entry);
    }
}

fn array(
    out: &mut Vec<u16>,
    prefix: &str,
    values: impl IntoIterator<Item = impl Display>,
    suffix: &str,
) {
    append(out, prefix);
    separated(out, values, |out, value| {
        append(out, &value.to_string());
        append(out, suffix);
    });
    out.push(u16::from(b']'));
}

fn snbt(tag: &Tag, out: &mut Vec<u16>) {
    match tag {
        Tag::End => append(out, "END"),
        Tag::Byte(value) => append(out, &format!("{value}b")),
        Tag::Short(value) => append(out, &format!("{value}s")),
        Tag::Int(value) => append(out, &value.to_string()),
        Tag::Long(value) => append(out, &format!("{value}L")),
        Tag::Float(bits) => {
            let value = f32::from_bits(*bits);
            append(out, &decimal::java_float(value));
            append(out, "f");
        }
        Tag::Double(bits) => {
            append(out, &decimal::java_double(f64::from_bits(*bits)));
            append(out, "d");
        }
        Tag::String(value) => quote(out, value),
        Tag::ByteArray(values) => array(out, "[B;", values.iter().map(|&value| value as i8), "B"),
        Tag::IntArray(values) => array(out, "[I;", values, ""),
        Tag::LongArray(values) => array(out, "[L;", values, "L"),
        Tag::List(values) => {
            out.push(u16::from(b'['));
            separated(out, values, |out, value| snbt(value, out));
            out.push(u16::from(b']'));
        }
        Tag::Compound(compound) => {
            let mut entries: Vec<_> = compound.iter().collect();
            entries.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
            out.push(u16::from(b'{'));
            separated(out, entries, |out, (key, value)| {
                if unquoted_key(key) {
                    out.extend_from_slice(key.as_utf16());
                } else {
                    quote(out, key);
                }
                out.push(u16::from(b':'));
                snbt(value, out);
            });
            out.push(u16::from(b'}'));
        }
    }
}
