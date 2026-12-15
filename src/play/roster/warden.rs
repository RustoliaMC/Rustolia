//! The group update must be atomic with respect to other shriekers. Hold the
//! dimension roster while acquiring the trackers in entity id order. Player
//! ticks and saves take only their own tracker lock, never a callback.
use super::{Arc, GameMode, Mutex, PlayerEntities, Slot};
use crate::player_data::WardenTracker;

impl Slot {
    pub(in crate::play) fn attach_warden(&self, tracker: Arc<Mutex<WardenTracker>>) {
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.warden = Some(tracker);
        }
    }
}

impl PlayerEntities {
    /// Read a live tracker or edit it from the region owning this login.
    pub fn warden_warning(&self, id: i32, op: crate::player_data::WardenWarning) -> Option<i32> {
        if op.edits() && !self.owns_entity(id) {
            return None;
        }
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        let tracker = self.peer(&peers, id)?.warden.as_ref()?;
        let result = tracker.lock().ok()?.access(op);
        Some(result)
    }

    /// The shrieker owner already excluded Wardens in the 48-block box.
    pub(in crate::play) fn warn_warden(&self, pos: [i32; 3], trigger: i32) -> Option<i32> {
        let center = pos.map(|v| f64::from(v) + 0.5);
        let players = self.peers.upgrade()?;
        let peers = players.lock().unwrap();
        let mut found = false;
        let mut group = Vec::new();
        for (&id, peer) in self.iter(&peers) {
            if peer.quitting || peer.kick.get().is_some() {
                continue;
            }
            let Some(tracker) = &peer.warden else {
                continue;
            };
            // A delayed vibration may arrive after its source walked away.
            if id == trigger {
                found = true;
            } else {
                if !peer.mob_active || peer.mode == GameMode::Spectator {
                    continue;
                }
                let Some((pose, _)) = peer.pose else { continue };
                let distance = pose
                    .pos
                    .into_iter()
                    .zip(center)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f64>();
                if distance >= 16. * 16. {
                    continue;
                }
            }
            group.push(tracker.lock().unwrap());
        }
        if !found {
            return None;
        }
        WardenTracker::warn(&mut group)
    }
}
