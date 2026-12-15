use super::{Compound, MAX_DEPTH, MAX_VALUES, NbtString, Tag, invalid, plain};
use std::{
    collections::BTreeSet,
    fmt::{Display, LowerExp, Write},
    io,
};

const MAX_OUTPUT: usize = 1 << 20;

/// Plain text emitted by NbtUtils.toPrettyComponent for command feedback.
pub fn pretty(value: &Tag) -> io::Result<String> {
    let mut out = String::new();
    let mut left = MAX_VALUES + 1;
    render(value, 0, &mut left, &mut out)?;
    Ok(out)
}

// CompoundTag uses a fastutil map with expected size 8 and load factor 0.8.
// Recreate its descending slot order, including collision chains on rehash.
// The ordered free set bounds lookup work even when all keys collide.
fn order(map: &Compound) -> Vec<usize> {
    fn place(slots: &mut [Option<usize>], free: &mut BTreeSet<usize>, i: usize, hash: usize) {
        let start = hash & (slots.len() - 1);
        let index = *free.range(start..).next().or_else(|| free.first()).unwrap();
        free.remove(&index);
        slots[index] = Some(i);
    }
    let mut hashes = Vec::with_capacity(map.len());
    let mut slots = vec![None; 16];
    let mut free = BTreeSet::from_iter(0..slots.len());
    for (i, (key, _)) in map.iter().enumerate() {
        let hash = key
            .as_utf16()
            .iter()
            .fold(0u32, |h, &c| h.wrapping_mul(31).wrapping_add(u32::from(c)));
        let mixed = hash.wrapping_mul(0x9e37_79b9);
        let hash = (mixed ^ (mixed >> 16)) as usize;
        hashes.push(hash);
        place(&mut slots, &mut free, i, hash);
        if i + 1 > (slots.len() * 4).div_ceil(5) {
            let mut bigger = vec![None; slots.len() * 2];
            free = BTreeSet::from_iter(0..bigger.len());
            for old in slots.into_iter().rev().flatten() {
                place(&mut bigger, &mut free, old, hashes[old]);
            }
            slots = bigger;
        }
    }
    slots.into_iter().rev().flatten().collect()
}

fn quoted(value: &NbtString, key: bool, out: &mut String) -> io::Result<()> {
    if value.as_utf16().len() > u16::MAX as usize {
        return Err(invalid("SNBT string too long"));
    }
    let s = String::from_utf16(value.as_utf16()).map_err(|_| invalid("unpaired SNBT surrogate"))?;
    if key && !s.is_empty() && s.bytes().all(plain) {
        out.push_str(&s);
        return Ok(());
    }
    let quote = if s.chars().find(|&c| matches!(c, '"' | '\'')) == Some('"') {
        '\''
    } else {
        '"'
    };
    out.push(quote);
    for c in s.chars() {
        match c {
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c < ' ' => write!(out, "\\x{:02X}", c as u8).unwrap(),
            _ => {
                if c == quote || c == '\\' {
                    out.push('\\');
                }
                out.push(c);
            }
        }
    }
    out.push(quote);
    Ok(())
}

fn real(x: impl LowerExp + Display) -> io::Result<String> {
    let scientific = format!("{x:e}");
    let (mantissa, exponent) = scientific
        .split_once('e')
        .ok_or_else(|| invalid("non-finite SNBT number"))?;
    let exponent: i32 = exponent
        .parse()
        .map_err(|_| invalid("invalid SNBT exponent"))?;
    if (-3..7).contains(&exponent) {
        let mut value = x.to_string();
        if !value.contains('.') {
            value.push_str(".0");
        }
        Ok(value)
    } else if mantissa.contains('.') {
        Ok(scientific.replace('e', "E"))
    } else {
        Ok(format!("{x:.1e}").replace('e', "E"))
    }
}

fn array(
    values: impl ExactSizeIterator<Item = impl Display>,
    kind: char,
    suffix: &str,
    out: &mut String,
) {
    write!(out, "[{kind};").unwrap();
    let count = values.len();
    for (index, value) in values.take(128).enumerate() {
        write!(out, " {value}{suffix}").unwrap();
        if index + 1 < count {
            out.push(',');
        }
    }
    if count > 128 {
        out.push_str("<...>");
    }
    out.push(']');
}

fn render(value: &Tag, depth: usize, left: &mut usize, out: &mut String) -> io::Result<()> {
    *left = left
        .checked_sub(1)
        .ok_or_else(|| invalid("too many SNBT values"))?;
    match value {
        Tag::End => return Err(invalid("invalid SNBT end tag")),
        Tag::Byte(n) => write!(out, "{n}b").unwrap(),
        Tag::Short(n) => write!(out, "{n}s").unwrap(),
        Tag::Int(n) => write!(out, "{n}").unwrap(),
        Tag::Long(n) => write!(out, "{n}L").unwrap(),
        Tag::Float(n) => write!(out, "{}f", real(f32::from_bits(*n))?).unwrap(),
        Tag::Double(n) => write!(out, "{}d", real(f64::from_bits(*n))?).unwrap(),
        Tag::String(s) => quoted(s, false, out)?,
        Tag::ByteArray(values) => array(values.iter().map(|&v| v as i8), 'B', "b", out),
        Tag::IntArray(values) => array(values.iter(), 'I', "", out),
        Tag::LongArray(values) => array(values.iter(), 'L', "L", out),
        Tag::List(values) => {
            out.push('[');
            if depth >= MAX_DEPTH && !values.is_empty() {
                out.push_str("<...>");
            } else {
                for (i, entry) in values.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    render(entry, depth + 1, left, out)?;
                }
            }
            out.push(']');
        }
        Tag::Compound(map) => {
            out.push('{');
            if depth >= MAX_DEPTH && !map.is_empty() {
                out.push_str("<...>");
            } else {
                if map.len() > *left {
                    return Err(invalid("too many SNBT keys"));
                }
                let entries: Vec<_> = map.iter().collect();
                for (i, index) in order(map).into_iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    let (key, entry) = entries[index];
                    quoted(key, true, out)?;
                    out.push_str(": ");
                    render(entry, depth + 1, left, out)?;
                }
            }
            out.push('}');
        }
    }
    if out.len() > MAX_OUTPUT {
        return Err(invalid("SNBT output too long"));
    }
    Ok(())
}
