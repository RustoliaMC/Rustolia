//! Each conduit refresh is addressed to the current world inbox. Resolve
//! water, bubble columns and rain on the receiving player's own view.
use super::*;
use std::sync::atomic::Ordering;

impl PlayerEntities {
    pub(in crate::play) fn conduit_power(&self, point: [i32; 3], range: i32) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            if !peer.mob_active
                || peer.mode == GameMode::Spectator
                || peer.quitting
                || peer.kick.get().is_some()
            {
                continue;
            }
            let Some((pose, _)) = peer.pose else { continue };
            let distance = (0..3)
                .map(|i| (pose.pos[i].floor() - f64::from(point[i])).powi(2))
                .sum::<f64>();
            if distance < f64::from(range * range) {
                peer.effects.1.conduit.store(true, Ordering::Release);
            }
        }
    }
}

impl Receiver {
    pub(in crate::play) fn take_conduit_power(&self) -> bool {
        self.0.borrow().1.conduit.swap(false, Ordering::AcqRel)
    }
}
