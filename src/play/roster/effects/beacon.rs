//! Keep the two aura passes in order and never call a plugin under the roster lock.
use super::*;
use crate::chunk::Beacon;
use crate::effects::{Details, Kind};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct Powers {
    pub(super) pending: AtomicBool,
    queue: Mutex<Vec<(Kind, Details)>>,
}

impl PlayerEntities {
    pub(in crate::play) fn beacon_power(
        &self,
        pos: [i32; 3],
        beacon: Beacon,
        height: i32,
        live: &TickWorld,
        mut approve: impl FnMut(i32, bool, Kind, Details) -> Option<(Kind, Details)>,
    ) {
        let Some(primary) = beacon.primary else {
            return;
        };
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let range = if beacon.range < 0. {
            f64::from(beacon.levels * 10 + 10)
        } else {
            beacon.range
        };
        let mut targets = Vec::new();
        for (&id, peer) in self.iter(&peers.lock().unwrap()) {
            if !peer.mob_active
                || peer.mode == GameMode::Spectator
                || peer.quitting
                || peer.kick.get().is_some()
            {
                continue;
            }
            let Some((pose, _)) = peer.pose else { continue };
            let body = peer.metadata.geometry().body(pose.pos);
            if (0..3).all(|axis| {
                let start = f64::from(pos[axis]);
                let up = if axis == 1 { f64::from(height) } else { 0. };
                body.max[axis] > start - range && body.min[axis] < start + range + 1. + up
            }) {
                targets.push((id, peer.entity.clone(), peer.effects.clone()));
            }
        }
        let secondary = beacon
            .secondary
            .filter(|&kind| beacon.levels == 4 && kind != primary);
        for (primary_pass, kind) in [(true, Some(primary)), (false, secondary)] {
            let Some(kind) = kind else { continue };
            let details = Details {
                amplifier: u8::from(
                    primary_pass && beacon.levels == 4 && beacon.secondary == Some(primary),
                ),
                duration: (9 + beacon.levels * 2) * 20,
                ambient: true,
                visible: true,
                icon: true,
            };
            for (id, entity, inbox) in &targets {
                if entity.is_retired() || !entity.attached_chunk().is_some_and(|key| live.owns(key))
                {
                    continue;
                }
                if let Some(effect) = approve(*id, primary_pass, kind, details) {
                    let mut queue = inbox.1.beacons.queue.lock().unwrap();
                    if queue.len() < CAPACITY {
                        queue.push(effect);
                        inbox.1.beacons.pending.store(true, Ordering::Release);
                    }
                }
            }
        }
    }
}

impl Receiver {
    pub(in crate::play) fn take_beacon_power(&self) -> Vec<(Kind, Details)> {
        let inbox = self.0.borrow();
        let powers = &inbox.1.beacons;
        if !powers.pending.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut queue = powers.queue.lock().unwrap();
        powers.pending.store(false, Ordering::Release);
        std::mem::take(&mut *queue)
    }
}
