//! Game-master inspect packets bypass command aliases and Bukkit command grants.
//! Fetch the owner snapshot without mutating the inspected object.
use super::*;
use crate::commands::data::{Candidate, CandidateSink, Selector};
use crate::nbt::{Compound, Tag};
use crate::protocol::put_varint;

struct ById(i32, Option<Candidate>);
impl CandidateSink for ById {
    fn include(&mut self, candidate: Candidate) {
        if candidate.id == self.0 {
            self.1 = Some(candidate);
        }
    }
}

fn response(transaction: u32, tag: Option<&Compound>) -> io::Result<Packet> {
    let mut payload = Vec::new();
    put_varint(&mut payload, transaction as usize);
    if let Some(tag) = tag {
        payload.extend(
            crate::nbt::write_network(&Tag::Compound(tag.clone())).map_err(io::Error::other)?,
        );
    } else {
        // End tag denotes a missing block entity, distinct from an empty compound.
        payload.push(0);
    }
    Ok(Packet { id: 126, payload })
}

impl Player {
    pub(super) fn tag_query(
        &self,
        session: &mut Session<'_>,
        kind: u32,
        mut input: &[u8],
    ) -> io::Result<()> {
        let transaction = varint(&mut input, 5)?;
        let allowed = session.slot.operator_level().is_none_or(|level| level >= 2);
        let data = if kind == 2 {
            let pos = crate::protocol::unpack_position(i64::from_be_bytes(read(&mut input)?));
            end(input)?;
            if !allowed {
                return Ok(());
            }
            session
                .world
                .block_data(pos, |fields| {
                    let mut tag = fields.clone();
                    for field in ["id", "x", "y", "z"] {
                        tag.remove(field);
                    }
                    Ok(tag)
                })
                .ok()
        } else {
            let id = varint(&mut input, 5)? as i32;
            end(input)?;
            if !allowed || session.slot.query_player(id, transaction) {
                return Ok(());
            }
            let mut found = ById(id, None);
            session
                .world
                .data_candidates(&Selector::all_entities(), self.pose.pos, &mut found);
            let Some(candidate) = found.1 else {
                return Ok(());
            };
            let Ok(tag) = session
                .world
                .access_data(candidate, |fields| Ok(fields.clone()))
            else {
                return Ok(());
            };
            Some(tag)
        };
        let packet = response(transaction, data.as_ref())?;
        session.conn.send(packet.id, &packet.payload)
    }

    pub(super) fn reply_tag_queries(&self, session: &Session<'_>) {
        let queries = session.slot.take_queries();
        if queries.is_empty() {
            return;
        }
        let Ok(mut fields) = self.data_snapshot(session) else {
            return;
        };
        // SelectedItem is synthetic and used only for command predicate matching.
        fields.remove("SelectedItem");
        for query in queries {
            if query.dimension == session.world.dimension() {
                if let Ok(packet) = response(query.transaction, Some(&fields)) {
                    query.reply(packet)
                }
            }
        }
    }
}
