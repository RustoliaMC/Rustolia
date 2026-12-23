//! ItemFrame's spawn packet carries the anchor block and facing. Send
//! the stack and rotation independently when a player changes the frame.
use super::*;
use crate::drops::wire;
use crate::nbt::{Tag, write_network};
use crate::play::world::Frame;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    seen: BTreeMap<i32, Frame>,
}

impl Tracker {
    pub(in crate::play::game) fn maps(&self) -> impl Iterator<Item = &Frame> + '_ {
        self.seen.values()
    }

    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
        strip_lore: bool,
    ) -> io::Result<()> {
        let hidden = session.slot.visibility.hidden_mobs();
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.seen.clear();
            return Ok(());
        }
        let range = session.world.tracking.misc;
        let distance = session.send_distance();
        let mut current = BTreeMap::new();
        for f in session.world.item_frames(session.tracking_view()) {
            if !hidden.contains(&f.uuid) && range.contains(player.pose.pos, f.pose().pos, distance) {
                current.insert(f.id, f);
            }
        }
        for (id, old) in &self.seen {
            if current.get(id).is_none_or(|frame| frame.uuid != old.uuid) {
                session
                    .conn
                    .send(wire::REMOVE_ENTITIES, &wire::remove(*id))?;
            }
        }
        for (&id, frame) in &current {
            let previous = self.seen.get(&id).filter(|old| old.uuid == frame.uuid);
            if previous
                .is_some_and(|old| frame.matches(old) && frame.invisible() == old.invisible())
            {
                continue;
            }
            if previous.is_none() {
                let kind = session
                    .registry
                    .id("minecraft:entity_type", frame.kind())
                    .ok_or_else(|| invalid("missing item frame type"))?;
                let mut pose = frame.pose();
                pose.pos = frame.pos.map(f64::from);
                session.conn.send(0, &[])?;
                session.conn.send(
                    wire::ADD_ENTITY,
                    &wire::spawn_with_data(
                        id,
                        frame.uuid,
                        pose,
                        kind,
                        wire::angles(pose)[0],
                        i32::from(frame.face),
                    ),
                )?;
            }
            let mut data = wire::header(id);
            let prefix = data.len();
            if previous.is_some_and(Frame::invisible) != frame.invisible() {
                data.extend([0, 0, u8::from(frame.invisible()) << 5]);
            }
            if previous.is_none() {
                if let Some(name) = &frame.name {
                    data.extend([2, 6, 1]);
                    data.extend(
                        write_network(&Tag::String(name.as_str().into()))
                            .map_err(|_| invalid("invalid item frame name"))?,
                    );
                }
                // HangingEntity.DATA_DIRECTION precedes both ItemFrame
                // fields. The default direction is south.
                if frame.face != 3 {
                    data.extend([8, 12, frame.face]);
                }
            }
            if previous.and_then(|old| old.item.as_ref()) != frame.item.as_ref() {
                data.extend([9, 7]);
                crate::menu::write_stack_filtered(
                    &mut data,
                    session.registry,
                    frame.item.as_ref(),
                    strip_lore,
                )?;
            }
            if previous.map_or(0, |old| old.rotation) != frame.rotation {
                data.extend([10, 1, frame.rotation]);
            }
            if data.len() != prefix {
                data.push(0xff);
                session.conn.send(wire::SET_ENTITY_DATA, &data)?;
            }
            if previous.is_none() {
                session.conn.send(0, &[])?;
            }
        }
        self.seen = current;
        Ok(())
    }
}
