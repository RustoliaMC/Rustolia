use std::io;

use serde_json::{Number, Value};

use crate::{
    nbt::{Compound, Tag},
    packs::ResourceId,
};

/// A template data codec over uncompressed NBT values or JSON. The NBT
/// entry points retain native tag types, including block entity payloads.
pub trait TemplateCodec: Sized {
    fn from_nbt(tag: &Tag) -> io::Result<Self>;
    fn to_nbt(&self) -> io::Result<Tag>;

    fn from_json(value: &Value) -> io::Result<Self> {
        Self::from_nbt(&json_to_nbt(value))
    }

    fn to_json(&self) -> io::Result<Value> {
        nbt_to_json(&self.to_nbt()?)
    }
}

pub(super) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(super) fn json_to_nbt(value: &Value) -> Tag {
    match value {
        Value::Null => Tag::End,
        Value::Bool(value) => Tag::Byte(i8::from(*value)),
        Value::Number(value) => {
            if let Some(n) = value.as_i64().or_else(|| {
                let n = value.as_f64()?;
                (n >= i64::MIN as f64 && n < -(i64::MIN as f64) && n.fract() == 0.0)
                    .then_some(n as i64)
            }) {
                if let Ok(n) = i8::try_from(n) {
                    Tag::Byte(n)
                } else if let Ok(n) = i16::try_from(n) {
                    Tag::Short(n)
                } else if let Ok(n) = i32::try_from(n) {
                    Tag::Int(n)
                } else {
                    Tag::Long(n)
                }
            } else {
                let n = value.as_f64().unwrap_or(f64::NAN);
                if f64::from(n as f32) == n {
                    Tag::Float((n as f32).to_bits())
                } else {
                    Tag::Double(n.to_bits())
                }
            }
        }
        Value::String(value) => string(value),
        Value::Array(values) => Tag::List(values.iter().map(json_to_nbt).collect()),
        Value::Object(fields) => Tag::Compound(
            fields
                .iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(key, value)| (key.as_str(), json_to_nbt(value)))
                .collect(),
        ),
    }
}

pub(super) fn nbt_to_json(tag: &Tag) -> io::Result<Value> {
    fn real(n: f64) -> io::Result<Value> {
        Number::from_f64(n)
            .map(Value::Number)
            .ok_or_else(|| invalid("non-finite JSON number"))
    }
    Ok(match tag {
        Tag::End => Value::Null,
        Tag::Byte(n) => Value::from(*n),
        Tag::Short(n) => Value::from(*n),
        Tag::Int(n) => Value::from(*n),
        Tag::Long(n) => Value::from(*n),
        Tag::Float(n) => {
            return f32::from_bits(*n)
                .to_string()
                .parse::<Number>()
                .map(Value::Number)
                .map_err(|error| invalid(error.to_string()));
        }
        Tag::Double(n) => return real(f64::from_bits(*n)),
        Tag::String(s) => Value::from(s.to_string_lossy()),
        Tag::List(tags) => Value::Array(tags.iter().map(nbt_to_json).collect::<io::Result<_>>()?),
        Tag::ByteArray(values) => {
            Value::Array(values.iter().map(|v| Value::from(*v as i8)).collect())
        }
        Tag::IntArray(values) => Value::Array(values.iter().copied().map(Value::from).collect()),
        Tag::LongArray(values) => Value::Array(values.iter().copied().map(Value::from).collect()),
        Tag::Compound(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| Ok((key.to_string_lossy(), nbt_to_json(value)?)))
                .collect::<io::Result<_>>()?,
        ),
    })
}

pub(super) fn object(tag: &Tag) -> io::Result<&Compound> {
    match tag {
        Tag::Compound(value) => Ok(value),
        _ => Err(invalid("expected a map")),
    }
}

pub(super) fn field<'a>(object: &'a Compound, key: &str) -> io::Result<&'a Tag> {
    object
        .get(key)
        .ok_or_else(|| invalid(format!("missing {key}")))
}

