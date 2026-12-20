//! ConduitBlockEntity persists only the current EntityReference. Active
//! state, frame size and sound timers are derived again after chunk load.
use super::ChunkData;
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::io;
use std::sync::Arc;

pub(crate) const CONDUIT: &str = "minecraft:conduit";
type Pos = [i32; 3];

fn decode(fields: &Compound) -> io::Result<Option<[u8; 16]>> {
    let Some(tag) = fields.get("Target") else {
        return Ok(None);
    };
    let Tag::IntArray(words) = tag else {
        return Err(invalid("invalid conduit target"));
    };
    if words.len() != 4 {
        return Err(invalid("invalid conduit UUID"));
    }
    let mut uuid = [0; 16];
    for (bytes, word) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Ok(Some(uuid))
}

fn encode(uuid: [u8; 16]) -> Tag {
    Tag::IntArray(
        uuid.as_chunks::<4>()
            .0
            .iter()
            .map(|&word| i32::from_be_bytes(word))
            .collect(),
    )
}

impl ChunkData {
    pub(crate) fn place_conduit(&mut self, pos: Pos) -> io::Result<()> {
        if !self.add_empty_entity(pos, CONDUIT)? {
            return Err(invalid("occupied conduit position"));
        }
        Ok(())
    }

    fn conduit(&self, pos: Pos) -> io::Result<(usize, &Compound)> {
        self.find_block_entity(pos, CONDUIT)?
            .ok_or_else(|| invalid("missing conduit"))
    }

    pub(crate) fn conduit_target(&self, pos: Pos) -> io::Result<Option<[u8; 16]>> {
        decode(self.conduit(pos)?.1)
    }

    /// Only the custom Target tag goes to the client, including on login.
    pub(crate) fn conduit_update(&self, pos: Pos) -> io::Result<Tag> {
        let mut tag = Compound::new();
        if let Some(uuid) = self.conduit_target(pos)? {
            tag.insert("Target", encode(uuid));
        }
        Ok(Tag::Compound(tag))
    }

    pub(crate) fn set_conduit_target(
        &mut self,
        pos: Pos,
        target: Option<[u8; 16]>,
    ) -> io::Result<()> {
        let (index, fields) = self.conduit(pos)?;
        if decode(fields)? == target {
            return Ok(());
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        match target {
            Some(uuid) => {
                fields.insert("Target", encode(uuid));
            }
            None => {
                fields.remove("Target");
            }
        }
        Ok(())
    }

    pub(crate) fn remove_conduit(&mut self, pos: Pos) -> io::Result<()> {
        let (index, fields) = self.conduit(pos)?;
        decode(fields)?;
        if fields
            .iter()
            .any(|(key, value)| match key.to_string_lossy().as_str() {
                "id" | "x" | "y" | "z" | "keepPacked" | "Target" => false,
                "components" => !matches!(value,Tag::Compound(v) if v.is_empty()),
                _ => true,
            })
        {
            return Err(invalid("unsupported conduit data"));
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(())
    }
}
