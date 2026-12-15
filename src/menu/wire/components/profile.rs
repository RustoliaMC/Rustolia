//! ResolvableProfile.STREAM_CODEC. Either uses a true discriminator for
//! GAME_PROFILE (UUID then name), false for Partial (optional name then UUID).
use super::*;
use crate::protocol::{put_string, read_string};

fn flag(data: &mut &[u8]) -> io::Result<bool> {
    let Some((&n, tail)) = data.split_first() else {
        return Err(invalid("short profile flag"));
    };
    *data = tail;
    match n {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid("invalid profile flag")),
    }
}

fn id(data: &mut &[u8]) -> io::Result<Tag> {
    let (uuid, rest) = data
        .split_at_checked(16)
        .ok_or_else(|| invalid("short profile id"))?;
    *data = rest;
    Ok(Tag::IntArray(
        uuid.as_chunks::<4>()
            .0
            .iter()
            .map(|&v| i32::from_be_bytes(v))
            .collect(),
    ))
}

fn string(data: &mut &[u8], max: usize) -> io::Result<Tag> {
    Ok(Tag::String(read_string(data, max)?.into()))
}

pub(super) fn read(data: &mut &[u8]) -> io::Result<Tag> {
    let mut fields = Compound::new();
    if flag(data)? {
        fields.insert("id", id(data)?);
        fields.insert("name", string(data, 16)?);
    } else {
        if flag(data)? {
            fields.insert("name", string(data, 16)?);
        }
        if flag(data)? {
            fields.insert("id", id(data)?);
        }
    }
    let count = varint(data, 5)?;
    if count > 16 {
        return Err(invalid("too many profile properties"));
    }
    if count != 0 {
        let mut entries = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let mut entry = Compound::new();
            entry.insert("name", string(data, 64)?);
            entry.insert("value", string(data, 32767)?);
            if flag(data)? {
                entry.insert("signature", string(data, 1024)?);
            }
            entries.push(Tag::Compound(entry));
        }
        fields.insert("properties", Tag::List(entries));
    }
    for key in ["texture", "cape", "elytra"] {
        if flag(data)? {
            fields.insert(key, string(data, 32767)?);
        }
    }
    if flag(data)? {
        let name = if flag(data)? { "slim" } else { "wide" };
        fields.insert("model", Tag::String(name.into()));
    }
    Ok(Tag::Compound(fields))
}

fn write_string(out: &mut Vec<u8>, fields: &Compound, key: &str) -> io::Result<()> {
    let Some(Tag::String(text)) = fields.get(key) else {
        return Err(invalid("missing profile field"));
    };
    put_string(out, &text.to_string_lossy());
    Ok(())
}

pub(super) fn write(out: &mut Vec<u8>, tag: &Tag) -> io::Result<()> {
    let Some(Tag::Compound(fields)) = Item::head_component(Item::PROFILE, tag) else {
        return Err(invalid("invalid profile"));
    };
    let name = fields.get("name").is_some();
    let uuid = match fields.get("id") {
        Some(Tag::IntArray(words)) => Some(words),
        _ => None,
    };
    if let (true, Some(id)) = (name, uuid) {
        out.push(1);
        out.extend(id.iter().copied().flat_map(i32::to_be_bytes));
        write_string(out, &fields, "name")?;
    } else {
        out.extend([0, u8::from(name)]);
        if name {
            write_string(out, &fields, "name")?;
        }
        out.push(u8::from(uuid.is_some()));
        if let Some(id) = uuid {
            out.extend(id.iter().copied().flat_map(i32::to_be_bytes));
        }
    }
    if let Some(Tag::List(entries)) = fields.get("properties") {
        put_varint(out, entries.len());
        for entry in entries {
            let Tag::Compound(entry) = entry else {
                return Err(invalid("invalid profile property"));
            };
            write_string(out, entry, "name")?;
            write_string(out, entry, "value")?;
            out.push(u8::from(entry.get("signature").is_some()));
            if entry.get("signature").is_some() {
                write_string(out, entry, "signature")?;
            }
        }
    } else {
        out.push(0);
    }
    for key in ["texture", "cape", "elytra"] {
        out.push(u8::from(fields.get(key).is_some()));
        if fields.get(key).is_some() {
            write_string(out, &fields, key)?;
        }
    }
    if let Some(Tag::String(model)) = fields.get("model") {
        out.extend([1, u8::from(*model == "slim")]);
    } else {
        out.push(0);
    }
    Ok(())
}
