//! EntityTypes.TNT normally tracks at 10 ticks, but PrimedTnt dirties
//! DATA_FUSE_ID on every active tick, including time spent on the ground.
use super::thrown::Flight;
use super::*;
use crate::drops::wire;
use std::collections::btree_map::Entry;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    known: BTreeMap<i32, ([u8; 16], i32, Flight<10>)>,
    ready: bool,
}

impl Tracker {
    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        settings: &PlaySettings,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.ready = false;
            return Ok(());
        }
        let range = settings
            .tracking
            .scaled(settings.entity_broadcast_range_percentage)
            .other;
        let view = session.tracking_view();
        let snapshot: BTreeMap<_, _> = session
            .world
            .tnt_snapshot(view)
            .into_iter()
            .filter(|(t, ..)| !hidden.contains(&t.uuid))
            .filter(|(t, ..)| range.contains(player.pose.pos, t.pose.pos, view.radius as u8))
            .map(|row| (row.0.id, row))
            .collect();
        for (id, _) in self.known.extract_if(.., |id, (uuid, _, _)| {
            !self.ready || snapshot.get(id).is_none_or(|(t, ..)| t.uuid != *uuid)
        }) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        self.ready = true;
        for (id, (t, age, precise, block)) in snapshot {
            let mut send = |kind, bytes: &[u8]| session.conn.send(kind, bytes);
            let initial = match self.known.entry(id) {
                Entry::Vacant(slot) => {
                    let kind = session
                        .registry
                        .id("minecraft:entity_type", "minecraft:tnt")
                        .ok_or_else(|| invalid("missing TNT entity type"))?;
                    send(0, &[])?;
                    send(
                        wire::ADD_ENTITY,
                        &wire::spawn_with_data(id, t.uuid, t.pose, kind, 0, 0),
                    )?;
                    slot.insert((t.uuid, t.fuse, Flight::new(t.pose, age, age as u32)));
                    true
                }
                Entry::Occupied(mut slot) => {
                    let (_, last, motion) = slot.get_mut();
                    if *last == t.fuse {
                        continue;
                    }
                    if precise {
                        // PrimedTnt requests an absolute position on collision.
                        // The packet carries its corrected velocity as well.
                        send(wire::ENTITY_POSITION_SYNC, &wire::position(id, t.pose))?;
                        *motion = Flight::new(t.pose, age, age as u32);
                    } else {
                        motion.update(
                            id,
                            t.pose,
                            age,
                            age as u32,
                            settings.filter_velocity_packet,
                            &mut send,
                        )?;
                    }
                    *last = t.fuse;
                    false
                }
            };
            if !initial || t.fuse != 80 || block.is_some() {
                let mut data = wire::header(id);
                data.extend([8, 1]); // DATA_FUSE_ID, INT
                put_varint(&mut data, t.fuse as usize);
                if initial && let Some(state) = block {
                    data.extend([9, 14]);
                    put_varint(&mut data, state as usize);
                }
                data.push(0xff);
                send(wire::SET_ENTITY_DATA, &data)?;
            }
            if initial {
                send(0, &[])?;
                send(wire::ENTITY_POSITION_SYNC, &wire::position(id, t.pose))?;
            }
        }
        Ok(())
    }
}
