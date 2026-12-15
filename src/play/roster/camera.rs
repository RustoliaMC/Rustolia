use super::*;
use crate::play::HitMob;
use crate::registry::CollisionBox;

impl PlayerEntities {
    pub fn spectator_target(&self, id: i32) -> Option<(i32, Option<HitMob>)> {
        let players = self.peers.upgrade()?;
        let peers = players.lock().ok()?;
        let peer = self.peer(&peers, id)?;
        if peer.quitting || peer.mode != GameMode::Spectator {
            return None;
        }
        let target = peer.camera.as_deref()?;
        if target.1.is_none() {
            let current = peers.get(&target.0)?;
            if current.quitting || !peer.visibility.sees(target.0, &current.visibility) {
                return None;
            }
        }
        Some(target.clone())
    }

    /// Only enqueue on this login. Recheck mode and target visibility when
    /// the connection handles the request, after the owning callback returns.
    pub fn set_spectator_target(&self, id: i32, target: Option<i32>) -> bool {
        let target = target.filter(|other| *other != id);
        let sender = self.peers.upgrade().and_then(|players| {
            let peers = players.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            if peer.mode != GameMode::Spectator
                || peer.pose.is_none()
                || peer.quitting
                || peer.kick.get().is_some()
            {
                return None;
            }
            if let Some(other) = target
                && let Some(next) = peers.get(&other)
                && (next.quitting || !peer.visibility.sees(other, &next.visibility))
            {
                return None;
            }
            Some(peer.command_send.clone())
        });
        sender.is_some_and(|s| s.try_send(mailbox::Request::Camera(target)).is_ok())
    }
}

impl Slot {
    pub(in crate::play) fn set_camera(&self, camera: Option<(i32, Option<HitMob>)>) {
        let mut peers = self.roster.peers.lock().unwrap();
        if let Some(this) = peers.get_mut(&self.id)
            && this.camera.as_deref() != camera.as_ref()
        {
            this.camera = camera.map(Arc::new);
        }
    }

    /// A moving target must be read at its last confirmed owner pose, not
    /// from a staged teleport. Avoid leaking hidden players to spectators.
    pub(in crate::play) fn camera_player(
        &self,
        id: i32,
        uuid: Option<[u8; 16]>,
    ) -> Option<([u8; 16], BuiltinDimension, Pose, CollisionBox)> {
        if id == self.id || !self.roster.entities().can_see(self.id, id) {
            return None;
        }
        let peers = self.roster.peers.lock().unwrap();
        let peer = peers.get(&id)?;
        if peer.quitting
            || peer.metadata.dead
            || peer.camera.is_some()
            || uuid.is_some_and(|expected| peer.profile.id != expected)
        {
            return None;
        }
        let pose = peer.pose?.0;
        Some((
            peer.profile.id,
            peer.dimension,
            pose,
            peer.metadata.geometry().body(pose.pos),
        ))
    }
}
