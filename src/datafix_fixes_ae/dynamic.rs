use std::collections::BTreeMap;

pub type MapTag = BTreeMap<String, Dynamic>;

/// NBT values used by the fixes. Bytes also represent NBT booleans.
#[derive(Clone, Debug, PartialEq)]
pub enum Dynamic {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    ByteArray(Vec<i8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
    List(Vec<Self>),
    Compound(MapTag),
}

impl Dynamic {
    pub fn compound<const N: usize>(fields: [(&str, Self); N]) -> Self {
        Self::Compound(
            fields
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
        )
    }

    pub fn as_map(&self) -> Option<&MapTag> {
        match self {
            Self::Compound(fields) => Some(fields),
            _ => None,
        }
    }

    pub fn as_map_mut(&mut self) -> Option<&mut MapTag> {
        match self {
            Self::Compound(fields) => Some(fields),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::Byte(v) => Some(v.into()),
            Self::Short(v) => Some(v.into()),
            Self::Int(v) => Some(v.into()),
            Self::Long(v) => Some(v as f64),
            Self::Float(v) => Some(v.into()),
            Self::Double(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Long(v) => Some(v),
            _ => self.as_f64().map(|value| value as i64),
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match *self {
            Self::Float(v) => Some(v as i32),
            Self::Double(v) => Some(v as i32),
            _ => self.as_i64().map(|value| value as i32),
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        self.as_f64().map(|value| value != 0.0)
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_map()?.get(key)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Self> {
        self.as_map_mut()?.get_mut(key)
    }

    pub fn set(&mut self, key: &str, value: Self) {
        if let Some(map) = self.as_map_mut() {
            map.insert(key.into(), value);
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Self> {
        self.as_map_mut()?.remove(key)
    }

    pub(crate) fn string(&self, key: &str) -> &str {
        self.get(key).and_then(Self::as_str).unwrap_or_default()
    }
    pub(crate) fn int(&self, key: &str, default: i32) -> i32 {
        self.get(key).and_then(Self::as_i32).unwrap_or(default)
    }
    pub(crate) fn long(&self, key: &str, default: i64) -> i64 {
        self.get(key).and_then(Self::as_i64).unwrap_or(default)
    }
    pub(crate) fn boolean(&self, key: &str, default: bool) -> bool {
        self.get(key).and_then(Self::as_bool).unwrap_or(default)
    }
    pub(crate) fn number(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Self::as_f64)
    }
    pub(crate) fn update(&mut self, key: &str, update: impl FnOnce(&mut Self)) {
        if let Some(value) = self.get_mut(key) {
            update(value);
        }
    }
    pub(crate) fn rename(&mut self, old: &str, new: &str) {
        self.rename_with(old, new, |_| {});
    }
    pub(crate) fn rename_with(&mut self, old: &str, new: &str, update: impl FnOnce(&mut Self)) {
        if let Some(mut value) = self.remove(old) {
            update(&mut value);
            self.set(new, value);
        }
    }
    pub(crate) fn rename_fields(&mut self, pairs: &[(&str, &str)]) {
        for &(old, new) in pairs {
            self.rename(old, new);
        }
    }
    pub(crate) fn each(&mut self, mut update: impl FnMut(&mut Self)) {
        if let Self::List(list) = self {
            list.iter_mut().for_each(&mut update);
        }
    }
    pub(crate) fn list(&self, key: &str) -> &[Self] {
        self.get(key).and_then(Self::as_list).unwrap_or_default()
    }
    pub(crate) fn id_is(&self, id: &str) -> bool {
        let actual = self.string("id");
        actual == id
            || id
                .strip_prefix("minecraft:")
                .is_some_and(|path| actual == path)
    }
}

impl From<&str> for Dynamic {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}
impl From<String> for Dynamic {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}
impl From<bool> for Dynamic {
    fn from(value: bool) -> Self {
        Self::Byte(i8::from(value))
    }
}

pub(crate) fn namespaced(id: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let valid_path = |path: &str| {
        path.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"/._-".contains(&c))
    };
    match id.split_once(':') {
        None if valid_path(id) => Cow::Owned(format!("minecraft:{id}")),
        Some(("", path)) if valid_path(path) => Cow::Owned(format!("minecraft:{path}")),
        _ => Cow::Borrowed(id),
    }
}

pub(crate) fn lookup<'a>(key: &'a str, pairs: &[(&str, &'a str)]) -> &'a str {
    pairs
        .iter()
        .find_map(|&(old, new)| (old == key).then_some(new))
        .unwrap_or(key)
}
