//! A vent is evaluated on the region thread. Keep the notification and
//! terrain reads outside the roster lock, then publish to this life only.
use super::*;
use crate::registry::CollisionBox;
use std::sync::atomic::Ordering;

const NAUSEA: u8 = 1;
const SLOW_FALL: u8 = 2;
const LAUNCH: u8 = 4;

impl PlayerEntities {
    pub(in crate::play) fn sulfur(
        &self,
        live: &TickWorld,
        source: ChunkPos,
        bounds: CollisionBox,
        limit: Option<f64>,
        gas: impl Fn([f64; 3]) -> bool,
        launch: impl Fn(i32),
    ) {
        let (Some(owner), Some(peers)) = (live.owner(source), self.peers.upgrade()) else {
            return;
        };
        let mut targets = Vec::new();
        for (&id, peer) in self.iter(&peers.lock().unwrap()) {
            let Some((pose, region)) = peer.pose else {
                continue;
            };
            if region != owner
                || !peer.mob_active
                || peer.quitting
                || peer.kick.get().is_some()
                || peer.mode == GameMode::Spectator
                || !peer
                    .metadata
                    .geometry()
                    .body(pose.pos)
                    .intersects_entity(&bounds)
            {
                continue;
            }
            let mut eye = pose.pos;
            eye[1] += peer.metadata.geometry().eye();
            let metadata = &peer.metadata;
            let vy = f64::from_bits(if metadata.flight_motion == [0; 3] {
                metadata.movement[1]
            } else {
                metadata.flight_motion[1]
            });
            targets.push((
                id,
                eye,
                vy,
                !metadata.flying && metadata.vehicle.is_none(),
                peer.effects.clone(),
                peer.hit_epoch.clone(),
                peer.hit_epoch.load(Ordering::Acquire),
            ));
        }
        for (id, eye, vy, can_launch, inbox, life, epoch) in targets {
            let flags = if let Some(max) = limit {
                let mut flags = if vy > -0.5 { SLOW_FALL } else { 0 };
                if can_launch && vy < max {
                    launch(id);
                    flags |= LAUNCH;
                }
                flags
            } else if gas(eye) {
                NAUSEA
            } else {
                0
            };
            if flags != 0 && life.load(Ordering::Acquire) == epoch {
                inbox.1.sulfur.fetch_or(flags, Ordering::Release);
            }
        }
    }
}

impl Receiver {
    pub(in crate::play) fn take_sulfur(&self) -> Option<(bool, bool, bool)> {
        let bits = self.0.borrow().1.sulfur.swap(0, Ordering::AcqRel);
        (bits != 0).then_some((
            bits & NAUSEA != 0,
            bits & SLOW_FALL != 0,
            bits & LAUNCH != 0,
        ))
    }
}
