//! Paintings track the lower corner of the attachment block, while their
//! logical position is the center of the artwork. Variants are immutable.
use super::*;
use crate::drops::wire;
use crate::nbt::{Tag, write_network};
use crate::player_data::Item;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    visible: BTreeMap<i32, [u8; 16]>,
}

impl Tracker {
    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.visible.clear();
            return Ok(());
        }
        let mut current = BTreeMap::new();
        let range = session.world.tracking.other;
        let distance = session.send_distance();
        for p in session.world.paintings(session.tracking_view()) {
            let mut pose = p.pose;
            pose.pos = p.pos.map(f64::from);
            if hidden.contains(&p.uuid) || !range.contains(player.pose.pos, pose.pos, distance) {
                continue;
            }
            current.insert(p.id, p.uuid);
            if self.visible.get(&p.id) == Some(&p.uuid) {
                continue;
            }
            let kind = session
                .registry
                .id("minecraft:entity_type", Item::PAINTING)
                .ok_or_else(|| invalid("missing painting type"))?;
            let variant = session
                .registry
                .id(Item::PAINTING_TABLE, &p.variant)
                .ok_or_else(|| invalid("missing painting variant"))?;
            let conn = &mut *session.conn;
            conn.send(0, &[])?;
            conn.send(
                wire::ADD_ENTITY,
                &wire::spawn_with_data(
                    p.id,
                    p.uuid,
                    pose,
                    kind,
                    wire::angles(pose)[0],
                    i32::from(p.face),
                ),
            )?;
            let mut data = wire::header(p.id);
            let prefix = data.len();
            if let Some(name) = p.name {
                data.extend([2, 6, 1]);
                data.extend(
                    write_network(&Tag::String(name.into()))
                        .map_err(|_| invalid("invalid painting name"))?,
                );
            }
            if p.face != 3 {
                data.extend([8, 12, p.face]);
            }
            if variant != 0 {
                data.extend([9, 34]);
                put_varint(&mut data, variant as usize + 1);
            }
            if data.len() != prefix {
                data.push(0xff);
                conn.send(wire::SET_ENTITY_DATA, &data)?;
            }
            conn.send(0, &[])?;
        }
        for &id in self.visible.keys() {
            if !current.contains_key(&id) {
                session
                    .conn
                    .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
            }
        }
        self.visible = current;
        Ok(())
    }
}
