//! The shared conversion tree retains NBT numeric widths, float bits, arrays,
//! UTF-16 and JSON numbers. Container insertion order is preserved.

use crate::nbt::{Compound, NbtString, Tag};
use serde_json::{Number, Value as Json};
use std::collections::BTreeMap;

use super::{Error, Result};

pub const MAX_DEPTH: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectType {
    Undefined,
    None,
    Mixed,
    Number,
    End,
    Boolean,
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    JsonNumber,
    ByteArray,
    IntArray,
    LongArray,
    String,
    List,
    Map,
    Null,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    End,
    Null,
    Boolean(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    JsonNumber(Number),
    ByteArray(Vec<u8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
    String(NbtString),
    List(ListType),
    Map(MapType),
}

pub type ListType = Vec<Value>;

#[derive(Clone, Debug, Default)]
pub struct MapType {
    format: Types,
    entries: Vec<(NbtString, Value)>,
    index: BTreeMap<NbtString, usize>,
}

impl PartialEq for MapType {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get_key(key) == Some(value))
    }
}

impl Eq for MapType {}

impl MapType {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_format(format: Types) -> Self {
        Self {
            format,
            ..Self::default()
        }
    }
    pub fn format(&self) -> Types {
        self.format
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&NbtString, &Value)> {
        self.entries.iter().map(|(key, value)| (key, value))
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Value> {
        self.entries.iter_mut().map(|(_, value)| value)
    }

    pub fn into_entries(self) -> impl Iterator<Item = (NbtString, Value)> {
        self.entries.into_iter()
    }

    pub fn get_key(&self, key: &NbtString) -> Option<&Value> {
        Some(&self.entries[*self.index.get(key)?].1)
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.get_key(&key.into())
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let index = *self.index.get(&NbtString::from(key))?;
        Some(&mut self.entries[index].1)
    }
    pub fn insert(&mut self, key: impl Into<NbtString>, value: Value) -> Option<Value> {
        let key = key.into();
        if let Some(&index) = self.index.get(&key) {
            return Some(std::mem::replace(&mut self.entries[index].1, value));
        }
        self.index.insert(key.clone(), self.entries.len());
        self.entries.push((key, value));
        None
    }

    pub fn remove_key(&mut self, key: &NbtString) -> Option<Value> {
        let index = self.index.remove(key)?;
        let (_, value) = self.entries.remove(index);
        for (position, (key, _)) in self.entries.iter().enumerate().skip(index) {
            self.index.insert(key.clone(), position);
        }
        Some(value)
    }
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.remove_key(&key.into())
    }
    pub fn rename(&mut self, from: &str, to: &str) {
        if let Some(value) = self.remove(from) {
            self.insert(to, value);
        }
    }
    pub fn has_type(&self, key: &str, ty: ObjectType) -> bool {
        self.get(key)
            .is_some_and(|value| self.format.matches_type(value, ty))
    }
    pub fn map(&self, key: &str) -> Option<&Self> {
        self.get(key)?.as_map()
    }
    pub fn map_mut(&mut self, key: &str) -> Option<&mut Self> {
        self.get_mut(key)?.as_map_mut()
    }
    pub fn list(&self, key: &str) -> Option<&ListType> {
        self.get(key)?.as_list()
    }
    pub fn list_mut(&mut self, key: &str) -> Option<&mut ListType> {
        self.get_mut(key)?.as_list_mut()
    }
    pub fn typed_list(&self, key: &str, ty: ObjectType) -> Option<&ListType> {
        let list = self.list(key)?;
        let actual = self.format.list_type(list);
        (matches!(actual, ObjectType::None | ObjectType::Undefined) || actual == ty).then_some(list)
    }
    pub fn typed_list_mut(&mut self, key: &str, ty: ObjectType) -> Option<&mut ListType> {
        self.typed_list(key, ty)?;
        self.list_mut(key)
    }
    pub fn list_or_create(&mut self, key: &str, ty: ObjectType) -> Option<&mut ListType> {
        if self.typed_list(key, ty).is_none() {
            self.insert(key, Value::List(Vec::new()));
        }
        self.list_mut(key)
    }
    pub fn string(&self, key: &str) -> Option<String> {
        self.format.string(self.get(key)?)
    }
    pub fn integer(&self, key: &str) -> Option<i32> {
        self.format.integer(self.get(key)?)
    }
    pub fn number(&self, key: &str) -> Option<f64> {
        let value = self.get(key)?;
        value
            .as_f64()
            .or_else(|| self.format.integer(value).map(f64::from))
    }
    pub fn boolean(&self, key: &str) -> bool {
        self.get(key)
            .and_then(|value| self.format.boolean(value))
            .unwrap_or(false)
    }
}

