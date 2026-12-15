//! Raid.playSound uses a distinct projected source for each listener.
//! A visible raid admits its own players beyond the ordinary horn radius.
use super::*;
use crate::scheduler::TickWorld;
use std::sync::atomic::Ordering;

fn audience(id: i32) -> u64 {
    // Zero means no event, including for a freshly attached dimension.
    u64::from(id as u32) + 1
}

impl Receiver {
    pub(in crate::play) fn show_raid(&self, id: Option<i32>) {
        self.0
            .borrow()
            .1
            .raid
            .store(id.map_or(0, audience), Ordering::Release);
    }
}

impl PlayerEntities {
    /// Players actually subscribed to this raid in the current dimension.
    pub(in crate::play) fn raid_viewers(&self, owner: &TickWorld, id: i32) -> Vec<i32> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        let viewers = {
            let peers = players.lock().unwrap();
            self.iter(&peers)
                .filter_map(|(&actor, peer)| {
                    if peer.quitting
                        || peer.kick.get().is_some()
                        || peer.effects.1.raid.load(Ordering::Acquire) != audience(id)
                    {
                        return None;
                    }
                    Some((actor, peer.pose?.0.chunk()))
                })
                .collect::<Vec<_>>()
        };
        viewers
            .into_iter()
            .filter_map(|(actor, chunk)| owner.owns(chunk).then_some(actor))
            .collect()
    }

    pub(in crate::play) fn raid_horn(
        &self,
        owner: &TickWorld,
        id: i32,
        spawn: [i32; 3],
        seed: i64,
        horn: u32,
        category: u8,
    ) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let [sx, _, sz] = spawn.map(|x| f64::from(x) + 0.5);
        let listeners = {
            let peers = players.lock().unwrap();
            self.iter(&peers)
                .filter_map(|(_, peer)| {
                    if peer.quitting || peer.kick.get().is_some() {
                        return None;
                    }
                    Some((peer.pose?.0, peer.effects.clone()))
                })
                .collect::<Vec<_>>()
        };
        for (pose, inbox) in listeners {
            if !owner.owns(pose.chunk()) {
                continue;
            }
            let [x, y, z] = pose.pos;
            let dx = sx - x;
            let dz = sz - z;
            let dist = (dx * dx + dz * dz).sqrt();
            if dist > 64. && inbox.1.raid.load(Ordering::Acquire) != audience(id) {
                continue;
            }
            // At exactly zero distance Java narrows both NaNs to zero in
            // the fixed-point packet constructor.
            let at = if dist == 0. {
                [0., y, 0.]
            } else {
                let scale = 13. / dist;
                [x + scale * dx, y, z + scale * dz]
            };
            inbox.send(&Arc::new(Packet {
                id: sound::SOUND,
                payload: sound::packet(horn, category, at, 64., 1., seed),
            }));
        }
    }
}
