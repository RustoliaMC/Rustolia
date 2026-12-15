//! Typed access to the built-in Bukkit brain memory keys.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use super::{Location, Uuid};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryType {
    Boolean,
    Integer,
    Long,
    Location,
    Uuid,
}

/// A value type supported by the built-in memories.
pub trait MemoryValue: sealed::Sealed + 'static {
    const TYPE: MemoryType;
}

mod sealed {
    pub trait Sealed {}
}

macro_rules! memory_types {
    ($($rust:ty => $kind:ident),+ $(,)?) => {$(
        impl sealed::Sealed for $rust {}
        impl MemoryValue for $rust { const TYPE: MemoryType = MemoryType::$kind; }
    )+};
}

memory_types!(bool => Boolean, i32 => Integer, i64 => Long, Location => Location, Uuid => Uuid);

/// A typed Bukkit memory key. Use [`MemoryKind`] for heterogeneous lookup.
pub struct MemoryKey<T> {
    kind: MemoryKind,
    value: PhantomData<fn() -> T>,
}

impl<T> Copy for MemoryKey<T> {}
impl<T> Clone for MemoryKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> fmt::Debug for MemoryKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}
impl<T> PartialEq for MemoryKey<T> {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
    }
}
impl<T> Eq for MemoryKey<T> {}
impl<T> Hash for MemoryKey<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
    }
}

impl<T: MemoryValue> MemoryKey<T> {
    const fn new(kind: MemoryKind) -> Self {
        Self {
            kind,
            value: PhantomData,
        }
    }

    pub const fn kind(self) -> MemoryKind {
        self.kind
    }
    pub const fn key(self) -> &'static str {
        self.kind.key()
    }
    pub const fn memory_type(self) -> MemoryType {
        T::TYPE
    }

    pub fn from_key(key: &str) -> Option<Self> {
        MemoryKind::from_key(key)?.typed()
    }
}

macro_rules! memory_catalog {
    ($($variant:ident, $constant:ident: $rust:ty => $key:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum MemoryKind { $($variant),+ }

        $(
            pub const $constant: MemoryKey<$rust> = MemoryKey::new(MemoryKind::$variant);

            impl MemoryKey<$rust> {
                pub const $constant: Self = $constant;
            }
        )+

        impl MemoryKind {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn key(self) -> &'static str {
                match self { $(Self::$variant => concat!("minecraft:", $key)),+ }
            }

            pub const fn memory_type(self) -> MemoryType {
                match self { $(Self::$variant => <$rust as MemoryValue>::TYPE),+ }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                match key { $(concat!("minecraft:", $key) => Some(Self::$variant),)+ _ => None }
            }

            pub fn typed<T: MemoryValue>(self) -> Option<MemoryKey<T>> {
                (self.memory_type() == T::TYPE).then(|| MemoryKey::new(self))
            }
        }
    };
}

include!("memory_catalog.rs");
