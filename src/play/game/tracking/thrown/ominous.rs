//! OminousItemSpawner is stationary. The client draws its own particles
//! while tracking DATA_ITEM. The release is a separate level event.
use super::*;

impl Tracker {
    pub(super) fn sync_ominous(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
    ) -> io::Result<()> {
        let view = session.tracking_view();
        let mut visible = BTreeMap::new();
        let hidden = session.slot.visibility.hidden_mobs();
        for s in session.world.ominous_snapshot(view) {
            if hidden.contains(&s.uuid) {
                continue;
            }
            if !self
                .range
                .contains(player.pose.pos, s.pose.pos, view.radius as u8)
            {
                continue;
            }
            visible.insert(s.id, s);
        }
        for (id, _) in self.ominous.extract_if(.., |id, uuid| {
            !self.ready || visible.get(id).is_none_or(|s| s.uuid != *uuid)
        }) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        for (id, s) in visible {
            if let Entry::Vacant(slot) = self.ominous.entry(id) {
                let kind = session
                    .registry
                    .id("minecraft:entity_type", "minecraft:ominous_item_spawner")
                    .ok_or_else(|| invalid("missing ominous item spawner type"))?;
                let spawn = wire::spawn(id, s.uuid, s.pose, kind);
                let mut data = wire::header(id);
                data.extend([8, 7]);
                crate::menu::write_stack_filtered(
                    &mut data,
                    session.registry,
                    Some(&s.item),
                    self.strip_lore,
                )?;
                data.push(0xff);
                session.conn.send(0, &[])?;
                session.conn.send(wire::ADD_ENTITY, &spawn)?;
                session.conn.send(wire::SET_ENTITY_DATA, &data)?;
                session.conn.send(0, &[])?;
                slot.insert(s.uuid);
            }
        }
        Ok(())
    }
}
