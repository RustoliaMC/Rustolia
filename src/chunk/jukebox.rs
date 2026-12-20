//! Only an active song has a ticks_since_song_started field. Finishing
//! playback leaves the record, including its item components, in the slot.
use super::{ChunkData, chest};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::registry::{JukeboxSong, RegistrySnapshot};
use std::io;
use std::sync::Arc;

pub(crate) const JUKEBOX: &str = "minecraft:jukebox";
const TICKS: &str = "ticks_since_song_started";
type Pos = [i32; 3];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Jukebox {
    pub record: Option<Item>,
    pub ticks: Option<i64>,
}

impl Jukebox {
    pub fn song(&self, registry: &RegistrySnapshot) -> Option<JukeboxSong> {
        registry.jukebox_song(&self.record.as_ref()?.id)
    }

    pub fn signal(&self, registry: &RegistrySnapshot) -> u8 {
        self.song(registry).map_or(0, |s| s.signal)
    }

    fn validate(&self, registry: &RegistrySnapshot) -> io::Result<()> {
        if let Some(item) = &self.record {
            chest::validate(item, registry)?;
            if item.count != 1
                || item.map_post_processing().is_some()
                || self.song(registry).is_none()
            {
                return Err(invalid("unsupported jukebox record"));
            }
        }
        if let Some(ticks) = self.ticks
            && (ticks < 0 || self.song(registry).is_none_or(|s| ticks > s.stop_at))
        {
            return Err(invalid("invalid jukebox timer"));
        }
        Ok(())
    }

    fn read(fields: &Compound, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut value = Self::default();
        for (key, tag) in fields.iter() {
            match (key.to_string_lossy().as_str(), tag) {
                ("id" | "x" | "y" | "z", _) | ("keepPacked", Tag::Byte(0)) => {}
                ("components", Tag::Compound(c)) if c.is_empty() => {}
                ("RecordItem", Tag::Compound(stack)) => {
                    let item = Item::parse(stack)?;
                    if item.compound(None) != *tag {
                        return Err(invalid("noncanonical jukebox record"));
                    }
                    value.record = Some(item);
                }
                (TICKS, &Tag::Long(ticks)) => value.ticks = Some(ticks),
                _ => return Err(invalid("protected jukebox data")),
            }
        }
        value.validate(registry)?;
        Ok(value)
    }
}

impl ChunkData {
    pub(crate) fn jukebox(&self, pos: Pos, registry: &RegistrySnapshot) -> io::Result<Jukebox> {
        let (_, fields) = self
            .find_block_entity(pos, JUKEBOX)?
            .ok_or_else(|| invalid("missing jukebox"))?;
        Jukebox::read(fields, registry)
    }

    /// Read the playback state for a plugin inventory snapshot.
    pub fn jukebox_playing(&self, pos: [i32; 3], registry: &RegistrySnapshot) -> io::Result<bool> {
        Ok(self.jukebox(pos, registry)?.ticks.is_some())
    }

    pub(crate) fn set_jukebox(
        &mut self,
        pos: Pos,
        value: &Jukebox,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        value.validate(registry)?;
        let index = if let Some((index, fields)) = self.find_block_entity(pos, JUKEBOX)? {
            Jukebox::read(fields, registry)?;
            index
        } else {
            self.add_empty_entity(pos, JUKEBOX)?;
            self.block_entities().map_err(io::Error::other)?.len() - 1
        };
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entities[index] else {
            unreachable!()
        };
        fields.remove("RecordItem");
        fields.remove(TICKS);
        if let Some(record) = &value.record {
            fields.insert("RecordItem", record.compound(None));
        }
        if let Some(ticks) = value.ticks {
            fields.insert(TICKS, Tag::Long(ticks));
        }
        Ok(())
    }

    pub(crate) fn remove_jukebox(
        &mut self,
        pos: Pos,
        registry: &RegistrySnapshot,
    ) -> io::Result<Jukebox> {
        let (index, fields) = self
            .find_block_entity(pos, JUKEBOX)?
            .ok_or_else(|| invalid("missing jukebox"))?;
        let value = Jukebox::read(fields, registry)?;
        let Some(Tag::List(entities)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entities.remove(index);
        Ok(value)
    }

    pub(crate) fn playing_jukeboxes(&self, registry: &RegistrySnapshot) -> Vec<(Pos, i64)> {
        let Ok(entries) = self.block_entities() else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| {
                let Tag::Compound(fields) = entry else {
                    return None;
                };
                if !matches!(fields.get("id"),Some(Tag::String(id)) if *id==JUKEBOX)
                    || fields.get(TICKS).is_none()
                {
                    return None;
                }
                let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                    (fields.get("x"), fields.get("y"), fields.get("z"))
                else {
                    return None;
                };
                let pos = [x, y, z];
                if !self
                    .block(x, y, z)?
                    .property("has_record")
                    .is_some_and(|v| *v == "true")
                {
                    return None;
                }
                let value = self.jukebox(pos, registry).ok()?;
                Some((pos, value.song(registry)?.stop_at))
            })
            .collect()
    }

    // The loaded actor caches the duration, never the entry index: adjacent
    // block entities can disappear without changing this jukebox.
    pub(crate) fn advance_jukebox(&mut self, pos: Pos, stop_at: i64) -> Option<i64> {
        let (index, _) = self.find_block_entity(pos, JUKEBOX).ok()??;
        let Tag::List(entities) = Arc::make_mut(&mut self.fields).get_mut("block_entities")? else {
            return None;
        };
        let Tag::Compound(fields) = entities.get_mut(index)? else {
            return None;
        };
        let Tag::Long(ticks) = fields.get_mut(TICKS)? else {
            return None;
        };
        let before = *ticks;
        if before >= stop_at {
            fields.remove(TICKS);
        } else {
            *ticks += 1;
        }
        Some(before)
    }
}
