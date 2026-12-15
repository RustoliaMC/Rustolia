//! Component maps, patches, and predicates for Minecraft 26.3.
//!
//! Component payloads use Rustolia's NBT representation. Item prototypes and
//! registry-dependent value codecs can be supplied by the owning subsystem.

pub mod block_transformer;
mod exact;
mod initializers;
mod lookup;
mod map;
mod patch;
pub mod predicates;
mod types;
pub mod wire;

pub use exact::{DataComponentExactPredicate, ExactPredicateBuilder};
pub use initializers::{
    ComponentInitializer, DataComponentInitializers, InitializationContext, PendingComponents,
};
pub use lookup::DataComponentLookup;
pub use map::{
    DataComponentGetter, DataComponentHolder, DataComponentMap, DataComponentMapBuilder,
    SavedComponents, TypedDataComponent,
};
pub use patch::{DataComponentPatch, PatchEntry, PatchedDataComponentMap, Removed, SplitResult};
pub use types::{
    BUILTIN_TYPES, ComponentValueCodec, DataComponentType, NbtValues, builtin_type,
    common_item_components,
};

use crate::nbt::{Compound, Tag};
use serde_json::Value;
use std::io;

fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn identifier(value: &str) -> io::Result<String> {
    let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let common =
        |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.');
    if !namespace.bytes().all(common) || !path.bytes().all(|b| common(b) || b == b'/') {
        return Err(invalid(format!("invalid resource location {value:?}")));
    }
    Ok(format!("{namespace}:{path}"))
}

fn compound(value: &Tag) -> Option<&Compound> {
    match value {
        Tag::Compound(value) => Some(value),
        _ => None,
    }
}

fn list(value: &Tag) -> Option<&[Tag]> {
    match value {
        Tag::List(value) => Some(value),
        _ => None,
    }
}

fn string(value: &Tag) -> Option<String> {
    match value {
        Tag::String(value) => String::from_utf16(value.as_utf16()).ok(),
        _ => None,
    }
}

fn integer(value: &Tag) -> Option<i32> {
    match value {
        Tag::Byte(value) => Some((*value).into()),
        Tag::Short(value) => Some((*value).into()),
        Tag::Int(value) => Some(*value),
        Tag::Long(value) => (*value).try_into().ok(),
        _ => None,
    }
}

fn unsigned_byte(value: &Tag) -> Option<i32> {
    integer(value).map(|value| i32::from(value as u8))
}

fn boolean(value: &Tag) -> Option<bool> {
    integer(value).map(|value| value != 0)
}

// Convert JSON dynamic values to tags using the numeric widths of JsonOps.
// Binary NBT and SNBT parsing remain in crate::nbt.
fn json_tag(value: &Value) -> io::Result<Tag> {
    Ok(match value {
        Value::Null => return Err(invalid("null has no NBT value")),
        Value::Bool(value) => Tag::Byte(i8::from(*value)),
        Value::Number(value) => {
            let spelling = value.to_string();
            let decimal: f64 = spelling.parse().map_err(invalid)?;
            let (negative, digits, places) = decimal_parts(&spelling);
            let (whole, zeroes) = whole_digits(&digits, places);
            let exact_digits = &digits[whole.len()..];
            let integral = if exact_digits.iter().all(|&digit| digit == 0) {
                let magnitude = whole.iter().try_fold(0u64, |acc, &digit| {
                    acc.checked_mul(10)?.checked_add(u64::from(digit))
                });
                if magnitude == Some(0) {
                    Some(0)
                } else {
                    magnitude
                        .and_then(|n| n.checked_mul(10u64.checked_pow(zeroes.try_into().ok()?)?))
                        .and_then(|magnitude| {
                            if negative && magnitude == 1 << 63 {
                                Some(i64::MIN)
                            } else {
                                i64::try_from(magnitude)
                                    .ok()
                                    .map(|value| if negative { -value } else { value })
                            }
                        })
                }
            } else {
                None
            };
            if let Some(number) = integral {
                if let Ok(number) = i8::try_from(number) {
                    Tag::Byte(number)
                } else if let Ok(number) = i16::try_from(number) {
                    Tag::Short(number)
                } else if let Ok(number) = i32::try_from(number) {
                    Tag::Int(number)
                } else {
                    Tag::Long(number)
                }
            } else if f64::from(decimal as f32) == decimal {
                Tag::Float((decimal as f32).to_bits())
            } else {
                Tag::Double(decimal.to_bits())
            }
        }
        Value::String(value) => Tag::String(value.as_str().into()),
        Value::Array(values) => Tag::List(values.iter().map(json_tag).collect::<io::Result<_>>()?),
        Value::Object(values) => Tag::Compound(
            values
                .iter()
                .map(|(key, value)| Ok((key.as_str(), json_tag(value)?)))
                .collect::<io::Result<_>>()?,
        ),
    })
}

// JsonOps supplies Gson's decimal Number to Codec.INT. It truncates the
// fraction and takes the low 32 bits, independently of floating-point rounding.
fn json_integer(value: &Value) -> io::Result<i32> {
    let Value::Number(value) = value else {
        return Err(invalid("expected a number"));
    };
    let spelling = value.to_string();
    let (negative, digits, places) = decimal_parts(&spelling);
    let (whole, zeroes) = whole_digits(&digits, places);
    let mut result = whole
        .iter()
        .fold(0i32, |acc, &digit| {
            acc.wrapping_mul(10).wrapping_add(i32::from(digit))
        })
        .wrapping_mul(if zeroes >= 32 {
            0
        } else {
            10i32.wrapping_pow(zeroes as u32)
        });
    if negative {
        result = result.wrapping_neg();
    }
    Ok(result)
}

fn decimal_parts(spelling: &str) -> (bool, Vec<u8>, i64) {
    let negative = spelling.starts_with('-');
    let spelling = spelling.strip_prefix('-').unwrap_or(spelling);
    let (mantissa, exponent) = spelling.split_once(['e', 'E']).unwrap_or((spelling, "0"));
    let exponent = exponent.parse::<i64>().unwrap_or_else(|_| {
        if exponent.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }
    });
    let integer_places = mantissa
        .split_once('.')
        .map_or(mantissa.len(), |(integer, _)| integer.len());
    let digits = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|digit| digit - b'0')
        .collect();
    (
        negative,
        digits,
        (integer_places as i64).saturating_add(exponent),
    )
}

fn whole_digits(digits: &[u8], places: i64) -> (&[u8], usize) {
    let places = places.max(0) as usize;
    (
        &digits[..places.min(digits.len())],
        places.saturating_sub(digits.len()),
    )
}
