//! ByteBufCodecs.holderSet: zero followed by a tag identifier or a
//! count biased by one followed by raw holder registry ids.
use super::{Item, RegistrySnapshot, Tag, invalid, io, put_varint, varint};
use crate::protocol::{put_string, read_string};

pub(super) fn read(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    stack: &mut Item,
    template: bool,
) -> io::Result<bool> {
    let count = varint(data, 5)? as usize;
    let types = if count == 0 {
        let key = read_string(data, 32767)?;
        Tag::String(format!("#{key}").into())
    } else {
        if count - 1 > Item::MAX_DAMAGE_TYPES {
            return Ok(false);
        }
        let mut entries = Vec::with_capacity(count - 1);
        for _ in 1..count {
            let Some(id) = registry.name(Item::DAMAGE_TABLE, varint(data, 5)?) else {
                return Ok(false);
            };
            entries.push(Tag::String(id.into()));
        }
        if entries.len() == 1 {
            entries.remove(0)
        } else {
            Tag::List(entries)
        }
    };
    Ok(stack.set_resistance(types, template, registry))
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    value: &Tag,
) -> io::Result<()> {
    let Tag::Compound(fields) = value else {
        return Err(invalid("invalid damage resistance"));
    };
    let entries = match fields.get("types") {
        Some(Tag::List(tags)) => tags.as_slice(),
        Some(tag @ Tag::String(name)) => {
            if let Some(key) = name.to_string_lossy().strip_prefix('#') {
                if registry.damage_tag(key).is_none() {
                    return Err(invalid("unknown resistance tag"));
                }
                put_varint(bytes, 0);
                put_string(bytes, key);
                return Ok(());
            }
            std::slice::from_ref(tag)
        }
        _ => return Err(invalid("invalid damage resistance types")),
    };
    put_varint(bytes, entries.len() + 1);
    for entry in entries {
        let Tag::String(name) = entry else {
            return Err(invalid("invalid damage type"));
        };
        let id = registry
            .id(Item::DAMAGE_TABLE, &name.to_string_lossy())
            .ok_or_else(|| invalid("unknown damage type"))?;
        put_varint(bytes, id as usize);
    }
    Ok(())
}
