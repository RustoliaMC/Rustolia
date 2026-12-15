use super::{CodecError, Result, identifier};
use crate::nbt::{Compound, NbtString, Tag};
use serde_json::{Number, Value};
use std::{borrow::Cow, collections::BTreeSet};

#[derive(Clone, Debug)]
pub(crate) enum Node {
    Null,
    Bool(bool),
    Number(Number),
    String(NbtString),
    List(Vec<Self>),
    Map(Fields),
    Atom(Tag),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Fields(Vec<(NbtString, Node)>, bool);

impl Fields {
    pub fn put(&mut self, key: &str, node: Node) {
        self.0.push((key.into(), node));
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        self.0
            .iter()
            .find_map(|(k, n)| (k == &key && !matches!(n, Node::Null)).then_some(n))
    }

    pub fn required(&self, key: &str) -> Result<&Node> {
        self.get(key)
            .ok_or_else(|| CodecError::new(format!("missing field {key}")))
    }

    pub fn string(&self, key: &str) -> Result<String> {
        self.required(key)?.string()
    }

    pub fn optional<T>(
        &self,
        key: &str,
        decode: impl FnOnce(&Node) -> Result<T>,
    ) -> Result<Option<T>> {
        self.get(key).map(decode).transpose()
    }

    pub fn lenient<T>(&self, key: &str, decode: impl FnOnce(&Node) -> Result<T>) -> Option<T> {
        self.optional(key, decode).ok().flatten()
    }

    pub fn dispatch<T>(
        &self,
        field: &str,
        kinds: &[&str],
        decode: impl Fn(&str) -> Result<T>,
    ) -> Result<T> {
        if let Some(kind) = self.get(field) {
            return decode(&kind.string()?);
        }
        kinds
            .iter()
            .find_map(|kind| decode(kind).ok())
            .ok_or_else(|| CodecError::new(format!("no matching {field} codec")))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&NbtString, &Node)> {
        self.0.iter().map(|(key, value)| (key, value))
    }
}

impl Node {
    pub fn text(text: impl AsRef<str>) -> Self {
        Self::String(text.as_ref().into())
    }

    pub fn int(value: i32) -> Self {
        Self::Atom(Tag::Int(value))
    }

    pub fn from_json(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Number(n) => Self::Number(n.clone()),
            Value::String(s) => Self::text(s),
            Value::Array(list) => Self::List(list.iter().map(Self::from_json).collect()),
            Value::Object(map) => Self::Map(Fields(
                map.iter()
                    .map(|(k, v)| (k.as_str().into(), Self::from_json(v)))
                    .collect(),
                false,
            )),
        }
    }

    pub fn from_nbt(tag: &Tag) -> Self {
        match tag {
            Tag::End => Self::Null,
            Tag::String(s) => Self::String(s.clone()),
            Tag::List(list) => Self::List(list.iter().map(Self::from_nbt).collect()),
            Tag::Compound(map) => Self::Map(Fields(
                map.iter()
                    .map(|(k, v)| (k.clone(), Self::from_nbt(v)))
                    .collect(),
                true,
            )),
            _ => Self::Atom(tag.clone()),
        }
    }