pub(super) fn optional<T>(
    object: &Compound,
    key: &str,
    decode: impl FnOnce(&Tag) -> io::Result<T>,
) -> io::Result<Option<T>> {
    object.get(key).map(decode).transpose()
}

pub(super) fn text(tag: &Tag) -> io::Result<String> {
    match tag {
        Tag::String(value) => String::from_utf16(value.as_utf16()).map_err(invalid_utf16),
        _ => Err(invalid("expected a string")),
    }
}

fn invalid_utf16(_: std::string::FromUtf16Error) -> io::Error {
    invalid("invalid UTF-16 string")
}

pub(super) fn string(value: &str) -> Tag {
    Tag::String(value.into())
}

pub(super) fn id(tag: &Tag) -> io::Result<ResourceId> {
    text(tag)?.parse()
}

pub(super) fn id_tag(value: &ResourceId) -> Tag {
    string(&value.to_string())
}

pub(super) fn dispatch(object: &Compound, key: &str) -> io::Result<ResourceId> {
    id(field(object, key)?)
}

pub(super) fn vanilla_dispatch(object: &Compound, key: &str) -> io::Result<String> {
    let id = dispatch(object, key)?;
    if id.namespace() != "minecraft" {
        return Err(invalid(format!("unknown {key} {id}")));
    }
    Ok(id.path().into())
}

pub(super) fn int(tag: &Tag) -> io::Result<i32> {
    Ok(match tag {
        Tag::Byte(n) => i32::from(*n),
        Tag::Short(n) => i32::from(*n),
        Tag::Int(n) => *n,
        Tag::Long(n) => *n as i32,
        Tag::Float(n) => f32::from_bits(*n) as i32,
        Tag::Double(n) => f64::from_bits(*n) as i32,
        _ => return Err(invalid("expected a number")),
    })
}

pub(super) fn double(tag: &Tag) -> io::Result<f64> {
    Ok(match tag {
        Tag::Byte(n) => f64::from(*n),
        Tag::Short(n) => f64::from(*n),
        Tag::Int(n) => f64::from(*n),
        Tag::Long(n) => *n as f64,
        Tag::Float(n) => f64::from(f32::from_bits(*n)),
        Tag::Double(n) => f64::from_bits(*n),
        _ => return Err(invalid("expected a number")),
    })
}

pub(super) fn float(tag: &Tag) -> io::Result<f32> {
    Ok(double(tag)? as f32)
}

pub(super) fn float_tag(value: f32) -> Tag {
    Tag::Float(value.to_bits())
}

pub(super) fn list<T>(
    tag: &Tag,
    mut decode: impl FnMut(&Tag) -> io::Result<T>,
) -> io::Result<Vec<T>> {
    match tag {
        Tag::List(entries) => entries.iter().map(decode).collect(),
        Tag::ByteArray(entries) => entries
            .iter()
            .map(|v| decode(&Tag::Byte(*v as i8)))
            .collect(),
        Tag::IntArray(entries) => entries.iter().map(|v| decode(&Tag::Int(*v))).collect(),
        Tag::LongArray(entries) => entries.iter().map(|v| decode(&Tag::Long(*v))).collect(),
        _ => Err(invalid("expected a list")),
    }
}

pub(super) fn list_tag<T>(
    entries: &[T],
    encode: impl FnMut(&T) -> io::Result<Tag>,
) -> io::Result<Tag> {
    Ok(Tag::List(
        entries.iter().map(encode).collect::<io::Result<_>>()?,
    ))
}

pub(super) fn record<const N: usize>(fields: [(&str, Tag); N]) -> Tag {
    Tag::Compound(fields.into_iter().collect())
}

pub(super) fn tagged(key: &str, name: &str) -> Compound {
    [(key, string(&format!("minecraft:{name}")))]
        .into_iter()
        .collect()
}

pub(super) fn nonnegative(n: i32) -> io::Result<i32> {
    if n >= 0 {
        Ok(n)
    } else {
        Err(invalid("expected a non-negative int"))
    }
}
