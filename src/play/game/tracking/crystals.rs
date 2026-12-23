//! EndCrystal has stationary spawn coordinates. Its default synced fields
//! are an absent beam and a visible base. Only placed crystals hide the base.
use super::*;
use crate::drops::wire;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    known: BTreeMap<i32, ([u8; 16], Option<[i32; 3]>, bool)>,
}

fn write_beam(data: &mut Vec<u8>, beam: Option<[i32; 3]>) {
    data.extend([8, 11, u8::from(beam.is_some())]); // DATA_BEAM_TARGET, OPTIONAL_BLOCK_POS
    if let Some(target) = beam {
        data.extend(crate::protocol::pack_position(target).to_be_bytes());
    }
}

impl Tracker {
    pub(in crate::play::game) fn shown(&self, id: i32) -> bool {
        self.known.contains_key(&id)
    }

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
        let view = session.tracking_view();
        let range = session.world.tracking.other;
        let distance = session.send_distance();
        let mut current = BTreeMap::new();
        for crystal in session.world.crystals() {
            let pose = crystal.pose;
            if !hidden.contains(&crystal.uuid)
                && view.visible(pose.chunk())
                && range.contains(player.pose.pos, pose.pos, distance)
            {
                current.insert(crystal.id, crystal);
            }
        }
        for (id, _) in self.known.extract_if(.., |id, (uuid, ..)| {
            current.get(id).is_none_or(|c| c.uuid != *uuid)
        }) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        for (id, crystal) in current {
            if let Some((_, beam, base)) = self.known.get_mut(&id) {
                if *beam != crystal.beam || *base != crystal.showing_base {
                    let mut data = wire::header(id);
                    write_beam(&mut data, crystal.beam);
                    if *base != crystal.showing_base {
                        data.extend([9, 8, crystal.showing_base.into()]);
                        *base = crystal.showing_base;
                    }
                    data.push(0xff);
                    session.conn.send(wire::SET_ENTITY_DATA, &data)?;
                    *beam = crystal.beam;
                }
                continue;
            }
            let kind = session
                .registry
                .id("minecraft:entity_type", "minecraft:end_crystal")
                .ok_or_else(|| invalid("missing End crystal entity type"))?;
            session.conn.send(0, &[])?;
            session.conn.send(
                wire::ADD_ENTITY,
                &wire::spawn(id, crystal.uuid, crystal.pose, kind),
            )?;
            if crystal.beam.is_some() || !crystal.showing_base {
                let mut data = wire::header(id);
                if crystal.beam.is_some() {
                    write_beam(&mut data, crystal.beam);
                }
                if !crystal.showing_base {
                    data.extend([9, 8, 0]);
                }
                data.push(0xff); // DATA_SHOW_BOTTOM, BOOLEAN, false
                session.conn.send(wire::SET_ENTITY_DATA, &data)?;
            }
            session.conn.send(0, &[])?;
            self.known
                .insert(id, (crystal.uuid, crystal.beam, crystal.showing_base));
        }
        Ok(())
    }
}
