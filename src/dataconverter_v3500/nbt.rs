use std::collections::BTreeMap;

pub type MapTag = BTreeMap<std::string::String, NbtValue>;

/// An owned NBT tree. Floating point tags retain their wire bits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NbtValue {
    #[default]
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    ByteArray(Vec<u8>),
    String(std::string::String),
    List(Vec<Self>),
    Compound(MapTag),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

use NbtValue::*;

impl NbtValue {
    pub fn as_map(&self) -> Option<&MapTag> {
        if let Compound(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub fn as_map_mut(&mut self) -> Option<&mut MapTag> {
        if let Compound(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub fn as_list(&self) -> Option<&[Self]> {
        if let List(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub fn as_list_mut(&mut self) -> Option<&mut Vec<Self>> {
        if let List(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        if let String(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        Some(match *self {
            Byte(n) => f64::from(n),
            Short(n) => f64::from(n),
            Int(n) => f64::from(n),
            Long(n) => n as f64,
            Float(n) => f64::from(f32::from_bits(n)),
            Double(n) => f64::from_bits(n),
            _ => return None,
        })
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Long(n) => Some(n),
            _ => self.as_f64().map(|n| n as i64),
        }
    }
}

macro_rules! from_value {
    ($($ty:ty => $variant:ident),* $(,)?) => {$(
        impl From<$ty> for NbtValue {
            fn from(value: $ty) -> Self { Self::$variant(value) }
        }
    )*};
}

from_value!(i8 => Byte, i16 => Short, i32 => Int, i64 => Long,
    std::string::String => String, MapTag => Compound, Vec<NbtValue> => List,
    Vec<i32> => IntArray, Vec<i64> => LongArray);

impl From<&str> for NbtValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}
impl From<bool> for NbtValue {
    fn from(value: bool) -> Self {
        Self::Byte(i8::from(value))
    }
}
impl From<f32> for NbtValue {
    fn from(value: f32) -> Self {
        Self::Float(value.to_bits())
    }
}
impl From<f64> for NbtValue {
    fn from(value: f64) -> Self {
        Self::Double(value.to_bits())
    }
}

pub(super) trait MapExt {
    fn set(&mut self, key: impl Into<std::string::String>, value: impl Into<NbtValue>);
    fn map(&self, key: &str) -> Option<&MapTag>;
    fn map_mut(&mut self, key: &str) -> Option<&mut MapTag>;
    fn list(&self, key: &str) -> &[NbtValue];
    fn list_mut(&mut self, key: &str) -> Option<&mut Vec<NbtValue>>;
    fn maps_mut(&mut self, key: &str) -> impl Iterator<Item = &mut MapTag>;
    fn str(&self, key: &str) -> &str;
    fn number(&self, key: &str) -> Option<f64>;
    fn int(&self, key: &str, default: i32) -> i32;
    fn flag(&self, key: &str) -> bool;
    fn rename(&mut self, old: &str, new: &str);
    fn rename_all(&mut self, pairs: &[(&str, &str)]);
}

impl MapExt for MapTag {
    fn set(&mut self, key: impl Into<std::string::String>, value: impl Into<NbtValue>) {
        self.insert(key.into(), value.into());
    }
    fn map(&self, key: &str) -> Option<&MapTag> {
        self.get(key)?.as_map()
    }
    fn map_mut(&mut self, key: &str) -> Option<&mut MapTag> {
        self.get_mut(key)?.as_map_mut()
    }
    fn list(&self, key: &str) -> &[NbtValue] {
        self.get(key)
            .and_then(NbtValue::as_list)
            .unwrap_or_default()
    }
    fn list_mut(&mut self, key: &str) -> Option<&mut Vec<NbtValue>> {
        self.get_mut(key)?.as_list_mut()
    }
    fn maps_mut(&mut self, key: &str) -> impl Iterator<Item = &mut MapTag> {
        self.list_mut(key)
            .into_iter()
            .flatten()
            .filter_map(NbtValue::as_map_mut)
    }
    fn str(&self, key: &str) -> &str {
        self.get(key).and_then(NbtValue::as_str).unwrap_or_default()
    }
    fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.as_f64()
    }
    fn int(&self, key: &str, default: i32) -> i32 {
        match self.get(key) {
            Some(Long(n)) => *n as i32,
            Some(tag) => tag.as_f64().map_or(default, |n| n as i32),
            None => default,
        }
    }
    fn flag(&self, key: &str) -> bool {
        self.int(key, 0) as i8 != 0
    }
    fn rename(&mut self, old: &str, new: &str) {
        if let Some(value) = self.remove(old) {
            self.set(new, value);
        }
    }
    fn rename_all(&mut self, pairs: &[(&str, &str)]) {
        for &(old, new) in pairs {
            self.rename(old, new);
        }
    }
}

pub(super) fn tag_map<const N: usize>(entries: [(&str, NbtValue); N]) -> MapTag {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}

pub(super) fn namespaced(id: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let path = id.strip_prefix(':').unwrap_or(id);
    if path
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-/".contains(&b))
    {
        Cow::Owned(format!("minecraft:{path}"))
    } else {
        Cow::Borrowed(id)
    }
}

pub(super) fn lookup<'a>(table: &[(&str, &'a str)], key: &str) -> Option<&'a str> {
    table
        .iter()
        .find_map(|&(old, new)| (old == key).then_some(new))
}

pub(super) fn rename_string(
    data: &mut MapTag,
    field: &str,
    f: impl FnOnce(&str) -> Option<std::string::String>,
) {
    if let Some(next) = data.get(field).and_then(NbtValue::as_str).and_then(f) {
        data.set(field, next);
    }
}

pub(super) fn rename_keys(data: &mut MapTag, f: impl Fn(&str) -> Option<std::string::String>) {
    let renames: Vec<_> = data
        .keys()
        .filter_map(|old| Some((old.clone(), f(old)?)))
        .collect();
    let values: Vec<_> = renames
        .into_iter()
        .filter_map(|(old, new)| Some((new, data.remove(&old)?)))
        .collect();
    data.extend(values);
}

macro_rules! compound {
    ($($key:literal : $value:expr),* $(,)?) => {
        tag_map([$(($key, NbtValue::from($value))),*])
    };
}
