//! The attack animation, sound and particles all start on entity event 4.
use super::*;

impl Tracker {
    pub(super) fn sync_fangs(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
    ) -> io::Result<()> {
        let view = session.tracking_view();
        let mut visible = BTreeMap::new();
        let hidden = session.slot.visibility.hidden_mobs();
        for fang in session.world.fang_snapshot(view) {
            if hidden.contains(&fang.uuid) {
                continue;
            }
            if self
                .range
                .contains(player.pose.pos, fang.pose.pos, view.radius as u8)
            {
                visible.insert(fang.id, fang);
            }
        }
        for (id, _) in self.fangs.extract_if(.., |id, (uuid, _)| {
            !self.ready || visible.get(id).is_none_or(|f| f.uuid != *uuid)
        }) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        for (id, fang) in visible {
            let ticks = fang.attack_ticks();
            let (_, sent) = match self.fangs.entry(id) {
                Entry::Vacant(slot) => {
                    let kind = session
                        .registry
                        .id("minecraft:entity_type", "minecraft:evoker_fangs")
                        .ok_or_else(|| invalid("missing evoker fangs type"))?;
                    let spawn = wire::spawn(id, fang.uuid, fang.pose, kind);
                    session.conn.send(0, &[])?;
                    session.conn.send(wire::ADD_ENTITY, &spawn)?;
                    session.conn.send(0, &[])?;
                    // A viewer arriving after START_ATTACKING cannot replay it.
                    slot.insert((fang.uuid, ticks > 1))
                }
                Entry::Occupied(slot) => slot.into_mut(),
            };
            if !*sent && ticks > 0 {
                let mut event = id.to_be_bytes().to_vec();
                event.push(4);
                session.conn.send(crate::armor::ENTITY_EVENT, &event)?;
                *sent = true;
            }
        }
        Ok(())
    }
}
