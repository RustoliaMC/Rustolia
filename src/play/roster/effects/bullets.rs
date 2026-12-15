//! The projectile disappears before the player's hurtServer path runs.
//! Retain source data for this login, dimension and life only.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub(in crate::play) enum RangedHit {
    Reeled(ChunkPos, [u8; 16]),
    Bullet(world::BulletHit),
    Fireball(world::FireballHit),
    Arrow(crate::play::ArrowSource, world::ArrowReply),
    Lightning(crate::play::LightningSource),
}

pub(super) struct Contact {
    hit: RangedHit,
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl Receiver {
    /// LargeFireball's direct hit must reach hurtServer before the
    /// explosion, including when both messages arrive on one tick.
    pub(in crate::play) fn large_fireball_hits(&self) -> io::Result<Vec<world::FireballHit>> {
        let inbox = self.0.borrow();
        let mut queue = inbox.1.bullets.lock().unwrap();
        if queue.len() > CAPACITY {
            return Err(invalid("client fell behind mob projectile hits"));
        }
        Ok(queue
            .extract_if(
                ..,
                |e| matches!(&e.hit, RangedHit::Fireball(h) if h.power.is_some()),
            )
            .filter_map(|e| match e.hit {
                RangedHit::Fireball(hit) if e.epoch == e.life.load(Ordering::Acquire) => Some(hit),
                _ => None,
            })
            .collect())
    }

    pub(in crate::play) fn ranged_hits(
        &self,
    ) -> io::Result<impl Iterator<Item = RangedHit> + use<>> {
        let inbox = self.0.borrow();
        let mut queue = inbox.1.bullets.lock().unwrap();
        if queue.len() > CAPACITY {
            return Err(invalid("client fell behind mob projectile hits"));
        }
        Ok(std::mem::take(&mut *queue).into_iter().filter_map(|entry| {
            (entry.epoch == entry.life.load(Ordering::Acquire)).then_some(entry.hit)
        }))
    }
}

impl PlayerEntities {
    pub(in crate::play) fn reeled_by(
        &self,
        live: &TickWorld,
        victim: i32,
        chunk: ChunkPos,
        owner: [u8; 16],
    ) {
        self.deliver_ranged(live, victim, RangedHit::Reeled(chunk, owner));
    }

    pub(in crate::play) fn bullet_hit(&self, live: &TickWorld, id: i32, hit: world::BulletHit) {
        self.deliver_ranged(live, id, RangedHit::Bullet(hit));
    }

    pub(in crate::play) fn fireball_hit(&self, live: &TickWorld, id: i32, hit: world::FireballHit) {
        self.deliver_ranged(live, id, RangedHit::Fireball(hit));
    }

    pub(in crate::play) fn lightning_hit(
        &self,
        live: &TickWorld,
        id: i32,
        bolt: crate::play::LightningSource,
    ) {
        self.deliver_ranged(live, id, RangedHit::Lightning(bolt));
    }

    pub(in crate::play) fn arrow_hit(
        &self,
        live: &TickWorld,
        id: i32,
        hit: crate::play::ArrowSource,
        reply: world::ArrowReply,
    ) {
        self.deliver_ranged(live, id, RangedHit::Arrow(hit, reply));
    }

    fn deliver_ranged(&self, live: &TickWorld, id: i32, hit: RangedHit) {
        let chunk = match &hit {
            RangedHit::Reeled(pos, _) => *pos,
            RangedHit::Bullet(h) => h.pose.chunk(),
            RangedHit::Fireball(h) => h.pose.chunk(),
            RangedHit::Arrow(h, _) => h.pose.chunk(),
            RangedHit::Lightning((_, _, pose)) => pose.chunk(),
        };
        let (Some(owner), Some(players)) = (live.owner(chunk), self.peers.upgrade()) else {
            return;
        };
        let peers = players.lock().unwrap();
        let Some(player) = self.peer(&peers, id) else {
            return;
        };
        if player.quitting
            || player.pose.is_none_or(|(_, region)| region != owner)
            || !player.mob_target(id).is_some_and(|p| p.vulnerable)
        {
            return;
        }
        let mut queue = player.effects.1.bullets.lock().unwrap();
        if queue.len() <= CAPACITY {
            queue.push(Contact {
                hit,
                life: player.hit_epoch.clone(),
                epoch: player.hit_epoch.load(Ordering::Acquire),
            });
        }
    }
}
