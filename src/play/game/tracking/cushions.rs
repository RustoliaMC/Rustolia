//! Cushions are motionless. Pair after nearby players and retain each
//! viewer's last passenger ID separately from the weak owner-side seat.
use super::*;
use crate::drops::wire;
use crate::nbt::{Tag, write_network};
use crate::play::world::Cushion;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    seen: BTreeMap<i32, ([u8; 16], Option<i32>)>,
}

impl Tracker {
    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        peers: &super::Tracker,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.seen.clear();
            return Ok(());
        }
        let mut visible = BTreeMap::new();
        for c in session.world.cushions(session.tracking_view()) {
            let occupant = c.passenger();
            let mut range = session.world.tracking.other;
            if occupant.is_some() {
                range.horizontal = range
                    .horizontal
                    .max(session.world.tracking.player.horizontal);
            }
            if hidden.contains(&c.uuid)
                || !range.contains(player.pose.pos, c.pose.pos, session.send_distance())
            {
                continue;
            }
            let shown = occupant.filter(|&id| id == session.slot.id || peers.shown(id));
            visible.insert(c.id, (c, shown));
        }
        let conn = &mut *session.conn;
        for (&id, (uuid, _)) in &self.seen {
            if visible.get(&id).is_none_or(|(c, _)| c.uuid != *uuid) {
                conn.send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
            }
        }
        let mut next = BTreeMap::new();
        for (id, (c, occupant)) in visible {
            let previous = self.seen.get(&id).filter(|(uuid, _)| *uuid == c.uuid);
            if previous.is_none() {
                let kind = session
                    .registry
                    .id("minecraft:entity_type", Cushion::KIND)
                    .ok_or_else(|| invalid("missing cushion type"))?;
                conn.send(0, &[])?;
                conn.send(wire::ADD_ENTITY, &wire::spawn(id, c.uuid, c.pose, kind))?;
                let mut data = wire::header(id);
                let prefix = data.len();
                if let Some(name) = c.stack.custom_name() {
                    data.extend([2, 6, 1]);
                    data.extend(
                        write_network(&Tag::String(name.into()))
                            .map_err(|_| invalid("invalid cushion name"))?,
                    );
                }
                // EntityDataSerializers.DYE_COLOR uses a VarInt. White is
                // the client default and omitted by getNonDefaultValues.
                if let Some(color @ 1..=15) = Cushion::color(&c.stack.id) {
                    data.extend([8, 43, color]);
                }
                if data.len() != prefix {
                    data.push(0xff);
                    conn.send(wire::SET_ENTITY_DATA, &data)?;
                }
            }
            if previous.and_then(|p| p.1) != occupant {
                boats::passengers(conn, id, occupant.as_slice())?;
            }
            if previous.is_none() {
                conn.send(0, &[])?;
            }
            next.insert(id, (c.uuid, occupant));
        }
        self.seen = next;
        Ok(())
    }
}
