//! Minecart contact uses the current, owner-published player body. The
//! consumer only needs the latest unconsumed velocity for this login.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Impulse {
    life: Arc<AtomicU64>,
    epoch: u64,
    velocity: [f64; 3],
}

pub(in crate::play) struct Contact {
    pub id: i32,
    pub pos: [f64; 3],
    pub body: crate::registry::CollisionBox,
    pub collision: u8,
    pub team: Option<String>,
    pub hits: usize,
    pub velocity: [f64; 3],
    inbox: Arc<Inbox>,
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl Contact {
    pub(in crate::play) fn publish(self) {
        if self.velocity != [0.; 3] && self.life.load(Ordering::Acquire) == self.epoch {
            *self.inbox.1.cart.lock().unwrap() = Some(Impulse {
                life: self.life,
                epoch: self.epoch,
                velocity: self.velocity,
            });
        }
    }
}

impl PlayerEntities {
    pub(in crate::play) fn cart_contacts(
        &self,
        live: &TickWorld,
        source: ChunkPos,
        loaded: impl Fn(ChunkPos) -> bool,
        teams: &crate::play::time::teams::Teams,
    ) -> Vec<Contact> {
        let (Some(peers), Some(owner)) = (self.peers.upgrade(), live.owner(source)) else {
            return Vec::new();
        };
        self.iter(&peers.lock().unwrap())
            .filter_map(|(&id, peer)| {
                let (pose, region) = peer.pose?;
                if !peer.mob_active
                    || peer.quitting
                    || peer.kick.get().is_some()
                    || peer.mode == GameMode::Spectator
                    || region != owner
                    || !loaded(pose.chunk())
                {
                    return None;
                }
                let team = teams.by_member(&peer.profile.name);
                if team.is_some_and(|t| t.collision == 1) {
                    return None;
                }
                Some(Contact {
                    id,
                    pos: pose.pos,
                    body: peer.metadata.geometry().body(pose.pos),
                    team: team.map(|t| t.name.clone()),
                    collision: team.map_or(0, |t| t.collision),
                    hits: 0,
                    velocity: [0.; 3],
                    inbox: peer.effects.clone(),
                    life: peer.hit_epoch.clone(),
                    epoch: peer.hit_epoch.load(Ordering::Acquire),
                })
            })
            .collect()
    }
}

impl Receiver {
    pub(in crate::play) fn cart_push(&self) -> Option<[f64; 3]> {
        let inbox = self.0.borrow();
        let push = inbox.1.cart.lock().unwrap().take()?;
        (push.life.load(Ordering::Acquire) == push.epoch).then_some(push.velocity)
    }
}
