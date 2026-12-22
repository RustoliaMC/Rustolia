//! Current-version Anvil entities and points of interest. A typed projection
//! provides checked edits while the original NBT keeps item data, attributes,
//! plugin fields and unrecognized entity subtypes. No entity is spawned.
//!
//! Inspection never takes a write lock. Edits require the copied Java
//! session lock or an offline generated dimension's exclusive marker.

mod entities;
mod entity;
mod persistent_data;
mod poi;
pub(crate) use persistent_data::{EventData, PersistentData};
mod store;
mod tags;
pub(crate) use tags::EntityTags;

pub use entities::{EntityChunk, EntityLimits};
pub use entity::{EntityPose, EntityRecord, EntityState};
pub use poi::{PoiChunk, PoiRecord, PoiSection, PoiType};
pub use store::Auxiliary;

use crate::chunk::DATA_VERSION;
use crate::nbt::{Compound, Tag};
use std::io;

type Digest = [u8; 32];

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}

fn current(root: &Compound) -> io::Result<()> {
    if root.get("DataVersion") != Some(&Tag::Int(DATA_VERSION)) {
        return Err(invalid("missing or incompatible auxiliary DataVersion"));
    }
    Ok(())
}

fn identifier(id: &str) -> io::Result<String> {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b);
    if namespace.is_empty()
        || path.is_empty()
        || !namespace.bytes().all(valid)
        || !path.bytes().all(|b| valid(b) || b == b'/')
    {
        return Err(invalid("invalid resource identifier"));
    }
    Ok(format!("{namespace}:{path}"))
}

fn id(fields: &Compound, key: &str) -> io::Result<String> {
    let Some(Tag::String(value)) = fields.get(key) else {
        return Err(invalid(format!("missing {key} identifier")));
    };
    identifier(&value.to_string_lossy())
}

fn integer(fields: &Compound, key: &str, default: i32) -> io::Result<i32> {
    match fields.get(key) {
        Some(&Tag::Byte(n)) => Ok(n.into()),
        Some(&Tag::Short(n)) => Ok(n.into()),
        Some(&Tag::Int(n)) => Ok(n),
        None => Ok(default),
        _ => Err(invalid(format!("invalid {key} integer"))),
    }
}

fn boolean(fields: &Compound, key: &str, default: bool) -> io::Result<bool> {
    match fields.get(key) {
        Some(Tag::Byte(n)) => Ok(*n != 0),
        None => Ok(default),
        _ => Err(invalid(format!("invalid {key} boolean"))),
    }
}

fn list<'a>(fields: &'a Compound, key: &str) -> io::Result<&'a [Tag]> {
    match fields.get(key) {
        Some(Tag::List(values)) => Ok(values),
        _ => Err(invalid(format!("missing or invalid {key} list"))),
    }
}

// Only used for fields validated during parsing and maintained by this module.
fn list_mut<'a>(fields: &'a mut Compound, key: &str) -> &'a mut Vec<Tag> {
    let Some(Tag::List(values)) = fields.get_mut(key) else {
        unreachable!()
    };
    values
}

fn compound(tag: &Tag) -> io::Result<&Compound> {
    match tag {
        Tag::Compound(fields) => Ok(fields),
        _ => Err(invalid("expected auxiliary compound")),
    }
}

fn compound_mut(tag: &mut Tag) -> &mut Compound {
    let Tag::Compound(fields) = tag else {
        unreachable!()
    };
    fields
}
