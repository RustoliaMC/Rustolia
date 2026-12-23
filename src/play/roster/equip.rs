use super::*;
use crate::play::world::farming::Wear;

impl PlayerEntities {
    /// None means there was no eligible player. Never hold the roster over
    /// a listener call or wait on the connection from the region thread.
    pub(in crate::play) fn offer_equipment(
        &self,
        live: &TickWorld,
        request: &Wear,
        approve: impl FnOnce(i32) -> Option<Wear>,
    ) -> Option<bool> {
        if !(2..=5).contains(&request.ordinal) {
            return None;
        }
        let [x, _, z] = request.pos;
        let region = live.owner(ChunkPos::new(x >> 4, z >> 4))?;
        let peers = self.peers.upgrade()?;
        let (id, sender) = {
            let peers = peers.lock().unwrap();
            self.iter(&peers).find_map(|(&id, peer)| {
                let (pose, at) = peer.pose?;
                (at == region
                    && peer.mob_active
                    && !peer.quitting
                    && peer.kick.get().is_none()
                    && peer.mode != GameMode::Spectator
                    && peer.equipment[request.ordinal].is_none()
                    && request
                        .bounds
                        .intersects_entity(&peer.metadata.geometry().body(pose.pos)))
                .then(|| (id, peer.command_send.clone()))
            })?
        };
        let Some(approved) = approve(id) else {
            return Some(false);
        };
        // Full or retired mailbox leaves the inventory untouched.
        let _ = sender.try_send(mailbox::Request::Equip(Box::new(approved)));
        Some(true)
    }
}
