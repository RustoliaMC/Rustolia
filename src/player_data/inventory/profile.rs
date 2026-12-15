//! ResolvableProfile.CODEC, ExtraCodecs.PROPERTY_MAP and PlayerSkin.Patch.
//! Keep the name-only / UUID-only variants unresolved. The client receives
//! a partial profile and its texture overrides without a network lookup here.
use super::*;

fn text(value: &Tag, limit: usize) -> Option<String> {
    let Tag::String(raw) = value else { return None };
    // The wire uses UTF-8, but NBT prefixes modified UTF-8 with a u16.
    if raw.as_utf16().len() > limit
        || raw
            .as_utf16()
            .iter()
            .map(|&c| match c {
                1..=127 => 1,
                0 | 128..=2047 => 2,
                _ => 3,
            })
            .sum::<usize>()
            > 65535
    {
        return None;
    }
    String::from_utf16(raw.as_utf16()).ok()
}

fn resource(value: &Tag) -> Option<Tag> {
    let id = text(value, 32767)?;
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", &id));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    (namespace.len() + 1 + path.len() <= 32767 && valid_identifier(namespace, path))
        .then(|| Tag::String(format!("{namespace}:{path}").into()))
}

fn properties(value: &Tag) -> Option<Vec<Tag>> {
    let entries = match value {
        Tag::List(entries) if entries.len() <= 16 => entries.clone(),
        Tag::Compound(fields) if fields.len() <= 16 => {
            let mut entries = Vec::new();
            for (name, values) in fields.iter() {
                let Tag::List(values) = values else {
                    return None;
                };
                if values.len() > 16 - entries.len() {
                    return None;
                }
                for value in values {
                    let mut entry = Compound::new();
                    entry.insert("name", Tag::String(name.clone()));
                    entry.insert("value", value.clone());
                    entries.push(Tag::Compound(entry));
                }
            }
            entries
        }
        _ => return None,
    };
    for entry in &entries {
        let Tag::Compound(fields) = entry else {
            return None;
        };
        text(fields.get("name")?, 64)?;
        text(fields.get("value")?, 32767)?;
        if let Some(signature) = fields.get("signature") {
            text(signature, 1024)?;
        }
        if fields.len() != 2 + usize::from(fields.get("signature").is_some()) {
            return None;
        }
    }
    Some(entries)
}

impl Item {
    pub(crate) const PROFILE: &str = "minecraft:profile";
    pub(crate) const NOTE_SOUND: &str = "minecraft:note_block_sound";

    pub(crate) fn head_component(key: &str, value: &Tag) -> Option<Tag> {
        if key == Self::NOTE_SOUND {
            return resource(value);
        }
        if key != Self::PROFILE {
            return None;
        }
        let mut out = Compound::new();
        let fields = match value {
            Tag::String(_) => {
                out.insert("name", value.clone());
                &out
            }
            Tag::Compound(data) => data,
            _ => return None,
        };
        if fields.iter().any(|(k, _)| {
            !matches!(
                k.to_string_lossy().as_str(),
                "name" | "id" | "Id" | "properties" | "texture" | "cape" | "elytra" | "model"
            )
        }) {
            return None;
        }
        let mut profile = Compound::new();
        if let Some(name) = fields.get("name") {
            if !text(name, 16)?.bytes().all(|b| b.is_ascii_graphic()) {
                return None;
            }
            profile.insert("name", name.clone());
        }
        if let Some(id) = fields.get("id") {
            if !matches!(id,Tag::IntArray(words) if words.len()==4) {
                return None;
            }
            profile.insert("id", id.clone());
        }
        // Paper's Partial.MAP_CODEC also accepts a legacy string Id.
        // A complete GameProfile takes precedence over the partial codec.
        if let Some(id) = fields.get("Id")
            && (profile.get("id").is_none() || profile.get("name").is_none())
        {
            let uuid = crate::play::parse_uuid(&text(id, 36)?).ok()?;
            profile.insert(
                "id",
                Tag::IntArray(
                    uuid.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&word| i32::from_be_bytes(word))
                        .collect(),
                ),
            );
        }
        if let Some(props) = fields.get("properties") {
            let entries = properties(props)?;
            if !entries.is_empty() {
                profile.insert("properties", Tag::List(entries));
            }
        }
        for key in ["texture", "cape", "elytra"] {
            if let Some(value) = fields.get(key) {
                profile.insert(key, resource(value)?);
            }
        }
        if let Some(model) = fields.get("model") {
            if !matches!(model,Tag::String(m) if *m=="wide" || *m=="slim") {
                return None;
            }
            profile.insert("model", model.clone());
        }
        Some(Tag::Compound(profile))
    }

    pub(crate) fn set_head_component(&mut self, key: &str, value: &Tag) -> bool {
        let Some(value) = Self::head_component(key, value) else {
            return false;
        };
        self.components.insert(key, value);
        true
    }
}
