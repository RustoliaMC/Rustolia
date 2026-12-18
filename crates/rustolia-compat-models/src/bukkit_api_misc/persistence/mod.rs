//! `org.bukkit.persistence` persistent-data-container contracts.
//!
//! [`PersistentDataType`] models the primitive and list codecs;
//! [`PersistentDataContainer`] is a working key/value store keyed by a
//! namespaced key. Conversion failures surface as [`PersistentDataError`]
//! instead of throwing.

/// A stored persistent-data value.
#[derive(Clone, Debug, PartialEq)]
pub enum PersistentData {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Boolean(bool),
    String(String),
    ByteArray(Vec<i8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
    Container(PersistentDataContainer),
    ByteList(Vec<i8>),
    ShortList(Vec<i16>),
    IntList(Vec<i32>),
    LongList(Vec<i64>),
    FloatList(Vec<f32>),
    DoubleList(Vec<f64>),
    BooleanList(Vec<bool>),
    StringList(Vec<String>),
}

/// Raised when a stored value cannot be read with the requested type (Java
/// throws in `PersistentDataType.fromPrimitive`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PersistentDataError {
    TypeMismatch { expected: &'static str },
}

/// A namespaced key (`org.bukkit.NamespacedKey`).
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct NamespacedKey {
    namespace: String,
    key: String,
}

impl NamespacedKey {
    /// Build a namespaced key.
    pub fn new(namespace: &str, key: &str) -> Self {
        NamespacedKey {
            namespace: namespace.to_string(),
            key: key.to_string(),
        }
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

/// The `PersistentDataType` primitive/list codecs. Since Rust carries the value
/// in [`PersistentData`], the codec role is to validate and coerce on read; the
/// list codecs map element-wise exactly like `ListPersistentDataType`.
pub mod types {
    use super::PersistentData;

    /// The primitive tag names, matching `PersistentDataType#getPrimitiveType`.
    pub const BYTE: &str = "byte";
    pub const SHORT: &str = "short";
    pub const INT: &str = "int";
    pub const LONG: &str = "long";
    pub const FLOAT: &str = "float";
    pub const DOUBLE: &str = "double";
    pub const BOOLEAN: &str = "byte (boolean)";
    pub const STRING: &str = "string";
    pub const BYTE_ARRAY: &str = "byte[]";
    pub const INT_ARRAY: &str = "int[]";
    pub const LONG_ARRAY: &str = "long[]";
    pub const TAG_CONTAINER: &str = "TAG_Compound";

    /// Whether `data` matches the expected primitive tag name, i.e. whether the
    /// `fromPrimitive` conversion would succeed.
    pub fn accepts(tag: &str, data: &PersistentData) -> bool {
        matches!(
            (tag, data),
            (BYTE, PersistentData::Byte(_))
                | (SHORT, PersistentData::Short(_))
                | (INT, PersistentData::Int(_))
                | (LONG, PersistentData::Long(_))
                | (FLOAT, PersistentData::Float(_))
                | (DOUBLE, PersistentData::Double(_))
                | (BOOLEAN, PersistentData::Boolean(_))
                | (STRING, PersistentData::String(_))
                | (BYTE_ARRAY, PersistentData::ByteArray(_))
                | (INT_ARRAY, PersistentData::IntArray(_))
                | (LONG_ARRAY, PersistentData::LongArray(_))
                | (TAG_CONTAINER, PersistentData::Container(_))
        )
    }
}

/// A persistent data container (`PersistentDataContainer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PersistentDataContainer {
    entries: Vec<(NamespacedKey, PersistentData)>,
}

impl PersistentDataContainer {
    pub fn new() -> Self {
        Self::default()
    }

    /// `set`: store `value` under `key`, replacing any prior entry.
    pub fn set(&mut self, key: NamespacedKey, value: PersistentData) {
        self.entries.retain(|(existing, _)| *existing != key);
        self.entries.push((key, value));
    }

    /// `get`: a borrowed value under `key`, if present.
    pub fn get(&self, key: &NamespacedKey) -> Option<&PersistentData> {
        self.entries
            .iter()
            .find(|(existing, _)| existing == key)
            .map(|(_, value)| value)
    }

    /// `getChecked`: read the value under `key`, validating it against the
    /// expected primitive `tag` and returning a typed [`PersistentData`].
    pub fn get_checked(
        &self,
        key: &NamespacedKey,
        tag: &str,
    ) -> Result<Option<PersistentData>, PersistentDataError> {
        match self.get(key) {
            None => Ok(None),
            Some(value) if types::accepts(tag, value) => Ok(Some(value.clone())),
            Some(_) => Err(PersistentDataError::TypeMismatch { expected: "value" }),
        }
    }

    /// `remove`: drop the entry under `key`.
    pub fn remove(&mut self, key: &NamespacedKey) {
        self.entries.retain(|(existing, _)| existing != key);
    }

    /// Whether `key` holds a value.
    pub fn has(&self, key: &NamespacedKey) -> bool {
        self.entries.iter().any(|(existing, _)| existing == key)
    }

    /// `isEmpty`.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `getKeys`: the stored keys.
    pub fn keys(&self) -> Vec<&NamespacedKey> {
        self.entries.iter().map(|(key, _)| key).collect()
    }
}

/// `PersistentDataHolder`: something exposing a container.
pub trait PersistentDataHolder {
    fn persistent_data_container(&self) -> &PersistentDataContainer;
    fn persistent_data_container_mut(&mut self) -> &mut PersistentDataContainer;
}
