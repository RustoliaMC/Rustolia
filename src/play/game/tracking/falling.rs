//! FallingBlockEntity uses the state ID in its spawn packet and a non-default
//! DATA_START_POS metadata entry. The client applies gravity between updates.
use super::thrown::Flight;
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::drops::wire;
use crate::play::world::Falling;
use std::collections::btree_map::Entry;

pub(in crate::play::game) struct Tracker {
    known: BTreeMap<i32, Seen>,
    ready: bool,
    range: crate::config::TrackingRange,
    filter_velocity: bool,
}

struct Seen {
    uuid: [u8; 16],
    flight: Flight<20>,
    tick: i32,
    landing: std::sync::Arc<std::sync::OnceLock<([i32; 3], u32)>>,
}

impl Tracker {
    pub(in crate::play::game) fn new(
        filter_velocity: bool,
        range: crate::config::TrackingRange,
    ) -> Self {
        Self {
            known: BTreeMap::new(),
            ready: false,
            range,
            filter_velocity,
        }
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.ready = false;
            return Ok(());
        }
        let view = session.stream.tracking(
            session.view.anchor(),
            session.send_distance(),
            &session.revisions,
        );
        let falls = session.world.falling_snapshot(view);
        let mut send = |kind, data: &[u8]| session.conn.send(kind, data);
        let snapshot: BTreeMap<_, _> = falls
            .iter()
            .filter(|fall| !hidden.contains(&fall.uuid))
            .filter(|fall| {
                view.visible(fall.pose.chunk())
                    && self
                        .range
                        .contains(player.pose.pos, fall.pose.pos, view.radius as u8)
            })
            .map(|fall| (fall.id, fall))
            .collect();
        for (id, seen) in self.known.extract_if(.., |id, seen| {
            !self.ready || snapshot.get(id).is_none_or(|fall| fall.uuid != seen.uuid)
        }) {
            if self.ready
                && let Some(&(pos @ [x, _, z], state)) = seen.landing.get()
                && view.visible(crate::region::ChunkPos::new(x >> 4, z >> 4))
                && session
                    .view
                    .block(pos)
                    .and_then(|b| session.registry.block_id(&b))
                    == Some(state)
            {
                // FallingBlockEntity sends a direct update and the matching
                // transient block before removing the entity. Avoid replaying
                // stale block data if another transition overtook this frame.
                let mut data = crate::protocol::pack_position(pos).to_be_bytes().to_vec();
                put_varint(&mut data, state as usize);
                send(8, &data)?;
                send(37, &data)?;
            }
            send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        self.ready = true;
        for (id, fall) in snapshot {
            match self.known.entry(id) {
                Entry::Vacant(slot) => {
                    pair(session.registry, fall, &mut send)?;
                    slot.insert(Seen {
                        uuid: fall.uuid,
                        flight: Flight::new(fall.pose, fall.ticks, 0),
                        tick: fall.ticks,
                        landing: fall.landing.clone(),
                    });
                }
                Entry::Occupied(mut slot) => {
                    let seen = slot.get_mut();
                    if seen.tick == fall.ticks {
                        continue;
                    }
                    seen.tick = fall.ticks;
                    if fall.precise {
                        send(wire::ENTITY_POSITION_SYNC, &wire::position(id, fall.pose))?;
                        seen.flight = Flight::new(fall.pose, fall.ticks, 0);
                        continue;
                    }
                    seen.flight.update(
                        id,
                        fall.pose,
                        fall.ticks,
                        0,
                        self.filter_velocity,
                        &mut send,
                    )?;
                }
            }
        }
        Ok(())
    }
}

fn pair(
    registry: &RegistrySnapshot,
    fall: &Falling,
    send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let kind = registry
        .id("minecraft:entity_type", "minecraft:falling_block")
        .ok_or_else(|| invalid("missing falling block entity type"))?;
    let state = registry
        .block_id(&fall.state)
        .ok_or_else(|| invalid("unknown falling block state"))?;
    let spawn = wire::spawn_with_data(fall.id, fall.uuid, fall.pose, kind, 0, state as i32);
    send(0, &[])?;
    send(wire::ADD_ENTITY, &spawn)?;
    if fall.start != [0; 3] {
        let mut data = wire::header(fall.id);
        data.extend([8, 10]); // DATA_START_POS, BLOCK_POS
        data.extend(crate::protocol::pack_position(fall.start).to_be_bytes());
        data.push(0xff);
        send(wire::SET_ENTITY_DATA, &data)?;
    }
    send(0, &[])?;
    send(
        wire::ENTITY_POSITION_SYNC,
        &wire::position(fall.id, fall.pose),
    )
}

#[test]
fn falling_blocks_refresh_motion_at_twenty_tick_intervals_and_force_position_at_sixty()
-> io::Result<()> {
    let mut pose = crate::auxiliary::EntityPose::default();
    let mut flight = Flight::<20>::new(pose, 0, 0);
    let mut packets = Vec::new();
    for tick in [10, 19, 20, 40, 60] {
        pose.pos[1] = if tick < 40 { -3.0 } else { -16.0 };
        pose.motion[1] = -0.6;
        flight.update(2, pose, tick, 0, false, &mut |kind, _: &[u8]| {
            packets.push((tick, kind));
            Ok(())
        })?;
    }
    assert_eq!(
        packets,
        [
            (20, wire::SET_ENTITY_MOTION),
            (20, 54),
            (40, wire::ENTITY_POSITION_SYNC),
            (60, 54)
        ]
    );
    Ok(())
}
