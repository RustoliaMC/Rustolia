//! Stage one ordered batch per dragon tick. A dimension transfer replaces
//! the inbox, and a death invalidates the original life before delivery.
use super::*;
use crate::registry::CollisionBox;
use std::sync::atomic::{AtomicU64, Ordering};

pub(in crate::play) struct Contact {
    pub source: i32,
    pub uuid: [u8; 16],
    pub origin: [f64; 3],
    pub push: [f64; 3],
    pub wings: usize,
    pub bites: usize,
    pub sitting: bool,
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl Receiver {
    pub(in crate::play) fn dragon_contacts(
        &self,
    ) -> io::Result<impl Iterator<Item = Contact> + use<>> {
        let inbox = self.0.borrow();
        let mut pending = inbox.1.dragon.lock().unwrap();
        if pending.len() > CAPACITY {
            return Err(invalid("client fell behind dragon contacts"));
        }
        Ok(std::mem::take(&mut *pending)
            .into_iter()
            .filter(|hit| hit.life.load(Ordering::Acquire) == hit.epoch))
    }
}

impl PlayerEntities {
    pub(in crate::play) fn dragon_contacts(
        &self,
        live: &TickWorld,
        dragon: &world::Dragon,
        bounds: [Option<CollisionBox>; 4],
    ) {
        let (Some(region), Some(peers)) = (live.owner(dragon.pose.chunk()), self.peers.upgrade())
        else {
            return;
        };
        let body = dragon.part_box(2);
        let center = |axis: usize| (body.min[axis] + body.max[axis]) / 2.;
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            let Some((pose, at)) = peer.pose else {
                continue;
            };
            if at != region
                || !peer.mob_active
                || peer.quitting
                || peer.kick.get().is_some()
                || !matches!(peer.mode, GameMode::Survival | GameMode::Adventure)
            {
                continue;
            }
            let player = peer.metadata.geometry().body(pose.pos);
            let count = |parts: &[Option<CollisionBox>]| {
                parts
                    .iter()
                    .flatten()
                    .filter(|p| p.intersects_entity(&player))
                    .count()
            };
            let wings = count(&bounds[..2]);
            let bites = count(&bounds[2..]);
            if wings + bites == 0 {
                continue;
            }
            let dx = pose.pos[0] - center(0);
            let dz = pose.pos[2] - center(2);
            let d = (dx * dx + dz * dz).max(0.1);
            let mut queue = peer.effects.1.dragon.lock().unwrap();
            if queue.len() <= CAPACITY {
                queue.push(Contact {
                    source: dragon.id,
                    uuid: dragon.uuid,
                    origin: dragon.pose.pos,
                    push: [dx / d * 4., f64::from(0.2f32), dz / d * 4.],
                    wings,
                    bites,
                    sitting: dragon.sitting(),
                    life: peer.hit_epoch.clone(),
                    epoch: peer.hit_epoch.load(Ordering::Acquire),
                });
            }
        }
    }
}
