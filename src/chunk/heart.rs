//! CreakingHeartBlockEntity persists the protector UUID. The emitter,
//! heartbeat clock and comparator signal exist only while the chunk ticks.
use super::ChunkData;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub(crate) const ID: &str = "minecraft:creaking_heart";
type Pos = [i32; 3];
type Uuid = [u8; 16];

fn link(data: &Compound) -> io::Result<Option<Uuid>> {
    let Some(value) = data.get("creaking") else {
        return Ok(None);
    };
    let Tag::IntArray(parts) = value else {
        return Err(invalid("invalid creaking UUID"));
    };
    if parts.len() != 4 {
        return Err(invalid("invalid creaking UUID length"));
    }
    let mut id = [0; 16];
    for (chunk, part) in id.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
        chunk.copy_from_slice(&part.to_be_bytes());
    }
    Ok(Some(id))
}

fn write(data: &mut Compound, uuid: Option<Uuid>) {
    if let Some(id) = uuid {
        data.insert(
            "creaking",
            Tag::IntArray(
                id.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&p| i32::from_be_bytes(p))
                    .collect(),
            ),
        );
    } else {
        data.remove("creaking");
    }
}

impl ChunkData {
    pub(crate) fn add_heart(&mut self, pos: Pos) -> io::Result<bool> {
        self.add_empty_entity(pos, ID)
    }

    pub(crate) fn heart(&self, pos: Pos) -> io::Result<Option<Uuid>> {
        let (_, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing creaking heart"))?;
        link(fields)
    }

    pub(crate) fn heart_update(&self, pos: Pos) -> io::Result<Tag> {
        let mut data = Compound::new();
        write(&mut data, self.heart(pos)?);
        Ok(Tag::Compound(data))
    }

    pub(crate) fn set_heart(&mut self, pos: Pos, id: Option<Uuid>) -> io::Result<()> {
        let (index, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing creaking heart"))?;
        link(fields)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(data) = &mut entries[index] else {
            unreachable!()
        };
        write(data, id);
        Ok(())
    }

    pub(crate) fn remove_heart(&mut self, pos: Pos) -> io::Result<Option<Uuid>> {
        let (index, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing creaking heart"))?;
        if fields
            .iter()
            .any(|(key, value)| match key.to_string_lossy().as_str() {
                "id" | "x" | "y" | "z" | "keepPacked" | "creaking" => false,
                "components" => !matches!(value,Tag::Compound(items) if items.is_empty()),
                _ => true,
            })
        {
            return Err(invalid("removing creaking heart would lose custom data"));
        }
        let id = link(fields)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(id)
    }
}
