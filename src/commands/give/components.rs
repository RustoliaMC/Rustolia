//! Parse ItemParser assignments using the SNBT cursor, then normalize codecs
//! into the same persistent component forms that the menu reader accepts.
//! Every assignment is validated before the item enters a player's mailbox.
use super::{CommandError, Item, RegistrySnapshot, block::qualified};
use crate::books::{WRITABLE_CONTENT, WRITTEN_CONTENT};
use crate::consumption::{custom, drink};
use crate::crafting::{fireworks, stew};
use crate::item_components_crafting::component::BlocksAttacks;
use crate::nbt::{Compound, Tag, snbt};
use crate::{brewing::CONTENTS, enchantments};

const BAD: CommandError = CommandError("Invalid or unsupported item component");

fn removal(key: &str) -> Option<&'static str> {
    match key {
        BlocksAttacks::ID => Some(BlocksAttacks::REMOVED),
        crate::anvil::REPAIRABLE => Some("!minecraft:repairable"),
        crate::enchanting::ENCHANTABLE => Some("!minecraft:enchantable"),
        enchantments::ACTIVE => Some("!minecraft:enchantments"),
        enchantments::STORED => Some("!minecraft:stored_enchantments"),
        _ => custom::removal::key(key),
    }
}

pub(crate) fn parse<'a>(
    input: &'a str,
    registry: &RegistrySnapshot,
) -> Result<(&'a str, Compound, &'a str), CommandError> {
    let n = input.find(['[', ' ']).unwrap_or(input.len());
    let (item, mut rest) = input.split_at(n);
    let mut values = Compound::new();
    if let Some(list) = rest.strip_prefix('[') {
        rest = list.trim_start();
        while !rest.starts_with(']') {
            if values.len() >= 16 {
                return Err(BAD);
            }
            let n = rest.find(['=', ',', ']']).ok_or(BAD)?;
            let key = rest[..n].trim_end();
            let name = qualified(key.strip_prefix('!').unwrap_or(key));
            let negative = removal(&name);
            if values.get(&name).is_some()
                || negative.is_some_and(|key| values.get(key).is_some())
                || registry
                    .id("minecraft:data_component_type", &name)
                    .is_none()
                || !supported(&name)
            {
                return Err(BAD);
            }
            if key.starts_with('!') {
                if rest[n..].starts_with('=') {
                    return Err(BAD);
                }
                values.insert(negative.ok_or(BAD)?, Tag::Compound(Compound::new()));
                rest = &rest[n..];
            } else {
                if !rest[n..].starts_with('=') {
                    return Err(BAD);
                }
                let (tag, remaining) = snbt::prefix(&rest[n + 1..]).map_err(|_| BAD)?;
                values.insert(name, tag);
                rest = remaining.trim_start();
            }
            if let Some(next) = rest.strip_prefix(',') {
                rest = next.trim_start();
            } else {
                break;
            }
        }
        rest = rest.strip_prefix(']').ok_or(BAD)?;
    }
    if !rest.is_empty() && !rest.starts_with(' ') {
        return Err(BAD);
    }
    Ok((item, values, rest))
}

pub(crate) fn supported(name: &str) -> bool {
    if name == BlocksAttacks::REMOVED || custom::removal::KEYS.contains(&name) {
        return true;
    }
    matches!(
        name,
        BlocksAttacks::ID
            | custom::FOOD
            | custom::USE
            | custom::REMAINDER
            | custom::COOLDOWN
            | custom::USE_EFFECTS
            | CONTENTS
            | drink::SCALE
            | stew::COMPONENT
            | Item::OMINOUS_AMPLIFIER
            | Item::INSTRUMENT
            | Item::RECIPES
            | Item::MAX_STACK_SIZE
            | Item::MAX_DAMAGE
            | Item::UNBREAKABLE
            | Item::PROFILE
            | Item::NOTE_SOUND
            | custom::DEATH_PROTECTION
            | Item::CONTAINER
            | WRITABLE_CONTENT
            | WRITTEN_CONTENT
            | crate::anvil::REPAIRABLE
            | crate::enchanting::ENCHANTABLE
            | enchantments::ACTIVE
            | enchantments::STORED
            | crate::anvil::CUSTOM_NAME
            | Item::LORE
            | "minecraft:damage"
            | Item::DAMAGE_RESISTANT
            | "minecraft:repair_cost"
            | "minecraft:dyed_color"
            | Item::MAP_ID
            | fireworks::EXPLOSION
            | fireworks::FIREWORKS
            | crate::smithing::TRIM
    )
}