    pub fn into_json(self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(b) => Value::Bool(b),
            Self::Number(n) => Value::Number(n),
            Self::String(s) => Value::String(s.to_string_lossy()),
            Self::List(list) => Value::Array(list.into_iter().map(Self::into_json).collect()),
            Self::Map(fields) => Value::Object(
                fields
                    .0
                    .into_iter()
                    .map(|(k, v)| (k.to_string_lossy(), v.into_json()))
                    .collect(),
            ),
            Self::Atom(tag) => match tag {
                Tag::Byte(v) => v.into(),
                Tag::Short(v) => v.into(),
                Tag::Int(v) => v.into(),
                Tag::Long(v) => v.into(),
                Tag::Float(v) => json_float(f32::from_bits(v).into()),
                Tag::Double(v) => json_float(f64::from_bits(v)),
                Tag::ByteArray(v) => {
                    Value::Array(v.into_iter().map(|b| (b as i8).into()).collect())
                }
                Tag::IntArray(v) => Value::Array(v.into_iter().map(Value::from).collect()),
                Tag::LongArray(v) => Value::Array(v.into_iter().map(Value::from).collect()),
                _ => Self::from_nbt(&tag).into_json(),
            },
        }
    }

    pub fn into_nbt(self) -> Result<Tag> {
        Ok(match self {
            Self::Null => Tag::End,
            Self::Bool(b) => Tag::Byte(i8::from(b)),
            Self::Number(n) => {
                let decimal = n.to_string();
                let value = decimal
                    .parse::<f64>()
                    .map_err(|_| CodecError::new("invalid decimal number"))?;
                if let Some(n) = n.as_i64().or_else(|| exact_long(&decimal)) {
                    if let Ok(n) = i8::try_from(n) {
                        Tag::Byte(n)
                    } else if let Ok(n) = i16::try_from(n) {
                        Tag::Short(n)
                    } else if let Ok(n) = i32::try_from(n) {
                        Tag::Int(n)
                    } else {
                        Tag::Long(n)
                    }
                } else if f64::from(value as f32) == value {
                    Tag::Float((value as f32).to_bits())
                } else {
                    Tag::Double(value.to_bits())
                }
            }
            Self::String(s) => Tag::String(s),
            Self::List(list) => Tag::List(
                list.into_iter()
                    .map(Self::into_nbt)
                    .collect::<Result<_>>()?,
            ),
            Self::Map(fields) => {
                let mut entries = Vec::with_capacity(fields.0.len());
                for (key, node) in fields.0 {
                    let tag = node.into_nbt()?;
                    if tag != Tag::End {
                        entries.push((key, tag));
                    }
                }
                Tag::Compound(if fields.1 {
                    entries.into_iter().collect()
                } else {
                    canvas_compound(entries)
                })
            }
            Self::Atom(tag) => tag,
        })
    }

    pub fn fields(&self) -> Result<&Fields> {
        match self {
            Self::Map(fields) => Ok(fields),
            _ => Err(CodecError::new("expected an object")),
        }
    }

    pub fn list(&self) -> Result<&[Self]> {
        match self {
            Self::List(list) => Ok(list),
            _ => Err(CodecError::new("expected a list")),
        }
    }

    pub fn collection(&self) -> Result<Cow<'_, [Self]>> {
        Ok(match self {
            Self::Atom(Tag::ByteArray(values)) => Cow::Owned(
                values
                    .iter()
                    .map(|v| Self::Atom(Tag::Byte(*v as i8)))
                    .collect(),
            ),
            Self::Atom(Tag::IntArray(values)) => {
                Cow::Owned(values.iter().map(|v| Self::Atom(Tag::Int(*v))).collect())
            }
            Self::Atom(Tag::LongArray(values)) => {
                Cow::Owned(values.iter().map(|v| Self::Atom(Tag::Long(*v))).collect())
            }
            _ => Cow::Borrowed(self.list()?),
        })
    }

    pub fn string(&self) -> Result<String> {
        match self {
            Self::String(value) => Ok(value.to_string_lossy()),
            _ => Err(CodecError::new("expected a string")),
        }
    }

    pub fn and_then_string(&self, validate: impl FnOnce(&str) -> Result<()>) -> Result<String> {
        let text = self.string()?;
        validate(&text)?;
        Ok(text)
    }

    pub fn identifier(&self) -> Result<String> {
        identifier(&self.string()?)
    }

    pub fn boolean(&self) -> Result<bool> {
        match self {
            Self::Bool(value) => Ok(*value),
            Self::Atom(Tag::Double(bits)) => Ok(f64::from_bits(*bits) != 0.0),
            Self::Atom(_) => Ok(self.float()? != 0.0),
            _ => Err(CodecError::new("expected a boolean")),
        }
    }

    pub fn int_value(&self) -> Result<i32> {
        match self {
            Self::Number(n) => n
                .as_i64()
                .map(|v| v as i32)
                .or_else(|| n.as_f64().map(|v| v as i64 as i32)),
            Self::Atom(Tag::Byte(v)) => Some(i32::from(*v)),
            Self::Atom(Tag::Short(v)) => Some(i32::from(*v)),
            Self::Atom(Tag::Int(v)) => Some(*v),
            Self::Atom(Tag::Long(v)) => Some(*v as i32),
            Self::Atom(Tag::Float(v)) => Some(f32::from_bits(*v) as i32),
            Self::Atom(Tag::Double(v)) => Some(f64::from_bits(*v) as i32),
            _ => None,
        }
        .ok_or_else(|| CodecError::new("expected a number"))
    }

    pub fn float(&self) -> Result<f32> {
        match self {
            Self::Number(n) => n
                .as_f64()
                .map(|v| v as f32)
                .ok_or_else(|| CodecError::new("expected a number")),
            Self::Atom(Tag::Float(v)) => Ok(f32::from_bits(*v)),
            Self::Atom(Tag::Double(v)) => Ok(f64::from_bits(*v) as f32),
            Self::Atom(Tag::Long(v)) => Ok(*v as f32),
            _ => Ok(self.int_value()? as f32),
        }
    }
}

