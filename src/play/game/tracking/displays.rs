use super::*;
use crate::drops::wire;
use crate::play::world::Display;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    seen: BTreeMap<i32, Display>,
}

impl Tracker {
    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        strip_lore: bool,
    ) -> io::Result<()> {
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.seen.clear();
            return Ok(());
        }
        let range = session.world.tracking.display;
        let distance = session.send_distance();
        let current: BTreeMap<_, _> = session
            .world
            .displays(session.tracking_view())
            .into_iter()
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
            }
        }
        for (&id, display) in &current {
            if self
                .seen
                .get(&id)
                .is_some_and(|old| old.uuid == display.uuid)
            {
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
            if let Some(data) = display.packet(session.registry, strip_lore)? {
                session.conn.send(wire::SET_ENTITY_DATA, &data)?;
            }
            session.conn.send(0, &[])?;
        }
        self.seen = current;
        Ok(())
    }
}