pub(crate) fn item(
    id: &str,
    components: &Compound,
    registry: &RegistrySnapshot,
) -> Result<Item, CommandError> {
    let mut fields = Compound::new();
    fields.insert("id", Tag::String(id.into()));
    let patch = normalize_item_components(components).ok_or(BAD)?;
    fields.insert("components", Tag::Compound(patch));
    let mut item = Item::parse(&fields).map_err(|_| BAD)?;
    if item.components().get(Item::MAX_STACK_SIZE).is_some() {
        let default = registry
            .id("minecraft:item", &item.id)
            .and_then(|id| registry.item_metadata(id))
            .ok_or(BAD)?
            .max_stack_size;
        item.set_stack_size(item.stack_size(default).ok_or(BAD)?, default, false);
    }
    if let Some(Tag::Int(max @ 1..)) = item.components().get(Item::MAX_DAMAGE) {
        let default = registry
            .id("minecraft:item", &item.id)
            .and_then(|id| registry.item_metadata(id))
            .ok_or(BAD)?
            .max_damage;
        item.set_durability(*max as u32, default).map_err(|_| BAD)?;
    }
    crate::menu::metadata(registry, &item).map_err(|_| BAD)?;
    Ok(item)
}

fn as_float(value: &Tag) -> Option<Tag> {
    let n = match value {
        Tag::Float(bits) => f32::from_bits(*bits),
        Tag::Double(bits) => f64::from_bits(*bits) as f32,
        Tag::Byte(n) => f32::from(*n),
        Tag::Short(n) => f32::from(*n),
        Tag::Int(n) => *n as f32,
        Tag::Long(n) => *n as f32,
        _ => return None,
    };
    n.is_finite().then_some(Tag::Float(n.to_bits()))
}

fn number(fields: &mut Compound, key: &str, default: Option<f32>) -> Option<()> {
    if let Some(value) = fields.remove(key) {
        let value = as_float(&value)?;
        if default.is_none_or(|n| value != Tag::Float(n.to_bits())) {
            fields.insert(key, value);
        }
    }
    Some(())
}

fn unsigned(fields: &mut Compound, key: &str) -> Option<()> {
    if let Some(value) = fields.remove(key) {
        let n = match value {
            Tag::Byte(n) => n as u8,
            Tag::Int(n) => u8::try_from(n).ok()?,
            _ => return None,
        };
        if n > 0 {
            fields.insert(key, Tag::Byte(n as i8));
        }
    }
    Some(())
}

fn omit(fields: &mut Compound, key: &str, value: Tag) {
    if fields.get(key) == Some(&value) {
        fields.remove(key);
    }
}

fn identifier(tag: &mut Tag) -> Option<()> {
    let Tag::String(id) = tag else { return None };
    *id = qualified(&String::from_utf16(id.as_utf16()).ok()?).into();
    Some(())
}

fn optional_id(fields: &mut Compound, key: &str) -> Option<()> {
    if let Some(id) = fields.get_mut(key) {
        identifier(id)?;
    }
    Some(())
}

fn list(fields: &mut Compound, key: &str, edit: fn(&mut Compound) -> Option<()>) -> Option<()> {
    if let Some(tag) = fields.get_mut(key) {
        let Tag::List(values) = tag else { return None };
        for entry in values {
            let Tag::Compound(data) = entry else {
                return None;
            };
            edit(data)?;
        }
    }
    Some(())
}

fn effect(fields: &mut Compound) -> Option<()> {
    identifier(fields.get_mut("id")?)?;
    unsigned(fields, "amplifier")?;
    omit(fields, "duration", Tag::Int(0));
    omit(fields, "ambient", Tag::Byte(0));
    omit(fields, "show_particles", Tag::Byte(1));
    if fields.get("show_icon").is_none() {
        let particles = fields
            .get("show_particles")
            .cloned()
            .unwrap_or(Tag::Byte(1));
        fields.insert("show_icon", particles);
    }
    Some(())
}

fn step(fields: &mut Compound) -> Option<()> {
    identifier(fields.get_mut("type")?)?;
    let Tag::String(name) = fields.get("type")? else {
        return None;
    };
    match name.to_string_lossy().as_str() {
        "minecraft:apply_effects" => {
            list(fields, "effects", effect)?;
            number(fields, "probability", Some(1.))?;
        }
        "minecraft:remove_effects" => {
            let input = fields.get_mut("effects")?;
            if let Tag::List(entries) = input {
                for entry in entries.iter_mut() {
                    identifier(entry)?;
                }
                if entries.len() == 1 {
                    *input = entries.remove(0);
                }
            } else {
                identifier(input)?;
            }
        }
        "minecraft:play_sound" => identifier(fields.get_mut("sound")?)?,
        "minecraft:teleport_randomly" => {
            number(fields, "diameter", Some(16.))?;
            omit(fields, "directional_particles", Tag::Byte(1));
        }
        "minecraft:clear_all_effects" => (),
        _ => return None,
    }
    Some(())
}

