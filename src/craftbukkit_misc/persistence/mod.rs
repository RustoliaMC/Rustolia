//! Typed persistent data adapters over vanilla named, uncompressed NBT.

mod nbt;
mod snbt;
use super::Key;
pub use nbt::{Compound, NbtError, NbtString, Tag, TagKind, decode, encode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageType {
    Primitive(TagKind),
    List(Box<StorageType>),
}

impl StorageType {
    fn of(tag: &Tag) -> Option<Self> {
        match tag {
            Tag::List(entries) => match Tag::list_kind(entries)? {
                TagKind::List => Some(Self::List(Box::new(Self::of(entries.first()?)?))),
                element => Some(Self::List(Box::new(Self::Primitive(element)))),
            },
            value => Some(Self::Primitive(value.kind())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeMismatch {
    pub expected: TagKind,
    pub actual: TagKind,
}

pub trait PersistentDataType: Sized {
    const KIND: TagKind;
    fn into_tag(self) -> Tag;
    fn from_tag(tag: &Tag) -> Result<Self, TypeMismatch>;

    fn matches(tag: &Tag) -> bool {
        tag.kind() == Self::KIND
    }
}

fn mismatch<T: PersistentDataType>(tag: &Tag) -> TypeMismatch {
    TypeMismatch {
        expected: T::KIND,
        actual: tag.kind(),
    }
}

macro_rules! primitive {
    ($type:ty, $variant:ident, $encode:expr, $decode:expr) => {
        impl PersistentDataType for $type {
            const KIND: TagKind = TagKind::$variant;
            fn into_tag(self) -> Tag {
                Tag::$variant(($encode)(self))
            }
            fn from_tag(tag: &Tag) -> Result<Self, TypeMismatch> {
                match tag {
                    Tag::$variant(value) => Ok(($decode)(value.clone())),
                    other => Err(mismatch::<Self>(other)),
                }
            }
        }
    };
}
primitive!(i8, Byte, |v| v, |v| v);
primitive!(i16, Short, |v| v, |v| v);
primitive!(i32, Int, |v| v, |v| v);
primitive!(i64, Long, |v| v, |v| v);
primitive!(f32, Float, f32::to_bits, f32::from_bits);
primitive!(f64, Double, f64::to_bits, f64::from_bits);
primitive!(bool, Byte, i8::from, |v| v != 0);
primitive!(NbtString, String, |v| v, |v| v);

impl PersistentDataType for String {
    const KIND: TagKind = TagKind::String;

    fn into_tag(self) -> Tag {
        Tag::String(self.into())
    }
    fn from_tag(tag: &Tag) -> Result<Self, TypeMismatch> {
        match tag {
            Tag::String(value) => value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| mismatch::<Self>(tag)),
            other => Err(mismatch::<Self>(other)),
        }
    }
    fn matches(tag: &Tag) -> bool {
        matches!(tag, Tag::String(value) if value.as_str().is_some())
    }
}
primitive!(Vec<u8>, ByteArray, |v| v, |v| v);
primitive!(Vec<i32>, IntArray, |v| v, |v| v);
primitive!(Vec<i64>, LongArray, |v| v, |v| v);
primitive!(Compound, Compound, |v| v, |v| v);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List<T>(pub Vec<T>);

impl<T: PersistentDataType> PersistentDataType for List<T> {
    const KIND: TagKind = TagKind::List;

    fn into_tag(self) -> Tag {
        Tag::List(self.0.into_iter().map(T::into_tag).collect())
    }

    fn from_tag(tag: &Tag) -> Result<Self, TypeMismatch> {
        match tag {
            Tag::List(entries) if Self::matches(tag) => entries
                .iter()
                .map(T::from_tag)
                .collect::<Result<_, _>>()
                .map(Self),
            Tag::List(entries) => {
                let actual = Tag::list_kind(entries).unwrap_or(TagKind::Compound);
                Err(TypeMismatch {
                    expected: T::KIND,
                    actual,
                })
            }
            other => Err(mismatch::<Self>(other)),
        }
    }

    fn matches(tag: &Tag) -> bool {
        matches!(tag, Tag::List(entries)
            if entries.is_empty() || Tag::list_kind(entries) == Some(T::KIND))
    }
}

/// The deprecated container-array adapter accepts any list; non-compounds become empty containers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerArray(pub Vec<CraftPersistentDataContainer>);

impl PersistentDataType for ContainerArray {
    const KIND: TagKind = TagKind::List;
    fn into_tag(self) -> Tag {
        List(self.0).into_tag()
    }
    fn from_tag(tag: &Tag) -> Result<Self, TypeMismatch> {
        match tag {
            Tag::List(values) => Ok(Self(
                values
                    .iter()
                    .map(|tag| CraftPersistentDataContainer::from_tag(tag).unwrap_or_default())
                    .collect(),
            )),
            other => Err(mismatch::<Self>(other)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CraftPersistentDataTypeRegistry;

impl CraftPersistentDataTypeRegistry {
    pub fn wrap<T: PersistentDataType>(self, value: T) -> Tag {
        value.into_tag()
    }
    pub fn extract<T: PersistentDataType>(self, tag: &Tag) -> Result<T, TypeMismatch> {
        T::from_tag(tag)
    }
    pub fn is_instance<T: PersistentDataType>(self, tag: &Tag) -> bool {
        T::matches(tag)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CraftPersistentDataAdapterContext;

impl CraftPersistentDataAdapterContext {
    pub fn new_container(self) -> CraftPersistentDataContainer {
        CraftPersistentDataContainer::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftPersistentDataContainer(Compound);

primitive!(
    CraftPersistentDataContainer,
    Compound,
    |v: CraftPersistentDataContainer| v.0,
    Self
);

impl CraftPersistentDataContainer {
    pub fn from_compound(tags: Compound) -> Self {
        Self(tags)
    }
    pub fn compound(&self) -> &Compound {
        &self.0
    }
    pub fn adapter_context(&self) -> CraftPersistentDataAdapterContext {
        CraftPersistentDataAdapterContext
    }
    pub fn set<T: PersistentDataType>(&mut self, key: &Key, value: T) {
        self.put(key.as_str().into(), value.into_tag());
    }
    pub fn get<T: PersistentDataType>(&self, key: &Key) -> Result<Option<T>, TypeMismatch> {
        self.0.get(key.as_str()).map(T::from_tag).transpose()
    }
    pub fn get_or<T: PersistentDataType>(&self, key: &Key, default: T) -> Result<T, TypeMismatch> {
        Ok(self.get(key)?.unwrap_or(default))
    }
    pub fn has<T: PersistentDataType>(&self, key: &Key) -> bool {
        self.0.get(key.as_str()).is_some_and(T::matches)
    }
    pub fn storage_type(&self, key: &Key) -> Option<StorageType> {
        StorageType::of(self.raw_tag(key)?)
    }
    pub fn raw_tag(&self, key: &Key) -> Option<&Tag> {
        self.0.get(key.as_str())
    }
    pub fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.0.keys().filter_map(|key| {
            let (namespace, path) = key.split_once(':')?;
            Key::new(namespace, path).ok()
        })
    }
    pub fn put(&mut self, key: String, tag: Tag) {
        self.0.insert(key, tag);
    }
    pub fn put_all(&mut self, tags: Compound) {
        self.0.merge(tags);
    }
    pub fn remove(&mut self, key: &Key) -> Option<Tag> {
        self.0.remove(key.as_str())
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn copy_to(&self, target: &mut Self, replace: bool) {
        self.0.copy_to(&mut target.0, replace);
    }
    pub fn serialize_snbt(&self) -> String {
        snbt::serialize(&self.0)
    }
    pub fn serialize_to_bytes(&self) -> Result<Vec<u8>, NbtError> {
        encode(&self.0)
    }
    pub fn read_from_bytes(&mut self, bytes: &[u8], clear: bool) -> Result<(), NbtError> {
        if clear {
            self.clear();
        }
        self.put_all(decode(bytes)?);
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirtyCraftPersistentDataContainer {
    pub container: CraftPersistentDataContainer,
    pub dirty: bool,
}

impl DirtyCraftPersistentDataContainer {
    pub fn from_container(container: CraftPersistentDataContainer) -> Self {
        Self {
            container,
            dirty: false,
        }
    }
    pub fn set<T: PersistentDataType>(&mut self, key: &Key, value: T) {
        self.container.set(key, value);
        self.dirty = true;
    }
    pub fn remove(&mut self, key: &Key) -> Option<Tag> {
        self.dirty = true;
        self.container.remove(key)
    }
    pub fn put(&mut self, key: String, value: Tag) {
        self.container.put(key, value);
        self.dirty = true;
    }
    pub fn put_all(&mut self, values: Compound) {
        self.container.put_all(values);
        self.dirty = true;
    }
    pub fn read_from_bytes(&mut self, bytes: &[u8], clear: bool) -> Result<(), NbtError> {
        self.container.read_from_bytes(bytes, clear)?;
        self.dirty = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
