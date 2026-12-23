//! Fishing bobbers use their owner as spawn data and update every five ticks.
use super::thrown::Flight;
use super::*;
use crate::drops::wire;
use std::collections::btree_map::Entry;
use std::sync::atomic::{AtomicI32, Ordering};

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    known: BTreeMap<i32, Tracked>,
}

struct Tracked {
    flight: Flight<5>,
    biting: bool,
    hooked: i32,
    pulled: Arc<AtomicI32>,
}

impl Tracked {
    fn metadata(
        &mut self,
        conn: &mut Socket,
        id: i32,
        hooked: i32,
        biting: bool,
    ) -> io::Result<()> {
        if self.hooked == hooked && self.biting == biting {
            return Ok(());
        }
        let mut data = wire::header(id);
        if self.hooked != hooked {
            self.hooked = hooked;
            data.extend([8, 1]); // DATA_HOOKED_ENTITY, INT
            put_varint(&mut data, if hooked > 0 { hooked as usize + 1 } else { 0 });
        }
        if self.biting != biting {
            self.biting = biting;
            data.extend([9, 8, u8::from(biting)]);
        }
        data.push(0xff);
        conn.send(wire::SET_ENTITY_DATA, &data)
    }

    fn release(&mut self, conn: &mut Socket, id: i32) -> io::Result<()> {
        let target = self.pulled.load(Ordering::Acquire);
        if target > 0 {
            self.metadata(conn, id, target, false)?;
            let mut body = id.to_be_bytes().to_vec();
            body.push(31); // FISHING_ROD_REEL_IN
            conn.send(crate::armor::ENTITY_EVENT, &body)?;
        }
        conn.send(wire::REMOVE_ENTITIES, &wire::remove(id))
    }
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
            self.known.clear();
            return Ok(());
        }
        let range = session.world.tracking.other;
        let distance = session.send_distance();
        let current = session
            .world
            .bobbers(session.tracking_view())
            .into_iter()
            .filter(|bobber| !hidden.contains(&bobber.uuid))
            .filter_map(|bobber| {
                (range.contains(player.pose.pos, bobber.pose.pos, distance)
                    && (bobber.owner == session.slot.id || peers.shown(bobber.owner)))
                .then_some((bobber.id, bobber))
            })
            .collect::<BTreeMap<_, _>>();
        for (id, mut tracked) in self.known.extract_if(.., |id, _| !current.contains_key(id)) {
            tracked.release(session.conn, id)?;
        }
        for (id, bobber) in current {
            let pose = bobber.pose;
            match self.known.entry(id) {
                Entry::Vacant(slot) => {
                    let kind = session
                        .registry
                        .id("minecraft:entity_type", "minecraft:fishing_bobber")
                        .ok_or_else(|| invalid("missing fishing bobber entity type"))?;
                    let spawn = wire::spawn_with_data(id, bobber.uuid, pose, kind, 0, bobber.owner);
                    session.conn.send(0, &[])?;
                    session.conn.send(wire::ADD_ENTITY, &spawn)?;
                    let mut tracked = Tracked {
                        flight: Flight::new(pose, bobber.ticks, bobber.impulse_revision),
                        biting: false,
                        hooked: 0,
                        pulled: bobber.pulled,
                    };
                    tracked.metadata(session.conn, id, bobber.hooked, bobber.biting)?;
                    session.conn.send(0, &[])?;
                    session
                        .conn
                        .send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
                    slot.insert(tracked);
                }
                Entry::Occupied(mut slot) => {
                    let tracked = slot.get_mut();
                    tracked.flight.update(
                        id,
                        pose,
                        bobber.ticks,
                        bobber.impulse_revision,
                        session.filter_velocity_packet,
                        &mut |kind, data| session.conn.send(kind, data),
                    )?;
                    tracked.metadata(session.conn, id, bobber.hooked, bobber.biting)?;
                }
            }
        }
        Ok(())
    }
}
