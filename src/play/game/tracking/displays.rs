use super::*;
use crate::drops::wire;
use crate::play::world::Display;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    seen: BTreeMap<i32, Display>,
    // The metadata last delivered for each tracked display.
    sent: BTreeMap<i32, Option<Vec<u8>>>,
}

impl Tracker {
    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        strip_lore: bool,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.seen.clear();
            self.sent.clear();
            return Ok(());
        }
        let range = session.world.tracking.display;
        let distance = session.send_distance();
        let current: BTreeMap<_, _> = session
            .world
            .displays(session.tracking_view())
            .into_iter()
            .filter(|display| !hidden.contains(&display.uuid))
            .filter(|display| range.contains(player.pose.pos, display.pose.pos, distance))
            .map(|display| (display.id, display))
            .collect();
        for (&id, old) in &self.seen {
            if current
                .get(&id)
                .is_none_or(|display| display.uuid != old.uuid)
            {
                session
                    .conn
                    .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
                self.sent.remove(&id);
            }
        }
        for (&id, display) in &current {
            let data = display.packet(session.registry, strip_lore)?;
            if self
                .seen
                .get(&id)
                .is_some_and(|old| old.uuid == display.uuid)
            {
                let old = &self.seen[&id];
                if old.pose != display.pose {
                    session.conn.send(
                        wire::ENTITY_POSITION_SYNC,
                        &wire::position(id, display.pose),
                    )?;
                }
                // Live edits to a tracked display update its watchers in place.
                if self.sent.get(&id) != Some(&data) {
                    if let Some(data) = &data {
                        session.conn.send(wire::SET_ENTITY_DATA, data)?;
                    }
                    self.sent.insert(id, data);
                }
                continue;
            }
            let kind = session
                .registry
                .id("minecraft:entity_type", display.kind.id())
                .ok_or_else(|| invalid("missing display entity type"))?;
            session.conn.send(0, &[])?;
            session.conn.send(
                wire::ADD_ENTITY,
                &wire::spawn(id, display.uuid, display.pose, kind),
            )?;
            if let Some(data) = &data {
                session.conn.send(wire::SET_ENTITY_DATA, data)?;
            }
            session.conn.send(0, &[])?;
            self.sent.insert(id, data);
        }
        // Send links only after both endpoints have spawned for this viewer.
        for (&id, display) in &current {
            let riders: Vec<_> = display
                .passengers
                .iter()
                .copied()
                .filter(|id| current.contains_key(id))
                .collect();
            let old: Vec<_> = self
                .seen
                .get(&id)
                .into_iter()
                .flat_map(|d| d.passengers.iter().copied())
                .filter(|id| self.seen.contains_key(id))
                .collect();
            if riders != old
                || !riders.is_empty() && self.seen.get(&id).is_none_or(|d| d.uuid != display.uuid)
            {
                boats::passengers(session.conn, id, &riders)?;
            }
        }
        self.seen = current;
        Ok(())
    }
}
