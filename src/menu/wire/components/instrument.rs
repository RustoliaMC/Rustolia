//! InstrumentComponent.STREAM_CODEC wraps an instrument holder. The inline
//! payload has its own sound holder and a native, unnamed chat component.
use super::*;
use crate::item_components_crafting::{
    equipment::Sound,
    wire::{Reader, StreamCodec},
};

const SOUNDS: &str = "minecraft:sound_event";
const DESCRIPTION_LIMITS: nbt::Limits = nbt::Limits {
    max_bytes: 16 * 1024,
    max_tags: 16 * 1024,
    max_depth: 32,
};

fn valid_description(value: &Tag) -> bool {
    lore::bounded(value, 0, &mut (DESCRIPTION_LIMITS.max_bytes as usize)).is_some()
        && crate::chat::ComponentSerialization::from_nbt(value).is_ok()
        && nbt::write_network(value)
            .is_ok_and(|bytes| bytes.len() as u64 <= DESCRIPTION_LIMITS.max_bytes)
}

pub(super) fn valid(value: &Tag, registry: Option<&RegistrySnapshot>) -> bool {
    if let Tag::Compound(fields) = value {
        return Item::instrument_definition(fields).is_some_and(|definition| {
            let sound = match definition.sound {
                Sound::Reference(key) => {
                    registry.is_none_or(|r| r.id(SOUNDS, key.as_str()).is_some())
                }
                Sound::Direct { .. } => true,
            };
            sound && definition.description.is_some_and(valid_description)
        });
    }
    Item::instrument_id(value).is_some_and(|name| {
        registry.is_none_or(|r| r.id(Item::INSTRUMENT, name.as_str()).is_some())
    })
}

fn sound_tag(sound: Sound) -> Tag {
    match sound {
        Sound::Reference(key) => Tag::String(key.as_str().into()),
        Sound::Direct { sound_id, range } => {
            let mut fields = Compound::new();
            fields.insert("sound_id", Tag::String(sound_id.as_str().into()));
            if let Some(range) = range {
                fields.insert("range", Tag::Float(range.to_bits()));
            }
            Tag::Compound(fields)
        }
    }
}

pub(super) fn hash(value: &Tag) -> Option<u32> {
    let Tag::Compound(fields) = value else {
        let id = Item::instrument_id(value)?;
        return super::hash(&Tag::String(id.as_str().into()), false);
    };
    let definition = Item::instrument_definition(fields)?;
    let description = definition
        .description
        .filter(|tag| valid_description(tag))?;
    let text = crate::chat::ComponentSerialization::from_nbt(description).ok()?;
    let description = crate::chat::ComponentSerialization::to_nbt(&text).ok()?;
    let mut fields: Compound = [
        ("sound_event", sound_tag(definition.sound)),
        (
            "use_duration",
            Tag::Float(definition.use_duration.to_bits()),
        ),
        ("range", Tag::Float(definition.range.to_bits())),
        ("description", description),
    ]
    .into_iter()
    .collect();
    if definition.durability_damage != 0 {
        fields.insert("durability_damage", Tag::Int(definition.durability_damage));
    }
    super::hash(&Tag::Compound(fields), false)
}

pub(super) fn read(data: &mut &[u8], registry: &RegistrySnapshot) -> io::Result<Tag> {
    let holder = varint(data, 5)?;
    if holder != 0 {
        let name = registry
            .name(Item::INSTRUMENT, holder - 1)
            .ok_or_else(|| invalid("unknown instrument"))?;
        return Ok(Tag::String(name.into()));
    }

    let mut input = Reader::new(data);
    let sound =
        Sound::read(&mut input, registry).map_err(|_| invalid("invalid instrument sound"))?;
    *data = input.remaining();
    let use_duration = Tag::Float(u32::from_be_bytes(crate::menu::wire::take(data)?));
    let range = Tag::Float(u32::from_be_bytes(crate::menu::wire::take(data)?));
    let damage = varint(data, 5)? as i32;
    let (description, consumed) = nbt::read_network_prefix(data, DESCRIPTION_LIMITS)
        .map_err(|_| invalid("invalid instrument description"))?;
    *data = &data[consumed..];
    let mut fields: Compound = [
        ("sound_event", sound_tag(sound)),
        ("use_duration", use_duration),
        ("range", range),
        ("description", description),
    ]
    .into_iter()
    .collect();
    if damage != 0 {
        fields.insert("durability_damage", Tag::Int(damage));
    }
    let value = Tag::Compound(fields);
    if !valid(&value, Some(registry)) {
        return Err(invalid("invalid inline instrument"));
    }
    Ok(value)
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    value: &Tag,
) -> io::Result<()> {
    if let Tag::Compound(fields) = value {
        let instrument = Item::instrument_definition(fields)
            .ok_or_else(|| invalid("invalid inline instrument"))?;
        let description = instrument
            .description
            .filter(|tag| valid_description(tag))
            .ok_or_else(|| invalid("invalid instrument description"))?;
        let sound = instrument
            .sound
            .encode(registry)
            .map_err(|_| invalid("invalid instrument sound"))?;
        bytes.push(0);
        bytes.extend(sound);
        bytes.extend(instrument.use_duration.to_be_bytes());
        bytes.extend(instrument.range.to_be_bytes());
        put_varint(bytes, instrument.durability_damage as usize);
        bytes.extend(
            nbt::write_network(description)
                .map_err(|_| invalid("invalid instrument description"))?,
        );
    } else {
        let id = Item::instrument_id(value)
            .and_then(|name| registry.id(Item::INSTRUMENT, name.as_str()))
            .ok_or_else(|| invalid("unknown instrument"))?;
        put_varint(bytes, id as usize + 1);
    }
    Ok(())
}