fn explosion(fields: &mut Compound) -> Option<()> {
    for key in ["colors", "fade_colors"] {
        if let Some(tag @ Tag::IntArray(_)) = fields.get_mut(key) {
            let Tag::IntArray(values) = tag else {
                return None;
            };
            *tag = Tag::List(values.iter().copied().map(Tag::Int).collect());
        }
        omit(fields, key, Tag::List(Vec::new()));
    }
    omit(fields, "has_trail", Tag::Byte(0));
    omit(fields, "has_twinkle", Tag::Byte(0));
    Some(())
}

// Filterable.codec accepts either a raw value or a raw/filtered record.
// Only signed pages use the text component codec. Keep rich text opaque.
fn book_text(value: &mut Tag, signed_page: bool) -> Option<()> {
    fn literal(value: &mut Tag, signed: bool) -> Option<()> {
        if signed
            && let Tag::Compound(fields) = value
            && fields.len() == 1
        {
            *value = fields.remove("text")?;
        }
        matches!(value, Tag::String(_)).then_some(())
    }
    if let Tag::Compound(fields) = value
        && fields.get("raw").is_some()
    {
        literal(fields.get_mut("raw")?, signed_page)?;
        if let Some(filtered) = fields.get_mut("filtered") {
            literal(filtered, signed_page)?;
        }
    } else {
        literal(value, signed_page)?;
        let mut fields = Compound::new();
        fields.insert("raw", value.clone());
        *value = Tag::Compound(fields);
    }
    Some(())
}

