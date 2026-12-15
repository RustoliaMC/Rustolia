//! Big-endian binary NBT. File helpers require a named compound and operate
//! on uncompressed bytes. Network helpers omit the root name entirely.
//! Floating-point tags store their wire bits, including NaN payloads.

mod read;
pub mod snbt;
mod string;
mod write;

pub use read::{
    Limits, read_file, read_named, read_named_prefix, read_network, read_network_prefix,
};
pub use string::NbtString;
pub(crate) use write::{checked_gzip, encode_gzip_save};
pub use write::{write_file, write_file_with_fallback, write_named, write_network};

use std::collections::HashMap;
use std::fmt;

pub const MAX_DEPTH: usize = 512;
/// Spigot bounds each primitive array to strictly fewer than 2^24 elements.
pub const MAX_ARRAY_LEN: usize = (1 << 24) - 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    ByteArray(Vec<u8>),
    String(NbtString),
    List(Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Self::End => 0,
            Self::Byte(_) => 1,
            Self::Short(_) => 2,
            Self::Int(_) => 3,
            Self::Long(_) => 4,
            Self::Float(_) => 5,
            Self::Double(_) => 6,
            Self::ByteArray(_) => 7,
            Self::String(_) => 8,
            Self::List(_) => 9,
            Self::Compound(_) => 10,
            Self::IntArray(_) => 11,
            Self::LongArray(_) => 12,
        }
    }
}

// Small compounds dominate item stacks and chunk section palettes. Keep
// their wire order without allocating an index. Promote once to bound the
// cost of duplicate detection on large, untrusted inputs.
const LINEAR_LIMIT: usize = 8;

#[derive(Clone, Default)]
struct Entries {
    ordered: Vec<(NbtString, Tag)>,
    index: HashMap<NbtString, usize>,
}

impl Entries {
    fn slot(&self, key: &[u16]) -> Option<usize> {
        if self.index.is_empty() {
            self.ordered.iter().position(|(k, _)| k.as_utf16() == key)
        } else {
            self.index.get(key).copied()
        }
    }

    fn slot_str(&self, key: &str) -> Option<usize> {
        if self.index.is_empty() {
            self.ordered.iter().position(|(k, _)| k == &key)
        } else {
            self.slot(&key.encode_utf16().collect::<Vec<_>>())
        }
    }

    fn remove(&mut self, slot: usize) -> Tag {
        let (key, value) = self.ordered.remove(slot);
        if !self.index.is_empty() {
            self.index.remove(&key);
            for (i, (next, _)) in self.ordered.iter().enumerate().skip(slot) {
                *self.index.get_mut(next).unwrap() = i;
            }
        }
        value
    }
}

#[derive(Clone, Default)]
pub struct Compound(Box<Entries>);

impl Compound {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.0.ordered.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.ordered.is_empty()
    }

    /// Replacing an existing key keeps its original position.
    pub fn insert(&mut self, key: impl Into<NbtString>, value: Tag) -> Option<Tag> {
        let key = key.into();
        let entries = &mut self.0;
        let len = entries.ordered.len();
        if entries.index.is_empty() {
            if let Some(i) = entries.slot(key.as_utf16()) {
                return Some(std::mem::replace(&mut entries.ordered[i].1, value));
            }
            if len == LINEAR_LIMIT {
                entries.index.reserve(len + 1);
                entries.index.extend(
                    entries
                        .ordered
                        .iter()
                        .enumerate()
                        .map(|(i, (k, _))| (k.clone(), i)),
                );
                entries.index.insert(key.clone(), len);
            }
            entries.ordered.push((key, value));
        } else {
            use std::collections::hash_map::Entry;
            match entries.index.entry(key) {
                Entry::Occupied(entry) => {
                    return Some(std::mem::replace(
                        &mut entries.ordered[*entry.get()].1,
                        value,
                    ));
                }
                Entry::Vacant(entry) => {
                    entries.ordered.push((entry.key().clone(), value));
                    entry.insert(len);
                }
            }
        }
        None
    }

    pub fn get(&self, key: &str) -> Option<&Tag> {
        let slot = self.0.slot_str(key)?;
        Some(&self.0.ordered[slot].1)
    }

    pub fn get_utf16(&self, key: &[u16]) -> Option<&Tag> {
        let slot = self.0.slot(key)?;
        Some(&self.0.ordered[slot].1)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Tag> {
        let slot = self.0.slot_str(key)?;
        Some(&mut self.0.ordered[slot].1)
    }

    pub fn get_mut_utf16(&mut self, key: &[u16]) -> Option<&mut Tag> {
        let slot = self.0.slot(key)?;
        Some(&mut self.0.ordered[slot].1)
    }

    pub fn remove(&mut self, key: &str) -> Option<Tag> {
        let slot = self.0.slot_str(key)?;
        Some(self.0.remove(slot))
    }

    pub fn remove_utf16(&mut self, key: &[u16]) -> Option<Tag> {
        let slot = self.0.slot(key)?;
        Some(self.0.remove(slot))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&NbtString, &Tag)> {
        self.0.ordered.iter().map(|(key, tag)| (key, tag))
    }

    fn is_wrapper(&self) -> bool {
        self.len() == 1 && self.0.ordered[0].0.as_utf16().is_empty()
    }
}

impl<K: Into<NbtString>> FromIterator<(K, Tag)> for Compound {
    fn from_iter<T: IntoIterator<Item = (K, Tag)>>(iter: T) -> Self {
        let mut compound = Self::new();
        for (key, value) in iter {
            compound.insert(key, value);
        }
        compound
    }
}

impl PartialEq for Compound {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get_utf16(key.as_utf16()) == Some(value))
    }
}

impl Eq for Compound {}

impl fmt::Debug for Compound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    UnexpectedEof { offset: usize },
    TrailingData { offset: usize },
    InvalidTag { id: u8, offset: usize },
    UnexpectedEnd,
    RootNotCompound(u8),
    NegativeLength(i32),
    ArrayTooLong(usize),
    ListTooLong(usize),
    StringTooLong,
    MalformedUtf { offset: usize },
    QuotaExceeded { limit: u64 },
    TooManyTags { limit: usize },
    DepthExceeded { limit: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof { offset } => write!(f, "truncated NBT at byte {offset}"),
            Self::TrailingData { offset } => write!(f, "extra data after NBT at byte {offset}"),
            Self::InvalidTag { id, offset } => write!(f, "invalid NBT tag {id} at byte {offset}"),
            Self::UnexpectedEnd => f.write_str("TAG_End cannot be a list or compound value"),
            Self::RootNotCompound(id) => write!(f, "expected compound root, got tag {id}"),
            Self::NegativeLength(n) => write!(f, "negative NBT length {n}"),
            Self::ArrayTooLong(n) => write!(f, "NBT array length {n} exceeds {MAX_ARRAY_LEN}"),
            Self::ListTooLong(n) => write!(f, "NBT list length {n} exceeds i32::MAX"),
            Self::StringTooLong => f.write_str("modified UTF-8 string exceeds 65535 bytes"),
            Self::MalformedUtf { offset } => write!(f, "invalid modified UTF-8 at byte {offset}"),
            Self::QuotaExceeded { limit } => write!(f, "NBT accounting exceeds {limit} bytes"),
            Self::TooManyTags { limit } => write!(f, "more than {limit} NBT tags"),
            Self::DepthExceeded { limit } => write!(f, "NBT depth exceeds {limit}"),
        }
    }
}

impl std::error::Error for Error {}
