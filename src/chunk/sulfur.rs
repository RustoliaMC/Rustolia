//! PotentSulfurBlockEntity persists seconds until the next phase. The
//! eruption timestamp belongs to the client animation, not the save.
use super::ChunkData;
use crate::{nbt::Tag, protocol::invalid, redstone::sulfur::ID};
use std::io;
use std::sync::Arc;

impl ChunkData {
    fn sulfur_data(&self, pos: [i32; 3]) -> io::Result<(usize, i32)> {
        let (index, fields) = self
            .find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing potent sulfur block entity"))?;
        let countdown = match fields.get("countdown") {
            Some(&Tag::Int(n)) => n,
            None => -1,
            _ => return Err(invalid("invalid geyser countdown")),
        };
        Ok((index, countdown))
    }

    pub(crate) fn potent_sulfur(&self, pos: [i32; 3]) -> io::Result<i32> {
        Ok(self.sulfur_data(pos)?.1)
    }

    pub(crate) fn set_sulfur_countdown(&mut self, pos: [i32; 3], n: i32) -> io::Result<()> {
        let (index, _) = self.sulfur_data(pos)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut entries[index] else {
            unreachable!()
        };
        fields.insert("countdown", Tag::Int(n));
        Ok(())
    }

    pub(crate) fn add_potent_sulfur(&mut self, pos: [i32; 3]) -> io::Result<()> {
        if !self.add_empty_entity(pos, ID)? {
            return Err(invalid("occupied potent sulfur position"));
        }
        self.set_sulfur_countdown(pos, -1)
    }

    pub(crate) fn remove_potent_sulfur(&mut self, pos: [i32; 3]) -> io::Result<()> {
        let (index, _) = self.sulfur_data(pos)?;
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &entries[index] else {
            unreachable!()
        };
        if fields
            .iter()
            .any(|(key, value)| match key.to_string_lossy().as_str() {
                "id" | "x" | "y" | "z" | "keepPacked" | "countdown" => false,
                "components" => !matches!(value, Tag::Compound(c) if c.is_empty()),
                _ => true,
            })
        {
            return Err(invalid("custom potent sulfur block entity"));
        }
        entries.remove(index);
        Ok(())
    }
}
