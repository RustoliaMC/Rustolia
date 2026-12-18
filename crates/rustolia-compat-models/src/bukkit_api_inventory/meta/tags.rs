//! Bukkit custom item tags with typed adapters.
use super::super::{InventoryResult, Key};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum TagValue {
    Byte(i8),
    Short(i16),
    Integer(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    ByteArray(Vec<i8>),
    IntegerArray(Vec<i32>),
    LongArray(Vec<i64>),
    TagContainer(CustomItemTagContainer),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ItemTagAdapterContext;
impl ItemTagAdapterContext {
    pub fn new_tag_container(self) -> CustomItemTagContainer {
        CustomItemTagContainer::default()
    }
}

pub trait ItemTagType {
    type Primitive: TagPrimitive;
    type Complex;
    fn to_primitive(
        &self,
        value: Self::Complex,
        context: ItemTagAdapterContext,
    ) -> InventoryResult<Self::Primitive>;
    fn decode_primitive(
        &self,
        value: Self::Primitive,
        context: ItemTagAdapterContext,
    ) -> InventoryResult<Self::Complex>;
}

pub trait TagPrimitive: Clone {
    fn into_tag(self) -> TagValue;
    fn from_tag(tag: &TagValue) -> Option<Self>;
}

macro_rules! primitives {
    ($($variant:ident($ty:ty) => $constant:ident),+ $(,)?) => {
        $(impl TagPrimitive for $ty {
            fn into_tag(self) -> TagValue { TagValue::$variant(self) }
            fn from_tag(tag: &TagValue) -> Option<Self> {
                if let TagValue::$variant(value) = tag { Some(value.clone()) } else { None }
            }
        }
        pub const $constant: PrimitiveTagType<$ty> = PrimitiveTagType(std::marker::PhantomData);)+
    };
}

#[derive(Clone, Copy, Debug)]
pub struct PrimitiveTagType<T>(std::marker::PhantomData<T>);
impl<T: TagPrimitive> ItemTagType for PrimitiveTagType<T> {
    type Primitive = T;
    type Complex = T;
    fn to_primitive(&self, value: T, _context: ItemTagAdapterContext) -> InventoryResult<T> {
        Ok(value)
    }
    fn decode_primitive(&self, value: T, _context: ItemTagAdapterContext) -> InventoryResult<T> {
        Ok(value)
    }
}

primitives! {
    Byte(i8) => BYTE, Short(i16) => SHORT, Integer(i32) => INTEGER, Long(i64) => LONG,
    Float(f32) => FLOAT, Double(f64) => DOUBLE, String(String) => STRING,
    ByteArray(Vec<i8>) => BYTE_ARRAY, IntegerArray(Vec<i32>) => INTEGER_ARRAY,
    LongArray(Vec<i64>) => LONG_ARRAY, TagContainer(CustomItemTagContainer) => TAG_CONTAINER,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomItemTagContainer(BTreeMap<Key, TagValue>);
impl CustomItemTagContainer {
    pub fn adapter_context(&self) -> ItemTagAdapterContext {
        ItemTagAdapterContext
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.0.keys()
    }
    pub fn remove(&mut self, key: &Key) -> bool {
        self.0.remove(key).is_some()
    }
    pub fn set<T: ItemTagType>(
        &mut self,
        key: Key,
        adapter: &T,
        value: T::Complex,
    ) -> InventoryResult<()> {
        let primitive = adapter.to_primitive(value, self.adapter_context())?;
        self.0.insert(key, primitive.into_tag());
        Ok(())
    }
    pub fn has<T: ItemTagType>(&self, key: &Key, _adapter: &T) -> bool {
        self.0.get(key).and_then(T::Primitive::from_tag).is_some()
    }
    pub fn get<T: ItemTagType>(
        &self,
        key: &Key,
        adapter: &T,
    ) -> InventoryResult<Option<T::Complex>> {
        self.0
            .get(key)
            .and_then(T::Primitive::from_tag)
            .map(|value| adapter.decode_primitive(value, self.adapter_context()))
            .transpose()
    }
}