fn normalize(key: &str, mut value: Tag, depth: u8) -> Option<Tag> {
    if matches!(key, Item::PROFILE | Item::NOTE_SOUND) {
        return Item::head_component(key, &value);
    }
    if matches!(value, Tag::String(_)) && matches!(key, CONTENTS | custom::REMAINDER) {
        let mut fields = Compound::new();
        fields.insert(if key == CONTENTS { "potion" } else { "id" }, value);
        value = Tag::Compound(fields);
    }
    match (key, &mut value) {
        (Item::CONTAINER, Tag::List(entries)) => {
            if entries.len() > 54 || depth >= 9 {
                return None;
            }
            for entry in entries.iter_mut() {
                let Tag::Compound(slot) = entry else {
                    return None;
                };
                let item = slot.get_mut("item")?;
                if let Tag::String(id) = item {
                    let mut fields = Compound::new();
                    fields.insert("id", Tag::String(id.clone()));
                    *item = Tag::Compound(fields);
                }
                let Tag::Compound(fields) = item else {
                    return None;
                };
                identifier(fields.get_mut("id")?)?;
                omit(fields, "count", Tag::Int(1));
                omit(fields, "components", Tag::Compound(Compound::new()));
                if let Some(Tag::Compound(patch)) = fields.get_mut("components") {
                    *patch = normalize_patch(patch, depth + 1)?;
                }
            }
            entries.sort_by_key(|entry| match entry {
                Tag::Compound(slot) => slot.get("slot").and_then(|value| match value {
                    Tag::Int(n) => Some(*n),
                    _ => None,
                }),
                _ => None,
            });
        }
        (Item::INSTRUMENT, tag) => identifier(tag)?,
        (Item::DAMAGE_RESISTANT, Tag::Compound(fields)) => match fields.get_mut("types")? {
            Tag::String(name) => {
                let key = String::from_utf16(name.as_utf16()).ok()?;
                *name = match key.strip_prefix('#') {
                    Some(tag) => format!("#{}", qualified(tag)).into(),
                    None => qualified(&key).into(),
                };
            }
            Tag::List(entries) => {
                for entry in entries.iter_mut() {
                    identifier(entry)?;
                }
                if entries.len() == 1 {
                    let single = entries.pop()?;
                    fields.insert("types", single);
                }
            }
            _ => return None,
        },
        (WRITABLE_CONTENT | WRITTEN_CONTENT, Tag::Compound(fields)) => {
            let signed = key == WRITTEN_CONTENT;
            if signed {
                book_text(fields.get_mut("title")?, false)?;
                omit(fields, "generation", Tag::Int(0));
                omit(fields, "resolved", Tag::Byte(0));
            }
            if let Some(Tag::List(pages)) = fields.get_mut("pages") {
                for page in pages {
                    book_text(page, signed)?;
                }
            }
            omit(fields, "pages", Tag::List(Vec::new()));
        }
        (custom::FOOD, Tag::Compound(fields)) => {
            number(fields, "saturation", None)?;
            omit(fields, "can_always_eat", Tag::Byte(0));
        }
        (custom::DEATH_PROTECTION, Tag::Compound(fields)) => {
            list(fields, "death_effects", step)?;
            omit(fields, "death_effects", Tag::List(Vec::new()));
        }
        (custom::USE, Tag::Compound(fields)) => {
            number(fields, "consume_seconds", Some(1.6))?;
            omit(fields, "animation", Tag::String("eat".into()));
            optional_id(fields, "sound")?;
            omit(fields, "sound", Tag::String(custom::EAT_SOUND.into()));
            omit(fields, "has_consume_particles", Tag::Byte(1));
            list(fields, "on_consume_effects", step)?;
            omit(fields, "on_consume_effects", Tag::List(Vec::new()));
        }
        (custom::USE_EFFECTS, Tag::Compound(fields)) => {
            number(fields, "speed_multiplier", Some(0.2))?;
            omit(fields, "can_sprint", Tag::Byte(0));
            omit(fields, "interact_vibrations", Tag::Byte(1));
        }
        (custom::COOLDOWN, Tag::Compound(fields)) => {
            number(fields, "seconds", None)?;
            optional_id(fields, "cooldown_group")?;
        }
        (custom::REMAINDER, Tag::Compound(fields)) => {
            optional_id(fields, "id")?;
            omit(fields, "count", Tag::Int(1));
            omit(fields, "components", Tag::Compound(Compound::new()));
            if let Some(Tag::Compound(patch)) = fields.get_mut("components") {
                if patch.len() > 16
                    || patch
                        .iter()
                        .any(|(key, _)| !custom::remainder_key(&qualified(&key.to_string_lossy())))
                {
                    return None;
                }
                *patch = normalize_patch(patch, depth + 1)?;
            }
        }
        (drink::SCALE, value) => return as_float(value),
        (CONTENTS, Tag::Compound(fields)) => {
            optional_id(fields, "potion")?;
            list(fields, "custom_effects", effect)?;
            omit(fields, "custom_effects", Tag::List(Vec::new()));
        }
        (Item::RECIPES, Tag::List(entries)) => {
            for entry in entries {
                identifier(entry)?;
            }
        }
        (stew::COMPONENT, Tag::List(entries)) => {
            for entry in entries {
                let Tag::Compound(fields) = entry else {
                    return None;
                };
                identifier(fields.get_mut("id")?)?;
                omit(fields, "duration", Tag::Int(160));
            }
        }
        (crate::anvil::REPAIRABLE, tag) => {
            use crate::components::{ComponentValueCodec, NbtValues};
            let repair = crate::anvil::repairable(tag, None).ok()?;
            return NbtValues.decode_json(key, &repair.to_json()).ok();
        }
        (enchantments::ACTIVE | enchantments::STORED, Tag::Compound(fields)) => {
            let mut entries = Compound::new();
            for (name, value) in fields.iter() {
                let key = qualified(&String::from_utf16(name.as_utf16()).ok()?);
                if entries.insert(key, value.clone()).is_some() {
                    return None;
                }
            }
            *fields = entries;
        }
        (crate::smithing::TRIM, Tag::Compound(fields)) => {
            optional_id(fields, "material")?;
            optional_id(fields, "pattern")?;
        }
        (fireworks::EXPLOSION, Tag::Compound(fields)) => explosion(fields)?,
        (fireworks::FIREWORKS, Tag::Compound(fields)) => {
            unsigned(fields, "flight_duration")?;
            list(fields, "explosions", explosion)?;
            omit(fields, "explosions", Tag::List(Vec::new()));
        }
        (crate::anvil::CUSTOM_NAME, Tag::Compound(fields)) if fields.len() == 1 => {
            return fields.remove("text");
        }
        _ => (),
    }
    Some(value)
}

/// Shared by ItemParser and structured item arguments on /summon and /data.
/// The receiving stack still goes through the registered item component checks.
pub(crate) fn normalize_item_components(input: &Compound) -> Option<Compound> {
    normalize_patch(input, 0)
}

fn normalize_patch(input: &Compound, depth: u8) -> Option<Compound> {
    let mut result = Compound::new();
    for (key, tag) in input.iter() {
        let raw = String::from_utf16(key.as_utf16()).ok()?;
        let name = if let Some(removed) = raw.strip_prefix('!') {
            let component = qualified(removed);
            if !matches!(tag, Tag::Compound(body) if body.is_empty())
                || result.get(&component).is_some()
            {
                return None;
            }
            removal(&component)?.to_owned()
        } else {
            let component = qualified(&raw);
            if removal(&component).is_some_and(|key| result.get(key).is_some()) {
                return None;
            }
            component
        };
        let tag = normalize(&name, tag.clone(), depth)?;
        if result.insert(name, tag).is_some() {
            return None;
        }
    }
    Some(result)
}