// JsonOps chooses the narrowest type after an exact decimal-to-long conversion.
fn exact_long(number: &str) -> Option<i64> {
    let (negative, number) = number
        .strip_prefix('-')
        .map_or((false, number), |n| (true, n));
    let (base, exponent) = match number.split_once(['e', 'E']) {
        Some((base, exp)) => (base, exp.parse::<i64>().ok()?),
        None => (number, 0),
    };
    let (whole, fraction) = base.split_once('.').unwrap_or((base, ""));
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    let scale = exponent.checked_sub(fraction.len() as i64)?;
    let zeros = scale.max(0);
    let places = (digits.len() as i64).checked_add(scale)?;
    if !(1..=19).contains(&places) {
        return None;
    }
    let significant = &digits[..digits.len().min(places as usize)];
    if !digits[significant.len()..].bytes().all(|b| b == b'0') {
        return None;
    }
    let unsigned = significant.parse::<i128>().ok()? * 10i128.pow(zeros as u32);
    i64::try_from(if negative { -unsigned } else { unsigned }).ok()
}

// Canvas builds codec compounds in an open hash table and writes its slots backwards.
fn canvas_compound(entries: Vec<(NbtString, Tag)>) -> Compound {
    fn place(free: &mut BTreeSet<usize>, slots: &mut [Option<usize>], index: usize, hash: usize) {
        let start = hash & (slots.len() - 1);
        let slot = *free.range(start..).next().or_else(|| free.first()).unwrap();
        slots[slot] = Some(index);
        free.remove(&slot);
    }
    let mut slots = vec![None; 16];
    let mut free = (0..16).collect::<BTreeSet<_>>();
    let mut hashes = Vec::with_capacity(entries.len());
    for (index, (key, _)) in entries.iter().enumerate() {
        let hash = key
            .as_utf16()
            .iter()
            .fold(0u32, |h, &c| h.wrapping_mul(31).wrapping_add(c.into()));
        let hash = hash.wrapping_mul(0x9e37_79b9);
        let hash = (hash ^ (hash >> 16)) as usize;
        hashes.push(hash);
        place(&mut free, &mut slots, index, hash);
        if index + 1 > (slots.len() * 4).div_ceil(5) {
            let mut bigger = vec![None; slots.len() * 2];
            free = (0..bigger.len()).collect();
            for old in slots.into_iter().rev().flatten() {
                place(&mut free, &mut bigger, old, hashes[old]);
            }
            slots = bigger;
        }
    }
    let mut entries: Vec<_> = entries.into_iter().map(Some).collect();
    slots
        .into_iter()
        .rev()
        .flatten()
        .filter_map(|index| entries[index].take())
        .collect()
}

fn json_float(v: f64) -> Value {
    Number::from_f64(v).map_or(Value::Null, Value::Number)
}

pub(crate) fn numeric_text(tag: &Tag) -> String {
    fn float(f: impl std::fmt::Display + std::fmt::LowerExp, value: f64) -> String {
        if !value.is_finite() {
            return if value.is_nan() {
                "NaN"
            } else if value.is_sign_negative() {
                "-Infinity"
            } else {
                "Infinity"
            }
            .into();
        }
        if value != 0.0 && !(0.001..1.0e7).contains(&value.abs()) {
            let text = format!("{f:e}");
            if let Some((digits, exponent)) = text.split_once('e') {
                let point = if digits.contains('.') { "" } else { ".0" };
                return format!("{digits}{point}E{exponent}");
            }
        }
        let mut text = f.to_string();
        if !text.contains('.') {
            text.push_str(".0");
        }
        text
    }
    match tag {
        Tag::Byte(v) => v.to_string(),
        Tag::Short(v) => v.to_string(),
        Tag::Int(v) => v.to_string(),
        Tag::Long(v) => v.to_string(),
        Tag::Float(v) => {
            let number = f32::from_bits(*v);
            float(number, f64::from(number))
        }
        Tag::Double(v) => {
            let number = f64::from_bits(*v);
            float(number, number)
        }
        _ => String::new(),
    }
}
