//! Host-owned Bukkit, Adventure and Java types used in entity signatures.
//!
//! A typed [`Foreign`] allows a backend to keep those objects in its own
//! storage. Primitive values, collections and entity references use native
//! Rust types.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use super::EntityHandle;

pub struct Foreign<T> {
    handle: EntityHandle,
    tag: PhantomData<fn() -> T>,
}

impl<T> Foreign<T> {
    pub const fn new(handle: EntityHandle) -> Self {
        Self {
            handle,
            tag: PhantomData,
        }
    }

    pub const fn handle(self) -> EntityHandle {
        self.handle
    }
}

impl<T> Copy for Foreign<T> {}
impl<T> Clone for Foreign<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> fmt::Debug for Foreign<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.handle.fmt(f)
    }
}
impl<T> PartialEq for Foreign<T> {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}
impl<T> Eq for Foreign<T> {}
impl<T> Hash for Foreign<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.handle.hash(state);
    }
}

pub use tags::*;
mod tags {
    use super::{Foreign, PhantomData};
    include!("foreign_types.rs");
}
