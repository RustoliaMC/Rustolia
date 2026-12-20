//! TheEndGatewayBlockEntity saves age and its optional exit. Cooldown and
//! search state belong to the live block entity, never to its disk record.
use super::*;
use crate::protocol::invalid;
use std::io;

type Pos = [i32; 3];
const ID: &str = "minecraft:end_gateway";

fn spawnable([x, y, z]: Pos) -> bool {
    (-30_000_000..30_000_000).contains(&x)
        && (-30_000_000..30_000_000).contains(&z)
        && (-20_000_000..20_000_000).contains(&y)
}

impl ChunkData {
    fn gateway_record(&self, pos: Pos) -> io::Result<(usize, &Compound)> {
        self.find_block_entity(pos, ID)?
            .ok_or_else(|| invalid("missing End gateway"))
    }

    pub(crate) fn gateway_age(&self, pos: Pos) -> io::Result<i64> {
        match self.gateway_record(pos)?.1.get("Age") {
            None => Ok(0),
            Some(&Tag::Long(age)) => Ok(age),
            _ => Err(invalid("invalid End gateway age")),
        }
    }

    pub(crate) fn gateway_exact(&self, pos: Pos) -> io::Result<bool> {
        match self.gateway_record(pos)?.1.get("ExactTeleport") {
            None | Some(Tag::Byte(0)) => Ok(false),
            Some(Tag::Byte(1)) => Ok(true),
            _ => Err(invalid("invalid End gateway exact flag")),
        }
    }

    pub(crate) fn gateway_exit(&self, pos: Pos) -> io::Result<Option<(Pos, bool)>> {
        let exact = self.gateway_exact(pos)?;
        let (_, record) = self.gateway_record(pos)?;
        let exit = match record.get("exit_portal") {
            None => return Ok(None),
            Some(Tag::IntArray(p)) => p
                .as_slice()
                .try_into()
                .map_err(|_| invalid("invalid End gateway exit length"))?,
            _ => return Err(invalid("invalid End gateway exit")),
        };
        // Never turn unsupported disk data into permission to generate a new exit.
        if !spawnable(exit) {
            return Err(invalid("invalid End gateway destination"));
        }
        Ok(Some((exit, exact)))
    }

    fn gateway_record_mut(&mut self, pos: Pos) -> io::Result<&mut Compound> {
        let index = self.gateway_record(pos)?.0;
        let Some(Tag::List(list)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Tag::Compound(fields) = &mut list[index] else {
            unreachable!()
        };
        Ok(fields)
    }

    pub(crate) fn set_gateway_exit(&mut self, pos: Pos, exit: Pos, exact: bool) -> io::Result<()> {
        if !spawnable(exit) || self.gateway_exit(pos)?.is_some() {
            return Err(invalid("invalid or already linked End gateway"));
        }
        self.gateway_age(pos)?;
        let record = self.gateway_record_mut(pos)?;
        record.insert("exit_portal", Tag::IntArray(exit.to_vec()));
        if exact {
            record.insert("ExactTeleport", Tag::Byte(1));
        } else {
            record.remove("ExactTeleport");
        }
        Ok(())
    }

    pub(crate) fn set_gateway_age(&mut self, pos: Pos, age: i64) -> io::Result<()> {
        let record = self.gateway_record_mut(pos)?;
        match record.get_mut("Age") {
            Some(Tag::Long(current)) => *current = age,
            None => {
                record.insert("Age", Tag::Long(age));
            }
            _ => return Err(invalid("invalid End gateway age")),
        }
        Ok(())
    }

    /// saveCustomOnly, including fastutil iteration order. No private
    /// fields, coordinates, IDs or item components reach the client.
    pub(crate) fn gateway_update(&self, pos: Pos) -> io::Result<Tag> {
        let mut result = Compound::new();
        let exit = self.gateway_exit(pos)?;
        if self.gateway_exact(pos)? {
            result.insert("ExactTeleport", Tag::Byte(1));
        }
        result.insert("Age", Tag::Long(self.gateway_age(pos)?));
        if let Some((exit, _)) = exit {
            result.insert("exit_portal", Tag::IntArray(exit.to_vec()));
        }
        Ok(Tag::Compound(result))
    }
}
