//! A falling object can disappear from the owner before the player processes
//! its damage event. Retain just the source values and the victim's life.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub(in crate::play) struct FallingHit {
    pub source: (i32, [u8; 16], crate::auxiliary::EntityPose, u32, i32),
    pub damage: f32,
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl Receiver {
    pub(in crate::play) fn falling_hits(
        &self,
    ) -> io::Result<impl Iterator<Item = FallingHit> + use<>> {
        let inbox = self.0.borrow();
        let mut pending = inbox.1.falling.lock().unwrap();
        if pending.len() > CAPACITY {
            return Err(invalid("client fell behind falling block damage"));
        }
        Ok(std::mem::take(&mut *pending)
            .into_iter()
            .filter(|hit| hit.life.load(Ordering::Acquire) == hit.epoch))
    }
}

impl PlayerEntities {
    pub(in crate::play) fn falling_hit(
        &self,
        live: &TickWorld,
        falling: &world::Falling,
        state: u32,
        damage: f32,
    ) {
        let (Some(region), Some(peers)) = (live.owner(falling.pose.chunk()), self.peers.upgrade())
        else {
            return;
        };
        let bounds = falling.body();
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            let Some((pose, at)) = peer.pose else {
                continue;
            };
            if at != region
                || !peer.mob_active
                || peer.quitting
                || peer.kick.get().is_some()
                || !matches!(peer.mode, GameMode::Survival | GameMode::Adventure)
                || !bounds.intersects_entity(&peer.metadata.geometry().body(pose.pos))
            {
                continue;
            }
            let mut pending = peer.effects.1.falling.lock().unwrap();
            if pending.len() <= CAPACITY {
                pending.push(FallingHit {
                    source: (falling.id, falling.uuid, falling.pose, state, falling.ticks),
                    damage,
                    life: peer.hit_epoch.clone(),
                    epoch: peer.hit_epoch.load(Ordering::Acquire),
                });
            }
        }
    }
}
