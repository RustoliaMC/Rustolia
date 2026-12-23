//! EyeOfEnder uses the ordinary four-tick entity tracker. Unlike a thrown
//! item it carries no shooter and its death particles are a level event.
use super::*;

impl Tracker {
    pub(super) fn sync_eyes(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
    ) -> io::Result<()> {
        let view = session.tracking_view();
        let mut visible = BTreeMap::new();
        let hidden = session.slot.visibility.hidden_mobs();
        for eye in session.world.eye_snapshot(view) {
            if hidden.contains(&eye.uuid) {
                continue;
            }
            if self
                .range
                .contains(player.pose.pos, eye.pose.pos, view.radius as u8)
            {
                visible.insert(eye.id, eye);
            }
        }
        for (id, _) in self.eyes.extract_if(.., |id, (uuid, _)| {
            !self.ready || visible.get(id).is_none_or(|eye| eye.uuid != *uuid)
        }) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        for (id, eye) in visible {
            match self.eyes.entry(id) {
                Entry::Vacant(slot) => {
                    let kind = session
                        .registry
                        .id("minecraft:entity_type", "minecraft:eye_of_ender")
                        .ok_or_else(|| invalid("missing eye of ender entity type"))?;
                    let spawn = wire::spawn_with_data(id, eye.uuid, eye.pose, kind, 0, 0);
                    let mut data = wire::header(id);
                    data.extend([8, 7]); // EyeOfEnder.DATA_ITEM_STACK
                    crate::menu::write_stack_filtered(
                        &mut data,
                        session.registry,
                        Some(&eye.item),
                        self.strip_lore,
                    )?;
                    data.push(0xff);
                    session.conn.send(0, &[])?;
                    session.conn.send(wire::ADD_ENTITY, &spawn)?;
                    session.conn.send(wire::SET_ENTITY_DATA, &data)?;
                    session.conn.send(0, &[])?;
                    session
                        .conn
                        .send(wire::ENTITY_POSITION_SYNC, &wire::position(id, eye.pose))?;
                    slot.insert((eye.uuid, Flight::new(eye.pose, eye.ticks, 0)));
                }
                Entry::Occupied(mut slot) => {
                    // ServerEntity exempts eyes from Canvas velocity filtering.
                    slot.get_mut().1.update(
                        id,
                        eye.pose,
                        eye.ticks,
                        0,
                        false,
                        &mut |kind, data| session.conn.send(kind, data),
                    )?;
                }
            }
        }
        Ok(())
    }
}