impl<K: Into<NbtString>> FromIterator<(K, Value)> for MapType {
    fn from_iter<T: IntoIterator<Item = (K, Value)>>(entries: T) -> Self {
        let mut result = Self::new();
        for (key, value) in entries {
            result.insert(key, value);
        }
        result
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::String(value.into())
    }
}

impl Value {
    pub fn object_type(&self) -> ObjectType {
        match self {
            Self::End => ObjectType::End,
            Self::Null => ObjectType::Null,
            Self::Boolean(_) => ObjectType::Boolean,
            Self::Byte(_) => ObjectType::Byte,
            Self::Short(_) => ObjectType::Short,
            Self::Int(_) => ObjectType::Int,
            Self::Long(_) => ObjectType::Long,
            Self::Float(_) => ObjectType::Float,
            Self::Double(_) => ObjectType::Double,
            Self::JsonNumber(_) => ObjectType::JsonNumber,
            Self::ByteArray(_) => ObjectType::ByteArray,
            Self::IntArray(_) => ObjectType::IntArray,
            Self::LongArray(_) => ObjectType::LongArray,
            Self::String(_) => ObjectType::String,
            Self::List(_) => ObjectType::List,
            Self::Map(_) => ObjectType::Map,
        }
    }
    pub fn as_map(&self) -> Option<&MapType> {
        if let Self::Map(value) = self {
            Some(value)
        } else {
            None
        }
    }
    pub fn as_map_mut(&mut self) -> Option<&mut MapType> {
        if let Self::Map(value) = self {
            Some(value)
        } else {
            None
        }
    }
    pub fn as_list(&self) -> Option<&ListType> {
        if let Self::List(value) = self {
            Some(value)
        } else {
            None
        }
    }
    pub fn as_list_mut(&mut self) -> Option<&mut ListType> {
        if let Self::List(value) = self {
            Some(value)
        } else {
            None
        }
    }
    pub fn as_string(&self) -> Option<String> {
        if let Self::String(value) = self {
            String::from_utf16(value.as_utf16()).ok()
        } else {
            None
        }
    }
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Long(n) => Some(*n as i32),
            Self::Float(n) => Some(f32::from_bits(*n) as i32),
            Self::Double(n) => Some(f64::from_bits(*n) as i32),
            Self::JsonNumber(n) => n
                .as_i64()
                .map(|n| n as i32)
                .or_else(|| n.as_u64().map(|n| n as i32))
                .or_else(|| n.as_f64().map(|n| n as i32)),
            _ => self.as_f64().map(|n| n as i32),
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Boolean(n) => Some(if *n { 1.0 } else { 0.0 }),
            Self::Byte(n) => Some(f64::from(*n)),
            Self::Short(n) => Some(f64::from(*n)),
            Self::Int(n) => Some(f64::from(*n)),
            Self::Long(n) => Some(*n as f64),
            Self::Float(n) => Some(f64::from(f32::from_bits(*n))),
            Self::Double(n) => Some(f64::from_bits(*n)),
            Self::JsonNumber(n) => n.as_f64(),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        if let Self::Boolean(value) = self {
            Some(*value)
        } else {
            self.as_i32().map(|n| n as i8 != 0)
        }
    }
    pub fn float(value: f32) -> Self {
        Self::Float(value.to_bits())
    }
    pub fn double(value: f64) -> Self {
        Self::Double(value.to_bits())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Types {
    #[default]
    Nbt,
    Json,
    JsonCompressed,
}

impl Types {
    pub fn empty_map(self) -> MapType {
        MapType::with_format(self)
    }

    pub fn empty_list(self) -> ListType {
        Vec::new()
    }

    pub fn list_type(self, list: &[Value]) -> ObjectType {
        match self {
            Self::Nbt => uniform_type(list).unwrap_or(ObjectType::None),
            _ => ObjectType::Undefined,
        }
    }

    pub fn matches_type(self, value: &Value, ty: ObjectType) -> bool {
        use ObjectType as O;

        if ty == O::Undefined {
            return true;
        }
        let actual = value.object_type();
        let numeric = |ty| {
            matches!(
                ty,
                O::Byte
                    | O::Short
                    | O::Int
                    | O::Long
                    | O::Float
                    | O::Double
                    | O::JsonNumber
                    | O::Number
            )
        };
        match self {
            Self::Nbt => actual == ty || (numeric(actual) && matches!(ty, O::Number | O::Boolean)),
            _ => match actual {
                O::Null => false,
                O::String => ty == O::String || (self.compressed() && ty == O::Number),
                O::Boolean => ty == O::Boolean || numeric(ty),
                actual if numeric(actual) => {
                    let actual = if actual == O::JsonNumber {
                        O::Double
                    } else {
                        actual
                    };
                    ty == actual || (self.compressed() && ty == O::String)
                }
                _ => actual == ty,
            },
        }
    }

    pub fn compressed(self) -> bool {
        self == Self::JsonCompressed
    }
    pub fn string(self, value: &Value) -> Option<String> {
        value.as_string().or_else(|| {
            if self.compressed()
                && let Value::JsonNumber(n) = value
            {
                Some(n.to_string())
            } else {
                None
            }
        })
    }
    pub fn integer(self, value: &Value) -> Option<i32> {
        if self == Self::Nbt {
            match value {
                Value::Float(bits) => return Some(nbt_floor(f64::from(f32::from_bits(*bits)))),
                Value::Double(bits) => return Some(nbt_floor(f64::from_bits(*bits))),
                _ => {}
            }
        }
        value.as_i32().or_else(|| {
            if self.compressed() {
                value.as_string()?.parse().ok()
            } else {
                None
            }
        })
    }

    pub fn boolean(self, value: &Value) -> Option<bool> {
        if self == Self::Nbt {
            self.integer(value).map(|value| value as i8 != 0)
        } else {
            value.as_bool()
        }
    }
}

fn nbt_floor(value: f64) -> i32 {
    let integer = value as i32;
    if value < f64::from(integer) {
        integer.wrapping_sub(1)
    } else {
        integer
    }
}

fn guard(depth: usize) -> Result<()> {
    if depth > MAX_DEPTH {
        Err(Error::DepthLimit)
    } else {
        Ok(())
    }
}

pub fn from_nbt(tag: &Tag) -> Result<Value> {
    read_nbt(tag, 0)
}

fn read_nbt(tag: &Tag, depth: usize) -> Result<Value> {
    guard(depth)?;
    Ok(match tag {
        Tag::End => Value::End,
        Tag::Byte(n) => Value::Byte(*n),
        Tag::Short(n) => Value::Short(*n),
        Tag::Int(n) => Value::Int(*n),
        Tag::Long(n) => Value::Long(*n),
        Tag::Float(n) => Value::Float(*n),
        Tag::Double(n) => Value::Double(*n),
        Tag::ByteArray(n) => Value::ByteArray(n.clone()),
        Tag::IntArray(n) => Value::IntArray(n.clone()),
        Tag::LongArray(n) => Value::LongArray(n.clone()),
        Tag::String(n) => Value::String(n.clone()),
        Tag::List(list) => Value::List(
            list.iter()
                .map(|item| read_nbt(item, depth + 1))
                .collect::<Result<_>>()?,
        ),
        Tag::Compound(map) => Value::Map(
            map.iter()
                .map(|(key, item)| Ok((key.clone(), read_nbt(item, depth + 1)?)))
                .collect::<Result<_>>()?,
        ),
    })
}

pub fn to_nbt(value: &Value) -> Result<Tag> {
    write_nbt(value, 0)
}

fn write_nbt(value: &Value, depth: usize) -> Result<Tag> {
    guard(depth)?;
    Ok(match value {
        Value::End => Tag::End,
        Value::Null => return Err(Error::UnsupportedValue("null in NBT")),
        Value::Boolean(n) => Tag::Byte(i8::from(*n)),
        Value::Byte(n) => Tag::Byte(*n),
        Value::Short(n) => Tag::Short(*n),
        Value::Int(n) => Tag::Int(*n),
        Value::Long(n) => Tag::Long(*n),
        Value::Float(n) => Tag::Float(*n),
        Value::Double(n) => Tag::Double(*n),
        Value::ByteArray(n) => Tag::ByteArray(n.clone()),
        Value::IntArray(n) => Tag::IntArray(n.clone()),
        Value::LongArray(n) => Tag::LongArray(n.clone()),
        Value::String(n) => Tag::String(n.clone()),
        Value::JsonNumber(n) => {
            if let Some(n) = exact_i64(n) {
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
                let n = n
                    .as_f64()
                    .ok_or(Error::UnsupportedValue("out-of-range NBT number"))?;
                let single = n as f32;
                if f64::from(single) == n {
                    Tag::Float(single.to_bits())
                } else {
                    Tag::Double(n.to_bits())
                }
            }
        }
        Value::List(list) => {
            let list: Vec<_> = list
                .iter()
                .map(|item| write_nbt(item, depth + 1))
                .collect::<Result<_>>()?;
            if list.contains(&Tag::End) {
                return Err(Error::UnsupportedValue("End in NBT list"));
            }
            Tag::List(list)
        }
        Value::Map(map) => {
            let mut compound = Compound::new();
            for (key, item) in map.iter() {
                if *item == Value::Null && map.format != Types::Nbt {
                    continue;
                }
                let item = write_nbt(item, depth + 1)?;
                if item == Tag::End {
                    return Err(Error::UnsupportedValue("End in compound"));
                }
                compound.insert(key.clone(), item);
            }
            Tag::Compound(compound)
        }
    })
}

pub fn from_json(value: &Json) -> Result<Value> {
    from_json_with_compression(value, false)
}

pub fn from_json_with_compression(value: &Json, compressed: bool) -> Result<Value> {
    let format = if compressed {
        Types::JsonCompressed
    } else {
        Types::Json
    };
    read_json(value, format, 0)
}

fn read_json(value: &Json, format: Types, depth: usize) -> Result<Value> {
    guard(depth)?;
    Ok(match value {
        Json::Null => Value::Null,
        Json::Bool(n) => Value::Boolean(*n),
        Json::Number(n) => Value::JsonNumber(n.clone()),
        Json::String(n) => Value::from(n.as_str()),
        Json::Array(list) => Value::List(
            list.iter()
                .map(|item| read_json(item, format, depth + 1))
                .collect::<Result<_>>()?,
        ),
        Json::Object(map) => {
            let mut fields = format.empty_map();
            for (key, item) in map {
                fields.insert(key.as_str(), read_json(item, format, depth + 1)?);
            }
            Value::Map(fields)
        }
    })
}

fn exact_i64(number: &Number) -> Option<i64> {
    if let Some(value) = number.as_i64() {
        return Some(value);
    }
    let repr = number.as_str();
    let (mantissa, exponent) = if let Some((mantissa, exponent)) = repr.split_once(['e', 'E']) {
        (mantissa, exponent.parse::<i64>().ok()?)
    } else {
        (repr, 0)
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let whole = whole.strip_prefix('-').unwrap_or(whole);
    let digits = whole.bytes().chain(fraction.bytes());
    let leading = digits.clone().take_while(|&byte| byte == b'0').count();
    if leading == whole.len() + fraction.len() {
        return Some(0);
    }
    let position = (whole.len() as i64)
        .checked_add(exponent)?
        .checked_sub(leading as i64)?;
    if !(1..=19).contains(&position) {
        return None;
    }
    let position = position as usize;
    let digits = digits.skip(leading);
    if digits.clone().skip(position).any(|digit| digit != b'0') {
        return None;
    }
    let mut integer = String::with_capacity(position + 1);
    if repr.starts_with('-') {
        integer.push('-');
    }
    integer.extend(
        digits
            .chain(std::iter::repeat(b'0'))
            .take(position)
            .map(char::from),
    );
    integer.parse().ok()
}

pub fn to_json(value: &Value) -> Result<Json> {
    write_json(value, 0)
}

fn json_string(value: &NbtString) -> Result<String> {
    String::from_utf16(value.as_utf16())
        .map_err(|_| Error::UnsupportedValue("unpaired UTF-16 surrogate in JSON"))
}

fn write_json(value: &Value, depth: usize) -> Result<Json> {
    guard(depth)?;
    Ok(match value {
        Value::End => return Err(Error::UnsupportedValue("NBT End in JSON")),
        Value::Null => Json::Null,
        Value::Boolean(n) => Json::Bool(*n),
        Value::Byte(n) => Json::from(*n),
        Value::Short(n) => Json::from(*n),
        Value::Int(n) => Json::from(*n),
        Value::Long(n) => Json::from(*n),
        Value::Float(bits) => {
            let value = f32::from_bits(*bits);
            if !value.is_finite() {
                return Err(Error::UnsupportedValue("non-finite float in JSON"));
            }
            Json::Number(
                format!("{value:?}")
                    .parse()
                    .map_err(|_| Error::UnsupportedValue("invalid float in JSON"))?,
            )
        }
        Value::Double(n) => Json::Number(
            Number::from_f64(f64::from_bits(*n))
                .ok_or(Error::UnsupportedValue("non-finite double in JSON"))?,
        ),
        Value::JsonNumber(n) => Json::Number(n.clone()),
        Value::String(n) => Json::String(json_string(n)?),
        Value::ByteArray(_) | Value::IntArray(_) | Value::LongArray(_) => {
            return Err(Error::UnsupportedValue("NBT primitive array in JSON"));
        }
        Value::List(list) => Json::Array(
            list.iter()
                .map(|item| write_json(item, depth + 1))
                .collect::<Result<_>>()?,
        ),
        Value::Map(map) => Json::Object(
            map.iter()
                .map(|(key, item)| Ok((json_string(key)?, write_json(item, depth + 1)?)))
                .collect::<Result<_>>()?,
        ),
    })
}

pub(crate) fn check_nbt_depth(tag: &Tag) -> Result<()> {
    let mut stack = vec![(tag, 0)];
    while let Some((tag, depth)) = stack.pop() {
        guard(depth)?;
        match tag {
            Tag::List(items) => stack.extend(items.iter().map(|item| (item, depth + 1))),
            Tag::Compound(fields) => stack.extend(fields.iter().map(|(_, item)| (item, depth + 1))),
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn check_json_depth(value: &Json) -> Result<()> {
    let mut stack = vec![(value, 0)];
    while let Some((value, depth)) = stack.pop() {
        guard(depth)?;
        match value {
            Json::Array(items) => stack.extend(items.iter().map(|item| (item, depth + 1))),
            Json::Object(fields) => stack.extend(fields.values().map(|item| (item, depth + 1))),
            _ => {}
        }
    }
    Ok(())
}

pub fn uniform_type(list: &[Value]) -> Option<ObjectType> {
    let first = list.first()?.object_type();
    if list.iter().all(|item| item.object_type() == first) {
        Some(first)
    } else {
        Some(ObjectType::Mixed)
    }
}

pub(crate) fn check_value_depth(value: &Value) -> Result<()> {
    let mut stack = vec![(value, 0)];
    while let Some((value, depth)) = stack.pop() {
        guard(depth)?;
        match value {
            Value::List(items) => stack.extend(items.iter().map(|item| (item, depth + 1))),
            Value::Map(fields) => stack.extend(fields.iter().map(|(_, item)| (item, depth + 1))),
            _ => {}
        }
    }
    Ok(())
}
