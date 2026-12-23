//! Each connection services its own incoming hits, including while waiting
//! for another player. Only a pending, unclaimed offer can time out.
use super::*;
use crate::region::RegionState;
use crate::registry::CollisionBox;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::time::Instant;

mod sweep;

pub(in crate::play) const CAPACITY: usize = 16;
const OFFER_TIMEOUT: Duration = Duration::from_millis(500);
const QUEUED: u8 = 0;
const STARTED: u8 = 1;
const CANCELLED: u8 = 2;

type Reply = Option<world::HitOutcome>;

pub(in crate::play) fn reachable(eye: [f64; 3], body: &CollisionBox, reach: f64) -> bool {
    let distance = (0..3)
        .map(|i| {
            let d = eye[i] - eye[i].clamp(body.min[i], body.max[i]);
            d * d
        })
        .sum::<f64>();
    distance.sqrt() <= reach
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Contact {
    region: RegionId,
    chunks: [ChunkPos; 2],
    epochs: [u64; 2],
}

impl Contact {
    fn between(source: &Peer, target: &Peer) -> Option<Self> {
        let (from, region) = source.pose?;
        let (to, other) = target.pose?;
        let chunks = [from.chunk(), to.chunk()];
        if source.dimension != target.dimension
            || !Weak::ptr_eq(&source.live, &target.live)
            || region != other
            || !world::visible(chunks[0], chunks[1])
            || [source, target]
                .iter()
                .any(|p| !p.mob_active || p.kick.get().is_some() || p.mode == GameMode::Spectator)
        {
            return None;
        }
        Some(Self {
            region,
            chunks,
            epochs: [source, target].map(|p| p.hit_epoch.load(Ordering::Acquire)),
        })
    }
}

#[derive(Clone, Copy)]
enum HitContact {
    Weapon,
    Sweep(CollisionBox),
    Spin(CollisionBox),
}

pub(in crate::play) struct Request {
    pub hit: world::Hit,
    pub origin: [f64; 3],
    pub attacker: String,
    hit_contact: HitContact,
    source: EntityHandle,
    staged: Weak<Mutex<Option<Staged>>>,
    body_revision: u64,
    contact: Contact,
    until: Instant,
    phase: Arc<AtomicU8>,
    reply: mpsc::SyncSender<Reply>,
}

pub(in crate::play) struct Pending {
    source: Arc<AtomicU64>,
    epoch: u64,
    until: Instant,
    phase: Arc<AtomicU8>,
    receiver: mpsc::Receiver<Reply>,
}

impl Slot {
    pub(in crate::play) fn is_player(&self, entity: i32) -> bool {
        self.roster
            .peers
            .lock()
            .unwrap()
            .get(&entity)
            .is_some_and(|peer| peer.dimension == self.dimension())
    }

    pub(in crate::play) fn offer_hit(&self, hit: world::Hit, origin: [f64; 3]) -> Option<Pending> {
        self.offer_attack(hit, origin, HitContact::Weapon)
    }

    pub(in crate::play) fn offer_spin_hit(
        &self,
        hit: world::Hit,
        origin: [f64; 3],
        area: CollisionBox,
    ) -> Option<Pending> {
        self.offer_attack(hit, origin, HitContact::Spin(area))
    }

    fn offer_attack(&self, hit: world::Hit, origin: [f64; 3], kind: HitContact) -> Option<Pending> {
        if (!self.combat.get() && !matches!(kind, HitContact::Spin(_)))
            || hit.player != self.id
            || hit.uuid != self.profile_id
            || hit.entity == self.id
            || !origin.into_iter().chain(hit.eye).all(f64::is_finite)
        {
            return None;
        }
        // The owner's published position may lag this connection by a tick.
        // Bind the eye and knockback origin to the latest staged body.
        let staged = self.staged.lock().unwrap();
        let body = staged.as_ref()?;
        let [x, y, z] = body.pose.pos;
        if body.mode == GameMode::Spectator
            || origin != body.pose.pos
            || hit.eye != [x, y + body.metadata.geometry().eye(), z]
        {
            return None;
        }
        let peers = self.roster.peers.lock().unwrap();
        let source = peers.get(&self.id)?;
        let target = peers.get(&hit.entity)?;
        self.queue_hit(source, target, body, hit, kind)
    }

    fn queue_hit(
        &self,
        source: &Peer,
        target: &Peer,
        body: &Staged,
        hit: world::Hit,
        hit_contact: HitContact,
    ) -> Option<Pending> {
        let contact = Contact::between(source, target)?;
        if contact.chunks[0] != body.pose.chunk() {
            return None;
        }
        let until = Instant::now() + OFFER_TIMEOUT;
        let phase = Arc::new(AtomicU8::new(QUEUED));
        let (reply, receiver) = mpsc::sync_channel(1);
        target
            .hits
            .try_send(Request {
                hit,
                origin: body.pose.pos,
                attacker: self.name.clone(),
                hit_contact,
                source: self.entity.clone(),
                staged: Arc::downgrade(&self.staged),
                body_revision: body.body_revision,
                contact,
                until,
                phase: phase.clone(),
                reply,
            })
            .ok()?;
        Some(Pending {
            source: source.hit_epoch.clone(),
            epoch: contact.epochs[0],
            until,
            phase,
            receiver,
        })
    }

    // All senders enqueue under the roster lock. Invalidate outbound offers
    // as well, so even a return to the same chunk cannot revive a strike.
    pub(super) fn invalidate_hits(&self, peer: &Peer) {
        peer.hit_epoch.fetch_add(1, Ordering::Release);
        for request in self.incoming_hits.try_iter() {
            request.finish(None);
        }
    }
}

impl Request {
    /// Claim once, immediately before applying damage. Never take an entity
    /// or scheduler lock with the roster locked. The last check serializes
    /// activation changes with our claim, without waiting for a tick callback.
    pub(in crate::play) fn valid(&self, slot: &Slot) -> bool {
        if slot.id != self.hit.entity
            || self.phase.load(Ordering::Acquire) != QUEUED
            || Instant::now() >= self.until
        {
            return false;
        }
        if !slot.combat.get() && !matches!(self.hit_contact, HitContact::Spin(_)) {
            return false;
        }
        let live = slot.live.borrow();
        let [from, to] = self.contact.chunks;
        if self.source.while_attached(from, || ()).is_none()
            || slot.entity.while_attached(to, || ()).is_none()
            || live.is_stopped()
            || live.owner(from) != Some(self.contact.region)
            || (from != to && live.owner(to) != Some(self.contact.region))
            || !matches!(
                live.state(self.contact.region),
                RegionState::Ready | RegionState::Ticking
            )
        {
            return false;
        }
        // Match the publisher's staging-before-roster lock order. A turn
        // is harmless, but a move away and back is a different attack.
        let Some(staged) = self.staged.upgrade() else {
            return false;
        };
        let staged = staged.lock().unwrap();
        if staged.as_ref().is_none_or(|body| {
            body.body_revision != self.body_revision || body.mode == GameMode::Spectator
        }) {
            return false;
        }
        let peers = slot.roster.peers.lock().unwrap();
        let (Some(source), Some(target)) = (peers.get(&self.hit.player), peers.get(&slot.id))
        else {
            return false;
        };
        Contact::between(source, target) == Some(self.contact)
            && Instant::now() < self.until
            && self
                .phase
                .compare_exchange(QUEUED, STARTED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }

    pub(in crate::play) fn finish(self, outcome: Reply) {
        let accepted = self.phase.load(Ordering::Acquire) == STARTED;
        let _ = self.reply.try_send(if accepted { outcome } else { None });
    }
}

impl Pending {
    fn cancel(&self) -> bool {
        self.phase
            .compare_exchange(QUEUED, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub(in crate::play) fn poll(&mut self) -> Result<Reply, TryRecvError> {
        if self.source.load(Ordering::Acquire) != self.epoch {
            self.cancel();
            return Ok(None);
        }
        if Instant::now() >= self.until && self.cancel() {
            return Ok(None);
        }
        self.receiver.try_recv()
    }

    pub(in crate::play) fn wait_slice(&mut self, timeout: Duration) -> Result<Reply, TryRecvError> {
        match self.poll() {
            Err(TryRecvError::Empty) => {}
            result => return result,
        }
        let wait = if self.phase.load(Ordering::Acquire) == QUEUED {
            timeout.min(self.until.saturating_duration_since(Instant::now()))
        } else {
            timeout
        };
        match self.receiver.recv_timeout(wait) {
            Ok(reply) if self.source.load(Ordering::Acquire) == self.epoch => Ok(reply),
            Ok(_) => Ok(None),
            Err(RecvTimeoutError::Timeout) => self.poll(),
            Err(RecvTimeoutError::Disconnected) => Err(TryRecvError::Disconnected),
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests;

#[test]
fn overlapping_dimensions_share_chat_and_tab_but_isolate_contact_and_effects() -> io::Result<()> {
    use crate::protocol::Packet;
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let roster = Roster::default();
    let a = tests::login(&world, &roster, 1, SPAWN);
    let b = tests::login(&world, &roster, 2, SPAWN);
    a.set_mob_active(true);
    b.set_mob_active(true);
    assert!(a.is_player(b.id));
    assert!(a.others().contains_key(&b.id));
    // Deliberately reuse the very same region ID, owner and coordinates.
    // Only the dimension can distinguish these two published players.
    b.dimension.set(BuiltinDimension::Nether);
    roster
        .peers
        .lock()
        .unwrap()
        .get_mut(&b.id)
        .unwrap()
        .dimension = b.dimension();
    assert_eq!(roster.status(2).online, 2);
    assert!(a.listed_peers().contains_key(&b.id));
    assert!(roster.entities().state(b.id).is_some());
    a.chat("global", None);
    assert_eq!(b.inbox.try_recv().unwrap(), "<Peer1> global");
    assert!(a.others().is_empty() && b.others().is_empty());
    assert!(a.tracked_pose(b.id).is_none());
    assert!(!a.is_player(b.id));
    assert!(tests::offer(&a, b.id, SPAWN).is_none());
    a.entity_event(CENTER, 2, &[1]);
    assert!(b.notifications.try_recv().is_err());

    let local = roster.entities_for(a.dimension());
    let remote = roster.entities_for(b.dimension());
    assert_eq!(local.mob_targets().len(), 1);
    assert_eq!(local.mob_targets()[0].id, a.id);
    assert!(local.state(b.id).is_none());
    assert!(local.get(b.profile_id).is_none());
    assert_eq!(remote.shot_owners().get(&b.profile_id), Some(&b.id));
    local.thrown_impact(b.id, SPAWN);
    assert!(b.thrown_impacts.try_recv().is_err());
    local.broadcast(
        SPAWN,
        8.,
        Packet {
            id: 119,
            payload: vec![1],
        },
    );
    assert_eq!(a.effects.drain(false)?.len(), 1);
    assert!(b.effects.drain(false)?.is_empty());
    drop((a, b));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn player_hit_receipts_cancel_before_claim_and_follow_one_life() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let roster = Roster::default();
    let a = tests::login(&world, &roster, 1, SPAWN);
    let b = tests::login(&world, &roster, 2, SPAWN);
    a.set_mob_active(true);
    let offer = || tests::offer(&a, b.id, SPAWN);
    assert!(a.is_player(b.id));
    assert!(offer().is_none());
    b.set_mob_active(true);
    let mut pending = offer().unwrap();
    let hit = b.incoming_hits.try_recv().unwrap();
    assert!(hit.valid(&b));
    assert!(!hit.valid(&b));
    // The claim won. No timeout can now let the source reuse the weapon.
    pending.until = Instant::now();
    assert!(matches!(
        pending.wait_slice(Duration::ZERO),
        Err(TryRecvError::Empty)
    ));
    b.set_mob_active(false);
    hit.finish(Some(world::HitOutcome {
        keep_charge: false,
        hurt: true,
        lost: 1.,
        center: SPAWN,
        bounds: Stance::Standing.body(SPAWN),
        grounded: true,
    }));
    assert!(pending.poll().unwrap().unwrap().hurt);
    b.set_mob_active(true);

    let mut expired = offer().unwrap();
    expired.until = Instant::now();
    assert!(matches!(expired.poll(), Ok(None)));
    assert!(!b.incoming_hits.try_recv().unwrap().valid(&b));
    let mut moved = offer().unwrap();
    a.move_to(ChunkPos::new(3, 2))?;
    a.move_to(CENTER)?;
    assert!(!b.incoming_hits.try_recv().unwrap().valid(&b));
    assert!(matches!(moved.poll(), Ok(None)));

    let mut full = (0..CAPACITY).map(|_| offer().unwrap()).collect::<Vec<_>>();
    assert!(offer().is_none());
    b.set_mob_active(false);
    assert!(b.incoming_hits.try_recv().is_err());
    assert!(
        full.iter_mut()
            .all(|pending| matches!(pending.poll(), Ok(None)))
    );
    drop((a, b));
    executor.shutdown().unwrap();
    Ok(())
}
