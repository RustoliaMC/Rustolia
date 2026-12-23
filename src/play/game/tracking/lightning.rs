//! LightningBolt is stationary and has no synced data. Pairing the entity
//! lets each client render the flash and play both local weather sounds.
use super::*;
use crate::drops::wire;
use std::collections::BTreeSet;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    known: BTreeSet<i32>,
}

impl Tracker {
    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.known.clear();
            return Ok(());
        }
        let range = session.world.tracking.other;
        let distance = session.send_distance();
        let mut current = BTreeSet::new();
        for (id, uuid, pose) in session.world.lightning_snapshot(session.tracking_view()) {
            if hidden.contains(&uuid) || !range.contains(player.pose.pos, pose.pos, distance) {
                continue;
            }
            current.insert(id);
            if !self.known.contains(&id) {
                let kind = session
                    .registry
                    .id("minecraft:entity_type", "minecraft:lightning_bolt")
                    .ok_or_else(|| invalid("missing lightning bolt entity"))?;
                session.conn.send(0, &[])?;
                session
                    .conn
                    .send(wire::ADD_ENTITY, &wire::spawn(id, uuid, pose, kind))?;
                session.conn.send(0, &[])?;
            }
        }
        for &id in self.known.difference(&current) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        self.known = current;
        Ok(())
    }
}
