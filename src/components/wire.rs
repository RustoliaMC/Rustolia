//! Patch and exact-predicate framing over the owning subsystem's value codecs.
use super::{
    DataComponentExactPredicate, DataComponentPatch, PatchEntry, TypedDataComponent, invalid,
};
use crate::{
    nbt::{self, Limits, Tag},
    protocol::{put_varint, varint},
};
use std::io;

pub trait ComponentStreamCodec {
    fn type_id(&self, key: &str) -> io::Result<u32>;
    fn type_key(&self, id: u32) -> io::Result<&str>;
    fn read_value(&self, key: &str, input: &mut &[u8]) -> io::Result<Tag>;
    fn write_value(&self, key: &str, value: &Tag, output: &mut Vec<u8>) -> io::Result<()>;

    /// Return the wire value after applying the active item sanitization policy.
    fn outgoing_value<'a>(&self, _key: &str, value: &'a Tag) -> Option<&'a Tag> {
        Some(value)
    }
}

pub fn read_codec_nbt(input: &mut &[u8], limits: Limits) -> io::Result<Tag> {
    let (value, len) = nbt::read_network_prefix(input, limits).map_err(invalid)?;
    *input = &input[len..];
    Ok(value)
}

pub fn write_codec_nbt(output: &mut Vec<u8>, value: &Tag) -> io::Result<()> {
    output.extend(nbt::write_network(value).map_err(invalid)?);
    Ok(())
}

fn read_count(input: &mut &[u8]) -> io::Result<usize> {
    let count = varint(input, 5)?;
    i32::try_from(count)
        .map(|count| count as usize)
        .map_err(invalid)
}

pub fn read_patch(
    input: &mut &[u8],
    codecs: &impl ComponentStreamCodec,
    delimited: bool,
) -> io::Result<DataComponentPatch> {
    let added = read_count(input)?;
    let removed = read_count(input)?;
    let mut result = DataComponentPatch::default();
    for _ in 0..added {
        let id = varint(input, 5)?;
        let key = codecs.type_key(id)?;
        let value = if delimited {
            let length = read_count(input)?;
            let (mut payload, rest) = input
                .split_at_checked(length)
                .ok_or_else(|| invalid("truncated component payload"))?;
            let value = codecs.read_value(key, &mut payload)?;
            *input = rest;
            value
        } else {
            codecs.read_value(key, input)?
        };
        result.set(key, value);
    }
    for _ in 0..removed {
        let id = varint(input, 5)?;
        result.remove(codecs.type_key(id)?);
    }
    Ok(result)
}

pub fn write_patch(
    output: &mut Vec<u8>,
    patch: &DataComponentPatch,
    codecs: &impl ComponentStreamCodec,
    delimited: bool,
) -> io::Result<()> {
    let added: Vec<_> = patch
        .iter()
        .filter_map(|(key, entry)| Some((key, codecs.outgoing_value(key, entry.value()?)?)))
        .collect();
    let removed: Vec<_> = patch
        .iter()
        .filter_map(|(key, entry)| matches!(entry, PatchEntry::Remove(_)).then_some(key))
        .collect();
    let mut encoded = Vec::new();
    put_varint(&mut encoded, added.len());
    put_varint(&mut encoded, removed.len());
    for (key, value) in added {
        put_varint(&mut encoded, codecs.type_id(key)? as usize);
        if delimited {
            let mut payload = Vec::new();
            codecs.write_value(key, value, &mut payload)?;
            put_varint(&mut encoded, payload.len());
            encoded.extend(payload);
        } else {
            codecs.write_value(key, value, &mut encoded)?;
        }
    }
    for key in removed {
        put_varint(&mut encoded, codecs.type_id(key)? as usize);
    }
    output.extend(encoded);
    Ok(())
}

pub fn read_typed(
    input: &mut &[u8],
    codecs: &impl ComponentStreamCodec,
) -> io::Result<TypedDataComponent> {
    let id = varint(input, 5)?;
    let key = codecs.type_key(id)?;
    Ok(TypedDataComponent {
        component_type: key.to_owned(),
        value: codecs.read_value(key, input)?,
    })
}

