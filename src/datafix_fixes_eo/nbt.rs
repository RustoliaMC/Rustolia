use std::collections::BTreeMap;

pub type MapTag = BTreeMap<String, Dynamic>;

/// An owned NBT value. Floating-point values retain their wire bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dynamic {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    String(String),
    List(Vec<Dynamic>),
    Compound(MapTag),
    ByteArray(Vec<i8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Dynamic {
    pub fn compound<const N: usize>(fields: [(&str, Self); N]) -> Self {
        Self::Compound(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    pub fn string(value: impl Into<String>) -> Self {
        Self::String(value.into())
    }
    pub fn float(value: f32) -> Self {
        Self::Float(value.to_bits())
    }
    pub fn double(value: f64) -> Self {
        Self::Double(value.to_bits())
    }
    pub fn boolean(value: bool) -> Self {
        Self::Byte(i8::from(value))
    }
    pub fn empty_map() -> Self {
        Self::Compound(MapTag::new())
    }

    pub fn as_map(&self) -> Option<&MapTag> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_map_mut(&mut self) -> Option<&mut MapTag> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(value) => Some(value),
            _ => None,
        }
    }

    pub(super) fn as_longs(&self) -> Option<Vec<i64>> {
        match self {
            Self::LongArray(values) => Some(values.clone()),
            Self::IntArray(values) => Some(values.iter().map(|&n| i64::from(n)).collect()),
            Self::ByteArray(values) => Some(values.iter().map(|&n| i64::from(n)).collect()),
            Self::List(values) => values.iter().map(Self::as_i64).collect(),
            _ => None,
        }
    }

    pub(super) fn elements(&self) -> Option<std::borrow::Cow<'_, [Self]>> {
        use std::borrow::Cow;
        match self {
            Self::List(values) => Some(Cow::Borrowed(values)),
            Self::ByteArray(values) => {
                Some(Cow::Owned(values.iter().copied().map(Self::Byte).collect()))
            }
            Self::IntArray(values) => {
                Some(Cow::Owned(values.iter().copied().map(Self::Int).collect()))
            }
            Self::LongArray(values) => {
                Some(Cow::Owned(values.iter().copied().map(Self::Long).collect()))
            }
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Byte(n) => Some((*n).into()),
            Self::Short(n) => Some((*n).into()),
            Self::Int(n) => Some((*n).into()),
            Self::Long(n) => Some(*n as f64),
            Self::Float(n) => Some(f32::from_bits(*n).into()),
            Self::Double(n) => Some(f64::from_bits(*n)),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Long(n) => Some(*n as i32),
            _ => self.as_f64().map(|n| n as i32),
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Long(n) => Some(*n),
            _ => self.as_f64().map(|n| n as i64),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_map()?.get(key)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Self> {
        self.as_map_mut()?.get_mut(key)
    }
    pub fn set(&mut self, key: &str, value: Self) {
        if let Some(map) = self.as_map_mut() {
            map.insert(key.to_owned(), value);
        }
    }
    pub fn remove(&mut self, key: &str) -> Option<Self> {
        self.as_map_mut()?.remove(key)
    }
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(value) = self.remove(old) {
            self.set(new, value);
        }
    }

    pub(super) fn update(&mut self, key: &str, f: impl FnOnce(&mut Self)) {
        if let Some(value) = self.get_mut(key) {
            f(value);
        }
    }

    pub(super) fn each(&mut self, f: impl FnMut(&mut Self)) {
        if let Self::List(values) = self {
            values.iter_mut().for_each(f);
        }
    }

    pub(super) fn str(&self, key: &str) -> &str {
        self.get(key).and_then(Self::as_str).unwrap_or_default()
    }

    pub(super) fn int(&self, key: &str, default: i32) -> i32 {
        self.get(key).and_then(Self::as_i32).unwrap_or(default)
    }

    pub(super) fn long(&self, key: &str, default: i64) -> i64 {
        self.get(key).and_then(Self::as_i64).unwrap_or(default)
    }

    pub(super) fn number(&self, key: &str, default: f64) -> f64 {
        self.get(key).and_then(Self::as_f64).unwrap_or(default)
    }

    pub(super) fn flag(&self, key: &str, default: bool) -> bool {
        self.get(key)
            .and_then(Self::as_f64)
            .map_or(default, |n| n != 0.0)
    }

    pub(super) fn list(&self, key: &str) -> &[Self] {
        self.get(key).and_then(Self::as_list).unwrap_or_default()
    }

    pub(super) fn remove_fields(&mut self, keys: &[&str]) {
        for key in keys {
            self.remove(key);
        }
    }

    pub(super) fn renames(&mut self, keys: &[(&str, &str)]) {
        for &(old, new) in keys {
            self.rename(old, new);
        }
    }

    pub(super) fn move_field(&mut self, old: &str, target: &mut Self, new: &str) {
        if let Some(value) = self.remove(old) {
            target.set(new, value);
        }
    }
}

pub(super) fn namespaced(id: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let (namespace, path) = id.split_once(':').unwrap_or(("", id));
    if !namespace
        .bytes()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c))
        || !path
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-/".contains(&c))
        || !namespace.is_empty()
    {
        Cow::Borrowed(id)
    } else {
        Cow::Owned(format!("minecraft:{path}"))
    }
}

pub(super) const DYES: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

pub(super) fn dye(id: i32) -> &'static str {
    DYES.get(id as usize).copied().unwrap_or("white")
}
