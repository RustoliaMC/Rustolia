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
}

impl Tracker {
    pub(in crate::play::game) fn sync(
        &mut self,
        session: &mut Session<'_>,
        player: &Player,
    ) -> io::Result<()> {
        if player.confirmed.is_none() || !player.client_load.ready() {
            self.ready = false;
            return Ok(());
        }
        let view = session.tracking_view();
        let range = session.world.tracking.other;
        let distance = session.send_distance();
        let mut current = BTreeMap::new();
        for bullet in session.world.bullet_snapshot(view) {
            if view.visible(bullet.pose.chunk())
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
