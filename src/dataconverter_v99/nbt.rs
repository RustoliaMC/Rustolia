use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapTag {
    entries: BTreeMap<std::string::String, NbtValue>,
    raw_keys: BTreeMap<Vec<u16>, NbtValue>,
}

impl MapTag {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn insert(
        &mut self,
        key: impl Into<std::string::String>,
        value: NbtValue,
    ) -> Option<NbtValue> {
        self.entries.insert(key.into(), value)
    }
    pub fn set(&mut self, key: impl Into<std::string::String>, value: impl Into<NbtValue>) {
        self.insert(key, value.into());
    }
    pub fn map(&self, key: &str) -> Option<&Self> {
        self.get(key)?.as_map()
    }
    pub fn map_mut(&mut self, key: &str) -> Option<&mut Self> {
        self.get_mut(key)?.as_map_mut()
    }
    pub fn map_or_create(&mut self, key: &str) -> &mut Self {
        let entry = self.entries.entry(key.into()).or_default();
        if !matches!(entry, Compound(_)) {
            *entry = Compound(Self::new());
        }
        match entry {
            Compound(map) => map,
            _ => unreachable!(),
        }
    }
    pub fn list(&self, key: &str) -> Option<&[NbtValue]> {
        self.get(key)?.as_list()
    }
    pub fn list_mut(&mut self, key: &str) -> Option<&mut Vec<NbtValue>> {
        self.get_mut(key)?.as_list_mut()
    }
    pub fn maps_mut(&mut self, key: &str) -> impl Iterator<Item = &mut Self> {
        self.list_mut(key)
            .into_iter()
            .flatten()
            .filter_map(NbtValue::as_map_mut)
    }
    pub fn string(&self, key: &str) -> Option<std::string::String> {
        self.get(key)?.as_string()
    }
    pub fn str(&self, key: &str) -> &str {
        self.get(key).and_then(NbtValue::as_str).unwrap_or_default()
    }
    pub fn integer(&self, key: &str) -> Option<i32> {
        self.get(key)?.as_i32()
    }
    pub fn int(&self, key: &str) -> i32 {
        self.integer(key).unwrap_or_default()
    }
    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.as_f64()
    }
    pub fn boolean(&self, key: &str) -> bool {
        self.int(key) as i8 != 0
    }
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(value) = self.remove(old) {
            self.insert(new, value);
        }
    }
    /// Inserts a Java NBT key, preserving isolated UTF-16 surrogates.
    pub fn insert_utf16(&mut self, key: &[u16], value: NbtValue) {
        match std::string::String::from_utf16(key) {
            Ok(key) => {
                self.insert(key, value);
            }
            Err(_) => {
                self.raw_keys.insert(key.to_vec(), value);
            }
        }
    }
    pub fn raw_keys(&self) -> impl Iterator<Item = (&[u16], &NbtValue)> {
        self.raw_keys
            .iter()
            .map(|(key, value)| (key.as_slice(), value))
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.raw_keys.is_empty()
    }
    pub(crate) fn take_text_keys(&mut self) -> BTreeMap<std::string::String, NbtValue> {
        std::mem::take(&mut self.entries)
    }
    /// Iterates over keys representable as Rust strings.
    pub fn into_entries(self) -> impl Iterator<Item = (std::string::String, NbtValue)> {
        self.entries.into_iter()
    }
    pub fn get(&self, key: &str) -> Option<&NbtValue> {
        self.entries.get(key)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut NbtValue> {
        self.entries.get_mut(key)
    }
    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }
    pub fn remove(&mut self, key: &str) -> Option<NbtValue> {
        self.entries.remove(key)
    }
    pub fn len(&self) -> usize {
        self.entries.len() + self.raw_keys.len()
    }
    pub fn keys(&self) -> impl Iterator<Item = &std::string::String> {
        self.entries.keys()
    }
    pub(crate) fn iter_mut(
        &mut self,
    ) -> impl Iterator<Item = (&std::string::String, &mut NbtValue)> {
        self.entries.iter_mut()
    }
    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut NbtValue> {
        self.entries.values_mut().chain(self.raw_keys.values_mut())
    }
}

impl<K: Into<std::string::String>> FromIterator<(K, NbtValue)> for MapTag {
    fn from_iter<T: IntoIterator<Item = (K, NbtValue)>>(entries: T) -> Self {
        Self {
            entries: entries.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            raw_keys: BTreeMap::new(),
        }
    }
}

/// An owned NBT tree. Floating point tags retain their wire bits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NbtValue {
    #[default]
    End,
    Null,
    Boolean(bool),
    JsonNumber(std::string::String),
    Utf16(Vec<u16>),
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
    pub fn from_utf16(input: &[u16]) -> Self {
        match std::string::String::from_utf16(input) {
            Ok(text) => Self::String(text),
            Err(_) => Self::Utf16(input.to_vec()),
        }
    }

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
            Boolean(n) => f64::from(u8::from(n)),
            JsonNumber(ref n) => n.parse().ok()?,
            Byte(n) => f64::from(n),
            Short(n) => f64::from(n),
            Int(n) => f64::from(n),
            Long(n) => n as f64,
            Float(n) => f64::from(f32::from_bits(n)),
            Double(n) => f64::from_bits(n),
            _ => return None,
        })
    }

    pub fn as_string(&self) -> Option<std::string::String> {
        self.as_str().map(str::to_owned)
    }
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Float(_) | Self::Double(_) => {
                let value = self.as_f64()?;
                let integer = value as i32;
                Some(if value < f64::from(integer) {
                    integer.wrapping_sub(1)
                } else {
                    integer
                })
            }
            _ => self.java_int(),
        }
    }

    pub(crate) fn java_int(&self) -> Option<i32> {
        match self {
            Long(n) => Some(*n as i32),
            JsonNumber(n) => n
                .parse::<i64>()
                .map(|n| n as i32)
                .ok()
                .or_else(|| n.parse::<u64>().map(|n| n as i32).ok())
                .or_else(|| n.parse::<f64>().map(|n| n as i32).ok()),
            _ => self.as_f64().map(|n| n as i32),
        }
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
