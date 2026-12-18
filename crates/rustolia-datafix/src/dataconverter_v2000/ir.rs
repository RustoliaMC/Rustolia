use std::collections::BTreeMap;

pub type MapTag = BTreeMap<String, Tag>;

/// NBT values. Float and double variants retain their wire bits.
/// Null, Boolean, and JsonNumber also carry JSON values from the host engine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Tag {
    End,
    Null,
    Boolean(bool),
    JsonNumber(String),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Self>),
    Compound(MapTag),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl From<&str> for Tag {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}

impl From<MapTag> for Tag {
    fn from(value: MapTag) -> Self {
        Self::Compound(value)
    }
}

impl Tag {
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
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(list) => Some(list),
            _ => None,
        }
    }

    pub fn as_list_mut(&mut self) -> Option<&mut Vec<Self>> {
        match self {
            Self::List(list) => Some(list),
            _ => None,
        }
    }

    pub fn as_long(&self) -> Option<i64> {
        Some(match *self {
            Self::Boolean(n) => i64::from(n),
            Self::JsonNumber(ref n) => n
                .parse()
                .ok()
                .or_else(|| n.parse::<f64>().ok().map(|n| n as i64))?,
            Self::Byte(n) => n.into(),
            Self::Short(n) => n.into(),
            Self::Int(n) => n.into(),
            Self::Long(n) => n,
            Self::Float(n) => f32::from_bits(n) as i64,
            Self::Double(n) => f64::from_bits(n).floor() as i64,
            _ => return None,
        })
    }

    pub fn as_int(&self) -> Option<i32> {
        match *self {
            Self::Float(n) => Some(f32::from_bits(n) as i32),
            Self::Double(n) => Some(f64::from_bits(n) as i32),
            _ => self.as_long().map(|n| n as i32),
        }
    }

    /// Canvas NBT's integer getter floors floating-point tags.
    pub(super) fn nbt_int(&self) -> Option<i32> {
        let float = match *self {
            Self::Float(n) => f64::from(f32::from_bits(n)),
            Self::Double(n) => f64::from_bits(n),
            _ => return self.as_int(),
        };
        let truncated = float as i32;
        Some(if float < f64::from(truncated) {
            truncated.wrapping_sub(1)
        } else {
            truncated
        })
    }

    pub(super) fn boolean(&self) -> Option<bool> {
        self.nbt_int().map(|byte| byte as i8 != 0)
    }
}

pub(super) trait Fields {
    fn map(&self, key: &str) -> Option<&MapTag>;
    fn map_mut(&mut self, key: &str) -> Option<&mut MapTag>;
    fn map_or_insert(&mut self, key: &str) -> &mut MapTag;
    fn str(&self, key: &str) -> Option<&str>;
    fn int(&self, key: &str) -> i32;
    fn boolean(&self, key: &str, default: bool) -> bool;
    fn long(&self, key: &str) -> i64;
    fn list(&self, key: &str) -> Option<&[Tag]>;
    fn maps(&mut self, key: &str) -> impl Iterator<Item = &mut MapTag>;
    fn put(&mut self, key: &str, value: impl Into<Tag>);
    fn rename(&mut self, from: &str, to: &str);
}

impl Fields for MapTag {
    fn map(&self, key: &str) -> Option<&MapTag> {
        self.get(key)?.as_map()
    }

    fn map_mut(&mut self, key: &str) -> Option<&mut MapTag> {
        self.get_mut(key)?.as_map_mut()
    }

    fn map_or_insert(&mut self, key: &str) -> &mut MapTag {
        let value = self
            .entry(key.into())
            .or_insert_with(|| Tag::Compound(MapTag::new()));
        if !matches!(value, Tag::Compound(_)) {
            *value = Tag::Compound(MapTag::new());
        }
        match value {
            Tag::Compound(map) => map,
            _ => unreachable!(),
        }
    }

    fn str(&self, key: &str) -> Option<&str> {
        self.get(key)?.as_str()
    }

    fn int(&self, key: &str) -> i32 {
        self.get(key).and_then(Tag::nbt_int).unwrap_or_default()
    }

    fn boolean(&self, key: &str, default: bool) -> bool {
        self.get(key).and_then(Tag::boolean).unwrap_or(default)
    }

    fn long(&self, key: &str) -> i64 {
        self.get(key).and_then(Tag::as_long).unwrap_or_default()
    }

    fn list(&self, key: &str) -> Option<&[Tag]> {
        self.get(key)?.as_list()
    }

    fn maps(&mut self, key: &str) -> impl Iterator<Item = &mut MapTag> {
        self.get_mut(key)
            .and_then(Tag::as_list_mut)
            .into_iter()
            .flatten()
            .filter_map(Tag::as_map_mut)
    }

    fn put(&mut self, key: &str, value: impl Into<Tag>) {
        self.insert(key.into(), value.into());
    }

    fn rename(&mut self, from: &str, to: &str) {
        if let Some(value) = self.remove(from) {
            self.put(to, value);
        }
    }
}

impl From<String> for Tag {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

pub(super) fn map(entries: impl IntoIterator<Item = (&'static str, Tag)>) -> MapTag {
    entries
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
}

pub(super) fn identifier(id: &str) -> Option<(&str, &str)> {
    let (namespace, path) = id.split_once(':').unwrap_or(("", id));
    let valid_namespace = namespace
        .bytes()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.'));
    let valid_path = path.bytes().all(|c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.' | b'/')
    });
    (valid_namespace && valid_path).then_some((
        if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        },
        path,
    ))
}

pub(super) fn namespaced(id: &str) -> std::borrow::Cow<'_, str> {
    match identifier(id) {
        Some((namespace, path)) if !id.contains(':') || id.starts_with(':') => {
            format!("{namespace}:{path}").into()
        }
        _ => id.into(),
    }
}