pub fn write_typed(
    output: &mut Vec<u8>,
    value: &TypedDataComponent,
    codecs: &impl ComponentStreamCodec,
) -> io::Result<()> {
    put_varint(output, codecs.type_id(&value.component_type)? as usize);
    codecs.write_value(&value.component_type, &value.value, output)
}

pub fn read_exact(
    input: &mut &[u8],
    codecs: &impl ComponentStreamCodec,
) -> io::Result<DataComponentExactPredicate> {
    let count = read_count(input)?;
    let expected = (0..count)
        .map(|_| read_typed(input, codecs))
        .collect::<io::Result<_>>()?;
    Ok(DataComponentExactPredicate { expected })
}

pub fn write_exact(
    output: &mut Vec<u8>,
    exact: &DataComponentExactPredicate,
    codecs: &impl ComponentStreamCodec,
) -> io::Result<()> {
    let mut encoded = Vec::new();
    put_varint(&mut encoded, exact.iter().len());
    for value in exact.iter() {
        write_typed(&mut encoded, value, codecs)?;
    }
    output.extend(encoded);
    Ok(())
}

/// Predicate value codecs translate concrete registry entries to and from
/// their registry-aware NBT codec payload.
pub trait PredicateStreamCodec: ComponentStreamCodec {
    fn read_predicate_value(
        &self,
        id: &str,
        payload: Tag,
    ) -> io::Result<super::predicates::DataComponentPredicate>;

    fn write_predicate_value(&self, entry: &super::predicates::SinglePredicate) -> io::Result<Tag>;
}

pub fn read_predicates(
    input: &mut &[u8],
    codecs: &impl PredicateStreamCodec,
) -> io::Result<Vec<super::predicates::SinglePredicate>> {
    use super::predicates::{AnyValue, CONCRETE_TYPES, DataComponentPredicate, SinglePredicate};
    use std::io::Read;

    let count = read_count(input)?;
    if count > 64 {
        return Err(invalid("too many component predicates"));
    }
    let mut result: Vec<SinglePredicate> = Vec::with_capacity(count);
    for _ in 0..count {
        let mut concrete = [0];
        input.read_exact(&mut concrete)?;
        let type_id = varint(input, 5)?;
        let concrete = concrete[0] != 0;
        let id = if concrete {
            CONCRETE_TYPES
                .get(type_id as usize)
                .copied()
                .ok_or_else(|| invalid("unknown concrete predicate type"))?
        } else {
            codecs.type_key(type_id)?
        };
        let payload = read_codec_nbt(input, Limits::default())?;
        let predicate = if concrete {
            if result.iter().any(|entry| {
                entry.id == id && !matches!(entry.predicate, DataComponentPredicate::AnyValue(_))
            }) {
                return Err(invalid("duplicate concrete component predicate"));
            }
            codecs.read_predicate_value(id, payload)?
        } else {
            if !matches!(payload, Tag::Compound(_)) {
                return Err(invalid("expected a map for component presence predicate"));
            }
            DataComponentPredicate::AnyValue(AnyValue {
                component_type: id.to_owned(),
            })
        };
        result.push(SinglePredicate {
            id: id.to_owned(),
            predicate,
        });
    }
    Ok(result)
}

pub fn write_predicates(
    output: &mut Vec<u8>,
    entries: &[super::predicates::SinglePredicate],
    codecs: &impl PredicateStreamCodec,
) -> io::Result<()> {
    use super::predicates::{CONCRETE_TYPES, DataComponentPredicate};

    if entries.len() > 64 {
        return Err(invalid("too many component predicates"));
    }
    let mut encoded = Vec::new();
    put_varint(&mut encoded, entries.len());
    for entry in entries {
        if let DataComponentPredicate::AnyValue(any) = &entry.predicate {
            encoded.push(0);
            put_varint(&mut encoded, codecs.type_id(&any.component_type)? as usize);
            write_codec_nbt(&mut encoded, &Tag::Compound(nbt::Compound::new()))?;
        } else {
            let type_id = CONCRETE_TYPES
                .iter()
                .position(|&id| id == entry.id)
                .ok_or_else(|| invalid("unknown concrete predicate type"))?;
            encoded.push(1);
            put_varint(&mut encoded, type_id);
            write_codec_nbt(&mut encoded, &codecs.write_predicate_value(entry)?)?;
        }
    }
    output.extend(encoded);
    Ok(())
}
