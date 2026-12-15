//! Typed accessors, serializers and data-update callbacks.

use super::codec::StreamCodec;
use std::{
    any::Any,
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

pub struct EntityDataAccessor<T> {
    pub id: i32,
    pub serializer: EntityDataSerializer<T>,
}

impl<T, U> PartialEq<EntityDataAccessor<U>> for EntityDataAccessor<T> {
    fn eq(&self, other: &EntityDataAccessor<U>) -> bool {
        self.id == other.id
    }
}

impl<T> Eq for EntityDataAccessor<T> {}

impl<T> Hash for EntityDataAccessor<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T> fmt::Display for EntityDataAccessor<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<entity data: {}>", self.id)
    }
}

pub struct EntityDataSerializer<T> {
    codec: StreamCodec<T>,
    copier: Arc<dyn Fn(T) -> T + Send + Sync>,
}

impl<T> Clone for EntityDataSerializer<T> {
    fn clone(&self) -> Self {
        Self {
            codec: self.codec.clone(),
            copier: self.copier.clone(),
        }
    }
}

impl<T> EntityDataSerializer<T> {
    pub fn new(codec: StreamCodec<T>, copy: impl Fn(T) -> T + Send + Sync + 'static) -> Self {
        Self {
            codec,
            copier: Arc::new(copy),
        }
    }

    pub fn for_value_type(codec: StreamCodec<T>) -> Self {
        Self::new(codec, |value| value)
    }

    pub fn codec(&self) -> &StreamCodec<T> {
        &self.codec
    }

    pub fn copy(&self, value: T) -> T {
        (self.copier)(value)
    }

    pub fn create_accessor(&self, id: i32) -> EntityDataAccessor<T> {
        EntityDataAccessor {
            id,
            serializer: self.clone(),
        }
    }
}

pub trait ErasedEntityDataAccessor: Any {
    fn id(&self) -> i32;
}

impl<T: 'static> ErasedEntityDataAccessor for EntityDataAccessor<T> {
    fn id(&self) -> i32 {
        self.id
    }
}

pub struct SyncedDataValue {
    pub id: i32,
    pub serializer_id: i32,
    pub value: Box<dyn Any + Send + Sync>,
}

pub trait SyncedDataHolder {
    fn on_synced_data_updated(&mut self, accessor: &dyn ErasedEntityDataAccessor);
    fn on_synced_data_values_updated(&mut self, updated_items: &[SyncedDataValue]);
}
