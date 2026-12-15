//! MoverType.SHULKER_BOX is simulated by the server and client. Recheck
//! each swept strip against the current player before applying the move:
//! the client may already have sent its new position.
use super::*;
use crate::play::world::PistonSweep;
use crate::registry::CollisionBox;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct Queue {
    active: AtomicBool,
    pending: Mutex<Vec<Push>>,
    pistons: Mutex<Vec<PistonPush>>,
    piston_active: AtomicBool,
    piston_deltas: Mutex<(i64, u64, [f64; 3])>,
}

struct Push {
    strip: CollisionBox,
    delta: [f64; 3],
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl PlayerEntities {
    pub(in crate::play) fn shulker_push(
        &self,
        live: &TickWorld,
        source: ChunkPos,
        strip: CollisionBox,
        delta: [f64; 3],
    ) {
        let (Some(owner), Some(peers)) = (live.owner(source), self.peers.upgrade()) else {
            return;
        };
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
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
                    .intersects_entity(&strip)
            {
                continue;
            }
            let mut pending = peer.effects.1.shulker.pending.lock().unwrap();
            if pending.len() <= CAPACITY {
                pending.push(Push {
                    strip,
                    delta,
                    life: peer.hit_epoch.clone(),
                    epoch: peer.hit_epoch.load(Ordering::Acquire),
                });
                peer.effects.1.shulker.active.store(true, Ordering::Release);
            }
        }
    }
}

impl Receiver {
    pub(in crate::play) fn shulker_pushes(
        &self,
    ) -> io::Result<impl Iterator<Item = (CollisionBox, [f64; 3])> + use<>> {
        let inbox = self.0.borrow();
        let pending = if inbox.1.shulker.active.load(Ordering::Acquire) {
            let mut queue = inbox.1.shulker.pending.lock().unwrap();
            if queue.len() > CAPACITY {
                return Err(invalid("client fell behind moving shulker lids"));
            }
            inbox.1.shulker.active.store(false, Ordering::Release);
            std::mem::take(&mut *queue)
        } else {
            Vec::new()
        };
        Ok(pending
            .into_iter()
            .filter(|p| p.life.load(Ordering::Acquire) == p.epoch)
            .map(|p| (p.strip, p.delta)))
    }
}

// A piston can have several colliding faces and a honey carry surface.
// Keep each sweep intact, so the connection can recompute the overlap
// once against the latest accepted player stance and position.
struct PistonPush {
    sweep: Arc<PistonSweep>,
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl PlayerEntities {
    pub(in crate::play) fn piston_push(
        &self,
        live: &TickWorld,
        source: ChunkPos,
        sweep: &PistonSweep,
    ) {
        let (Some(owner), Some(peers)) = (live.owner(source), self.peers.upgrade()) else {
            return;
        };
        let mut shared = None;
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            let Some((pose, region)) = peer.pose else {
                continue;
            };
            if region != owner
                || !peer.mob_active
                || peer.quitting
                || peer.kick.get().is_some()
                || peer.mode == GameMode::Spectator
            {
                continue;
            }
            let body = peer.metadata.geometry().body(pose.pos);
            if !sweep.touches(body) && !sweep.bounce(body, &mut [0.; 3]) {
                continue;
            }
            let inbox = &peer.effects.1.shulker;
            let mut pending = inbox.pistons.lock().unwrap();
            if pending.len() <= CAPACITY {
                pending.push(PistonPush {
                    sweep: shared
                        .get_or_insert_with(|| Arc::new(sweep.clone()))
                        .clone(),
                    life: peer.hit_epoch.clone(),
                    epoch: peer.hit_epoch.load(Ordering::Acquire),
                });
                inbox.piston_active.store(true, Ordering::Release);
            }
        }
    }
}

impl Receiver {
    pub(in crate::play) fn piston_pushes(
        &self,
        mut apply: impl FnMut(&PistonSweep, &mut [f64; 3]) -> io::Result<()>,
    ) -> io::Result<()> {
        if !self
            .0
            .borrow()
            .1
            .shulker
            .piston_active
            .load(Ordering::Acquire)
        {
            return Ok(());
        }
        let inbox = self.0.borrow().clone();
        let pushes = &inbox.1.shulker;
        let pending = {
            let mut queue = pushes.pistons.lock().unwrap();
            if queue.len() > CAPACITY {
                return Err(invalid("client fell behind piston motion"));
            }
            pushes.piston_active.store(false, Ordering::Release);
            std::mem::take(&mut *queue)
        };
        // Only the receiving worker consumes the cumulative displacement.
        let mut state = pushes.piston_deltas.lock().unwrap();
        for p in pending {
            if p.life.load(Ordering::Acquire) != p.epoch {
                continue;
            }
            if state.0 != p.sweep.tick || state.1 != p.epoch {
                *state = (p.sweep.tick, p.epoch, [0.; 3]);
            }
            apply(&p.sweep, &mut state.2)?;
        }
        Ok(())
    }
}
