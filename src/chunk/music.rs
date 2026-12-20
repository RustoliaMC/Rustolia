//! Daylight detectors and decorative heads have different block-entity ids.
//! SkullBlockEntity stores just the profile, sound and custom name from
//! the stack. VanillaBlockLoot copies all three only for player heads.
use super::{BlockState, ChunkData};
use crate::{
    nbt::{Compound, Tag},
    player_data::Item,
    protocol::invalid,
};
use std::io;
use std::sync::Arc;

pub(crate) const DAYLIGHT: &str = "minecraft:daylight_detector";
const SKULL: &str = "minecraft:skull";
const FIELDS: [(&str, &str); 3] = [
    ("profile", Item::PROFILE),
    ("note_block_sound", Item::NOTE_SOUND),
    ("custom_name", crate::anvil::CUSTOM_NAME),
];

pub(super) fn head_fields(fields: &Compound) -> io::Result<Compound> {
    let mut clean = Compound::new();
    for (field, key) in FIELDS {
        if let Some(value) = fields.get(field) {
            let copy = if key == crate::anvil::CUSTOM_NAME {
                let value = match value {
                    Tag::Compound(text) if text.len() == 1 => text
                        .get("text")
                        .ok_or_else(|| invalid("unsupported skull name"))?,
                    other => other,
                };
                if !matches!(value,Tag::String(name) if crate::anvil::valid_name(name)) {
                    return Err(invalid("unsupported skull name"));
                }
                value.clone()
            } else {
                Item::head_component(key, value)
                    .ok_or_else(|| invalid("invalid skull component"))?
            };
            clean.insert(field, copy);
        }
    }
    Ok(clean)
}

pub(crate) fn skull(state: &BlockState) -> bool {
    let name = state.name();
    *name == "minecraft:skeleton_skull"
        || *name == "minecraft:skeleton_wall_skull"
        || *name == "minecraft:wither_skeleton_skull"
        || *name == "minecraft:wither_skeleton_wall_skull"
        || *name == "minecraft:zombie_head"
        || *name == "minecraft:zombie_wall_head"
        || *name == "minecraft:player_head"
        || *name == "minecraft:player_wall_head"
        || *name == "minecraft:creeper_head"
        || *name == "minecraft:creeper_wall_head"
        || *name == "minecraft:dragon_head"
        || *name == "minecraft:dragon_wall_head"
        || *name == "minecraft:piglin_head"
        || *name == "minecraft:piglin_wall_head"
}

impl ChunkData {
    fn music_entity(&self, [x, y, z]: [i32; 3]) -> io::Result<&'static str> {
        match self.block(x, y, z) {
            Some(state) if *state.name() == DAYLIGHT => Ok(DAYLIGHT),
            Some(state) if skull(state) => Ok(SKULL),
            _ => Err(invalid("expected head or daylight detector")),
        }
    }

    pub(crate) fn place_music(&mut self, pos: [i32; 3], held: Option<&Item>) -> io::Result<()> {
        let id = self.music_entity(pos)?;
        if !self.add_empty_entity_id(pos, id)? {
            return Err(invalid("occupied head or daylight detector position"));
        }
        if id == SKULL
            && let Some(item) = held
        {
            let [x, y, z] = pos;
            if self
                .block(x, y, z)
                .unwrap()
                .name()
                .to_string_lossy()
                .replace("_wall_", "_")
                != item.id
            {
                return Err(invalid("skull item mismatch"));
            }
            let Some(Tag::List(entries)) =
                Arc::make_mut(&mut self.fields).get_mut("block_entities")
            else {
                unreachable!()
            };
            let Some(Tag::Compound(fields)) = entries.last_mut() else {
                unreachable!()
            };
            for (field, key) in FIELDS {
                if let Some(value) = item.components().get(key) {
                    fields.insert(field, value.clone());
                }
            }
            head_fields(fields)?;
        }
        Ok(())
    }

    pub(crate) fn skull_update(&self, pos: [i32; 3]) -> Option<Tag> {
        if self.music_entity(pos).ok()? != SKULL {
            return None;
        }
        let (_, fields) = self.find_block_entity_id(pos, SKULL).ok()??;
        // A block-entity-only update must also clear an old profile after
        // /data remove deletes the last field.
        Some(Tag::Compound(head_fields(fields).ok()?))
    }

    // getUpdateTag emits the known fields, not disk-only or plugin data.
    pub(crate) fn skull_tag(fields: &Compound) -> Option<Tag> {
        let data = head_fields(fields).ok()?;
        (!data.is_empty()).then_some(Tag::Compound(data))
    }

    fn skull_stack(&self, pos @ [x, y, z]: [i32; 3], drop: bool) -> io::Result<(usize, Item)> {
        if self.music_entity(pos)? != SKULL {
            return Err(invalid("expected skull"));
        }
        let (index, fields) = self
            .find_block_entity_id(pos, SKULL)?
            .ok_or_else(|| invalid("missing skull"))?;
        if drop
            && fields
                .iter()
                .any(|(key, value)| match key.to_string_lossy().as_str() {
                    "x" | "y" | "z" | "id" | "keepPacked" | "profile" | "note_block_sound"
                    | "custom_name" => false,
                    "components" => {
                        !matches!(value,Tag::Compound(components) if components.is_empty())
                    }
                    _ => true,
                })
        {
            return Err(invalid("unsupported skull data"));
        }
        let mut item = Item::new(
            &self
                .block(x, y, z)
                .unwrap()
                .name()
                .to_string_lossy()
                .replace("_wall_", "_"),
            1,
        )?;
        let clean = head_fields(fields)?;
        for (field, key) in FIELDS {
            let Some(value) = clean.get(field) else {
                continue;
            };
            if key == crate::anvil::CUSTOM_NAME {
                let Tag::String(name) = value else {
                    unreachable!()
                };
                item.set_custom_name(Some(&name.to_string_lossy()))?;
            } else if (!drop || item.id == "minecraft:player_head")
                && !item.set_head_component(key, value)
            {
                return Err(invalid("invalid skull data"));
            }
        }
        Ok((index, item))
    }

    pub(crate) fn pick_skull(&self, pos: [i32; 3]) -> io::Result<Item> {
        self.skull_stack(pos, false).map(|(_, item)| item)
    }

    pub(crate) fn remove_skull(&mut self, pos: [i32; 3]) -> io::Result<Item> {
        let (index, item) = self.skull_stack(pos, true)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(item)
    }

    pub(crate) fn remove_music(&mut self, pos: [i32; 3]) -> io::Result<()> {
        let id = self.music_entity(pos)?;
        self.remove_simple_entity_id(pos, id)
    }

    pub(crate) fn note_sound(&self, pos: [i32; 3]) -> Option<String> {
        if self.music_entity(pos).ok()? != SKULL {
            return None;
        }
        let (_, fields) = self.find_block_entity_id(pos, SKULL).ok()??;
        let Tag::String(raw) =
            Item::head_component(Item::NOTE_SOUND, fields.get("note_block_sound")?)?
        else {
            return None;
        };
        Some(raw.to_string_lossy())
    }
}
