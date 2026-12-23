//! Shulker bullets steer on the owner. Their spawn data is the shooter's
//! entity ID, with no carried item or bullet-specific synced metadata.
use super::thrown::Flight;
use super::*;
use crate::drops::wire;
use std::collections::btree_map::Entry;

#[derive(Default)]
pub(in crate::play::game) struct Tracker {
    known: BTreeMap<i32, ([u8; 16], Flight<3>)>,
    ready: bool,
    colors: BTreeMap<i32, ([u8; 16], u8)>,
    was_dead: bool,
}

fn color_packet(id: i32, color: u8) -> Vec<u8> {
    let mut data = wire::header(id);
    data.extend([18, 0, color, 0xff]); // Shulker.DATA_COLOR_ID, BYTE
    data
}

impl Tracker {
    // This pass follows mob pairing. Respect the viewer's spawn budget and
    // visibility, and forget colors immediately when the pair is retired.
    fn sync_colors(&mut self, session: &mut Session<'_>, player: &Player) -> io::Result<()> {
        if !self.ready || (self.was_dead && !player.dead()) {
            self.colors.clear();
        }
        self.was_dead = player.dead();
        let ranges = session.world.tracking;
        let blocks = ranges
            .monster
            .horizontal
            .max(ranges.animal.horizontal)
            .min(i32::from(session.send_distance()) * 16);
        let groups = session
            .world
            .tracked_mobs(session.view.center, blocks, |p| session.sent_chunk(p));
        let mut current = BTreeMap::new();
        for mob in groups.iter().flat_map(|g| g.iter()) {
            if mob.kind != crate::mobs::Kind::Shulker || !session.slot.tracks_shulker(mob) {
                continue;
            }
            let color = mob.shulker_color();
            let previous = self
                .colors
                .get(&mob.id)
                .filter(|(uuid, _)| *uuid == mob.uuid);
            if color != previous.map_or(16, |&(_, color)| color) {
                session
                    .conn
                    .send(wire::SET_ENTITY_DATA, &color_packet(mob.id, color))?;
            }
            if color != 16 {
                current.insert(mob.id, (mob.uuid, color));
            }
        }
        self.colors = current;
        Ok(())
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
        self.sync_colors(session, player)?;
        let view = session.tracking_view();
        let range = session.world.tracking.other;
        let distance = session.send_distance();
        let mut current = BTreeMap::new();
        for bullet in session.world.bullet_snapshot(view) {
            if !hidden.contains(&bullet.uuid) && view.visible(bullet.pose.chunk())
                && range.contains(player.pose.pos, bullet.pose.pos, distance)
            {
                current.insert(bullet.id, bullet);
            }
        }
        for (id, _) in self.known.extract_if(.., |id, (uuid, _)| {
            !self.ready || current.get(id).is_none_or(|b| b.uuid != *uuid)
        }) {
            session
                .conn
                .send(wire::REMOVE_ENTITIES, &wire::remove(id))?;
        }
        self.ready = true;
        for (id, bullet) in current {
            let pose = bullet.pose;
            match self.known.entry(id) {
                Entry::Vacant(slot) => {
                    let kind = session
                        .registry
                        .id("minecraft:entity_type", "minecraft:shulker_bullet")
                        .ok_or_else(|| invalid("missing shulker bullet entity type"))?;
                    let spawn = wire::spawn_with_data(id, bullet.uuid, pose, kind, 0, bullet.owner);
                    session.conn.send(0, &[])?;
                    session.conn.send(wire::ADD_ENTITY, &spawn)?;
                    session.conn.send(0, &[])?;
                    session
                        .conn
                        .send(wire::ENTITY_POSITION_SYNC, &wire::position(id, pose))?;
                    slot.insert((
                        bullet.uuid,
                        Flight::new(pose, bullet.ticks, bullet.impulse_revision),
                    ));
                }
                Entry::Occupied(mut slot) => {
                    // Canvas explicitly exempts this randomly steered projectile
                    // from filterVelocityPacket. A steering change sets needsSync.
                    slot.get_mut().1.update(
                        id,
                        pose,
                        bullet.ticks,
                        bullet.impulse_revision,
                        false,
                        &mut |kind, data| session.conn.send(kind, data),
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[test]
fn shulker_color_protocol_777_round_trip() -> io::Result<()> {
    use crate::auxiliary::EntityPose;
    use crate::mobs::{Kind, Mob};
    use crate::nbt::Tag;
    let mob = Mob::new(
        1,
        Kind::Shulker,
        EntityPose {
            pos: [0.5, 64., 0.5],
            ..Default::default()
        },
        true,
    )?;
    assert_eq!(mob.shulker_color(), 16);
    let mut data = mob.save();
    for color in 0..=16 {
        data.insert("Color", Tag::Byte(color));
        let restored = Mob::load(2, &data)?.clone();
        assert_eq!(restored.save().get("Color"), data.get("Color"));
        assert_eq!(
            color_packet(2, restored.shulker_color()),
            [2, 18, 0, color as u8, 0xff]
        );
    }
    data.insert("Color", Tag::Byte(17));
    assert!(Mob::load(3, &data).is_err());
    Ok(())
}
