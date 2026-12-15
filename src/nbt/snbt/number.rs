use super::{Tag, invalid};
use std::io;

fn bad() -> io::Error {
    invalid("invalid or out-of-range SNBT number")
}

// Numeric runs allow internal underscores, not leading/trailing ones.
fn clean(run: &str, radix: u32) -> io::Result<String> {
    let digit = |c: char| c.is_digit(radix);
    let mut result = String::new();
    let mut chars = run.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if !result.ends_with(digit)
                || !chars.peek().copied().is_some_and(|c| digit(c) || c == '_')
            {
                return Err(bad());
            }
        } else {
            result.push(c);
        }
    }
    Ok(result)
}

// A typed array supplies the default width and accepts narrower suffixes.
// Non-decimal literals default to unsigned, and narrow types sign-extend.
pub(super) fn integer(token: &str, array: u32) -> io::Result<(i64, u32)> {
    let token = token.to_ascii_lowercase();
    let negative = token.starts_with('-');
    let word = token.strip_prefix(['-', '+']).unwrap_or(&token);
    let (radix, run) = if let Some(rest) = word.strip_prefix("0x") {
        (16, rest)
    } else if let Some(rest) = word
        .strip_prefix("0b")
        .filter(|s| s.starts_with(['0', '1']))
    {
        (2, rest)
    } else {
        (10, word)
    };
    let end = run
        .find(|c: char| !c.is_digit(radix) && c != '_')
        .unwrap_or(run.len());
    let (digits, suffix) = run.split_at(end);
    if digits.is_empty() || (radix == 10 && digits.starts_with('0') && digits.len() > 1) {
        return Err(bad());
    }
    let (signed, width) = match suffix.as_bytes() {
        [] => (radix == 10, if array == 0 { 32 } else { array }),
        [kind] | [b's' | b'u', kind] => {
            let signed = if suffix.len() == 1 {
                radix == 10
            } else {
                suffix.starts_with('s')
            };
            let bits = match kind {
                b'b' => 8,
                b's' => 16,
                b'i' => 32,
                b'l' => 64,
                _ => return Err(bad()),
            };
            (signed, bits)
        }
        _ => return Err(bad()),
    };
    if (array != 0 && width > array) || (!signed && negative) {
        return Err(bad());
    }
    let magnitude = u64::from_str_radix(&clean(digits, radix)?, radix).map_err(|_| bad())?;
    let limit = 1_u128 << (width - u32::from(signed));
    if u128::from(magnitude) >= limit + u128::from(negative) {
        return Err(bad());
    }
    let bits = if negative {
        magnitude.wrapping_neg()
    } else {
        magnitude
    };
    let shift = 64 - width;
    Ok((((bits << shift) as i64) >> shift, width))
}

pub(super) fn tag(word: &str) -> io::Result<Tag> {
    let number = word.strip_prefix(['-', '+']).unwrap_or(word);
    if !number.starts_with("0x")
        && !number.starts_with("0X")
        && (number.contains(['.', 'e', 'E']) || number.ends_with(['f', 'F', 'd', 'D']))
    {
        let raw = clean(word.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(word), 10)?;
        if word.ends_with(['f', 'F']) {
            let value: f32 = raw.parse().map_err(|_| bad())?;
            return value
                .is_finite()
                .then(|| Tag::Float(if value == 0. { 0 } else { value.to_bits() }))
                .ok_or_else(bad);
        }
        let value: f64 = raw.parse().map_err(|_| bad())?;
        return value
            .is_finite()
            .then(|| Tag::Double(if value == 0. { 0 } else { value.to_bits() }))
            .ok_or_else(bad);
    }
    Ok(match integer(word, 0)? {
        (n, 8) => Tag::Byte(n as i8),
        (n, 16) => Tag::Short(n as i16),
        (n, 32) => Tag::Int(n as i32),
        (n, _) => Tag::Long(n),
    })
}
