// SPDX-License-Identifier: GPL-3.0-only
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NamespacedKey {
    pub namespace: String,
    pub key: String,
}
impl NamespacedKey {
    pub fn new(namespace: &str, key: &str) -> crate::Result<Self> {
        let valid = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c);
        if namespace.is_empty()
            || key.is_empty()
            || !namespace.bytes().all(valid)
            || !key.bytes().all(|c| valid(c) || c == b'/')
        {
            return Err("invalid namespaced key".into());
        }
        Ok(Self {
            namespace: namespace.into(),
            key: key.into(),
        })
    }
}
/// Which persistent data container a `pdc_*` call addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdcTarget {
    Player(crate::Uuid),
    Entity(crate::Uuid),
    /// A chunk by world and chunk coordinates.
    Chunk(crate::Uuid, i32, i32),
    /// An opaque container handle, such as `EntitySnapshot::pdc`.
    Container(u64),
}
#[derive(Clone, Debug, PartialEq)]
pub struct CompoundNbt(pub Vec<u8>);
pub trait Data: Sized {
    fn into_value(self) -> Value;
    fn get(value: &Value) -> Option<&Self>;
}
macro_rules! data {
    ($($v:ident($ty:ty)),*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum Value { $($v($ty)),* }

        $(
            impl Data for $ty {
                fn into_value(self) -> Value { Value::$v(self) }
                fn get(value: &Value) -> Option<&Self> {
                    if let Value::$v(v) = value { Some(v) } else { None }
                }
            }
        )*
    };
}
data!(
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    ByteArray(Vec<u8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
    CompoundNbt(CompoundNbt)
);
#[derive(Clone, Debug, Default)]
pub struct PersistentDataContainer(BTreeMap<NamespacedKey, Value>);
impl PersistentDataContainer {
    pub fn get<T: Data>(&self, key: &NamespacedKey) -> Option<&T> {
        T::get(self.0.get(key)?)
    }
    pub fn set<T: Data>(&mut self, key: NamespacedKey, value: T) {
        self.0.insert(key, value.into_value());
    }
    pub fn has(&self, key: &NamespacedKey) -> bool {
        self.0.contains_key(key)
    }
    pub fn remove(&mut self, key: &NamespacedKey) -> Option<Value> {
        self.0.remove(key)
    }
    pub fn keys(&self) -> impl Iterator<Item = &NamespacedKey> {
        self.0.keys()
    }
    pub fn from_entries(entries: impl IntoIterator<Item = (NamespacedKey, Value)>) -> Self {
        Self(entries.into_iter().collect())
    }
}

impl IntoIterator for PersistentDataContainer {
    type Item = (NamespacedKey, Value);
    type IntoIter = std::collections::btree_map::IntoIter<NamespacedKey, Value>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nbt_and_byte_arrays_keep_distinct_types() {
        let mut data = PersistentDataContainer::default();
        let key = NamespacedKey::new("demo", "state/tag").unwrap();
        data.set(key.clone(), CompoundNbt(vec![10, 0, 0, 0]));
        assert!(data.get::<Vec<u8>>(&key).is_none());
        assert!(data.has(&key));
        data.set(key.clone(), vec![1u8]);
        assert!(data.get::<CompoundNbt>(&key).is_none());
        assert_eq!(data.keys().count(), 1);
        assert_eq!(data.remove(&key), Some(Value::ByteArray(vec![1])));
        assert!(!data.has(&key));
    }
}
impl From<Vec<u8>> for CompoundNbt {
    fn from(v: Vec<u8>) -> Self {
        Self(v)
    }
}
impl From<CompoundNbt> for Vec<u8> {
    fn from(v: CompoundNbt) -> Self {
        v.0
    }
}
