//! PlayerList.broadcast uses the player's coordinates, including Y, even
//! when the block being animated is outside the current chunk cache.
mod beacon;
mod bullets;
pub(in crate::play) use bullets::RangedHit;
mod carts;
mod collision;
mod conduit;
mod darkness;
mod dragon;
mod falling;
mod fireworks;
mod geyser;
mod raid;
mod shulker;
mod trials;
mod wind;
use super::*;
use crate::protocol::{Packet, sound};
pub(in crate::play) use trials::TrialPlayer;

const CAPACITY: usize = 256;
const IMPACT_CAPACITY: usize = 512;

fn report_overflow(last: &Mutex<Option<std::time::Instant>>, queue: &str) {
    let mut last = last.lock().unwrap();
    let now = std::time::Instant::now();
    if last.is_none_or(|previous| now.duration_since(previous) >= Duration::from_secs(30)) {
        *last = Some(now);
        eprintln!("Player {queue} inbox full; dropping new entries");
    }
}

fn impact_room<T>(pending: &[T], queue: &str) -> bool {
    static LAST_WARNING: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    if pending.len() < IMPACT_CAPACITY {
        return true;
    }
    report_overflow(&LAST_WARNING, queue);
    false
}

struct Delivery {
    packet: Arc<Packet>,
    impulse: wind::Impact,
}

#[derive(Default)]
pub(in crate::play) struct Inbox(Mutex<Vec<Arc<Packet>>>, Impacts);

/// Independent queues let each owner publish an impact without holding
/// another kind of damage or the packet delivery lock.
#[derive(Default)]
struct Impacts {
    omen: std::sync::atomic::AtomicU8,
    hero: std::sync::atomic::AtomicU8,
    conduit: std::sync::atomic::AtomicBool,
    sulfur: std::sync::atomic::AtomicU8,
    beacons: beacon::Powers,
    darkness: std::sync::atomic::AtomicBool,
    impulses: Mutex<Vec<Delivery>>,
    blocks: Mutex<BlockUpdates>,
    blasts: Mutex<Vec<wind::Blast>>,
    wind_contacts: Mutex<Vec<wind::Contact>>,
    bullets: Mutex<Vec<bullets::Contact>>,
    falling: Mutex<Vec<falling::FallingHit>>,
    dragon: Mutex<Vec<dragon::Contact>>,
    raid: std::sync::atomic::AtomicU64,
    cart: Mutex<Option<carts::Impulse>>,
    collision: Mutex<Option<collision::Push>>,
    shulker: shulker::Queue,
    fireworks: Mutex<Vec<fireworks::FireworkHit>>,
}

#[derive(Default)]
struct BlockUpdates {
    packets: Vec<Arc<Packet>>,
    refresh: bool,
}

/// Each world gets a fresh inbox. A late delivery from a terrain or
/// explosion calculation can only reach the old, disconnected inbox.
pub(in crate::play) struct Receiver(pub(super) RefCell<Arc<Inbox>>);

impl Receiver {
    /// Even when the previous effect list was empty, the region may have
    /// queued a new effect. A nonzero omen also needs clearing on expiry.
    pub(in crate::play) fn pending_effects(&self) -> bool {
        use std::sync::atomic::Ordering::Acquire;
        let inbox = self.0.borrow();
        inbox.1.conduit.load(Acquire)
            || inbox.1.sulfur.load(Acquire) != 0
            || inbox.1.beacons.pending.load(Acquire)
            || inbox.1.darkness.load(Acquire)
            || inbox.1.hero.load(Acquire) != 0
            || inbox.1.omen.load(Acquire) != 0
    }

    pub(in crate::play) fn deliveries(
        &self,
        sounds_only: bool,
    ) -> io::Result<impl Iterator<Item = (Arc<Packet>, Option<[f64; 3]>)> + use<>> {
        Ok(self.0.borrow().deliveries(sounds_only))
    }

    pub(in crate::play) fn block_updates(&self) -> (Vec<Arc<Packet>>, bool) {
        let inbox = self.0.borrow();
        let updates = std::mem::take(&mut *inbox.1.blocks.lock().unwrap());
        (updates.packets, updates.refresh)
    }

    pub(in crate::play) fn blasts(&self) -> io::Result<Vec<wind::Blast>> {
        self.0.borrow().blasts()
    }

    #[cfg(test)]
    pub(in crate::play) fn drain(&self, sounds_only: bool) -> io::Result<Vec<Arc<Packet>>> {
        let mut packets = self.0.borrow().drain(sounds_only)?;
        if !sounds_only {
            packets.extend(self.block_updates().0);
        }
        Ok(packets)
    }
}

impl Inbox {
    fn send(&self, packet: &Arc<Packet>) {
        self.send_many(std::slice::from_ref(packet));
    }

    fn send_many(&self, batch: &[Arc<Packet>]) {
        let mut packets = self.0.lock().unwrap();
        let remaining = CAPACITY - packets.len();
        if batch.len() > remaining {
            static LAST_WARNING: Mutex<Option<std::time::Instant>> = Mutex::new(None);
            report_overflow(&LAST_WARNING, "cosmetic world events");
        }
        packets.extend(batch.iter().take(remaining).cloned());
    }

    fn send_blocks(&self, batch: &[Arc<Packet>]) {
        let mut blocks = self.1.blocks.lock().unwrap();
        if blocks.refresh {
            return;
        }
        if batch.len() > CAPACITY - blocks.packets.len() {
            static LAST_WARNING: Mutex<Option<std::time::Instant>> = Mutex::new(None);
            report_overflow(&LAST_WARNING, "block data");
            blocks.packets.clear();
            blocks.refresh = true;
            return;
        }
        blocks.packets.extend(batch.iter().cloned());
    }

    fn deliveries(
        &self,
        sounds_only: bool,
    ) -> impl Iterator<Item = (Arc<Packet>, Option<[f64; 3]>)> + use<> {
        let packets = {
            let mut packets = self.0.lock().unwrap();
            if sounds_only {
                packets
                    .extract_if(.., |packet| packet.id == sound::SOUND)
                    .collect()
            } else {
                std::mem::take(&mut *packets)
            }
        };
        let impulses = if sounds_only {
            Vec::new()
        } else {
            std::mem::take(&mut *self.1.impulses.lock().unwrap())
        };
        impulses
            .into_iter()
            .filter_map(|delivery| Some((delivery.packet, Some(delivery.impulse.current()?))))
            .chain(packets.into_iter().map(|packet| (packet, None)))
    }

    #[cfg(test)]
    pub(in crate::play) fn drain(&self, sounds_only: bool) -> io::Result<Vec<Arc<Packet>>> {
        Ok(self
            .deliveries(sounds_only)
            .map(|(packet, _)| packet)
            .collect())
    }
}

impl PlayerEntities {
    /// AbstractArrow delivers PLAY_ARROW_HIT_SOUND only to the player who
    /// fired, even when the two players are outside broadcast sound range.
    pub(in crate::play) fn arrow_feedback(&self, id: i32, uuid: [u8; 16]) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let inbox = {
            let peers = players.lock().unwrap();
            self.peer(&peers, id)
                .filter(|p| p.profile.id == uuid && !p.quitting)
                .map(|p| p.effects.clone())
        };
        if let Some(inbox) = inbox {
            inbox.send(&Arc::new(Packet {
                id: 39,
                payload: vec![6, 0, 0, 0, 0],
            }));
        }
    }

    pub(in crate::play) const LEVEL_PARTICLES: u32 = 48;

    /// EnderDragon.tickDeath sends the global level event once. Far
    /// listeners hear it at their view edge, preserving its azimuth.
    pub(in crate::play) fn dragon_death(&self, [x, y, z]: [f64; 3], global: bool) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let targets = peers
            .lock()
            .unwrap()
            .values()
            .filter_map(|peer| {
                if peer.quitting || (!global && peer.dimension != BuiltinDimension::End) {
                    return None;
                }
                let (pose, _) = peer.pose?;
                Some((pose.pos, peer.effects.clone()))
            })
            .collect::<Vec<_>>();
        let view = 2. * 16.;
        for ([px, _, pz], inbox) in targets {
            let dx = x - px;
            let dz = z - pz;
            let distance = dx * dx + dz * dz;
            if !global && distance > 64. * 64. {
                continue;
            }
            let (sx, sz) = if distance > view * view {
                let len = distance.sqrt();
                (px + dx / len * view, pz + dz / len * view)
            } else {
                (x, z)
            };
            let mut payload = 1028i32.to_be_bytes().to_vec();
            // CraftBukkit casts these coordinates directly, including negative ones.
            payload.extend(
                crate::protocol::pack_position([sx as i32, y as i32, sz as i32]).to_be_bytes(),
            );
            payload.extend([0, 0, 0, 0, 1]);
            inbox.send(&Arc::new(Packet { id: 47, payload }));
        }
    }

    /// ChunkHolder broadcasts a block update and its block entity data
    /// together to players watching that chunk, independent of height.
    pub(in crate::play) fn broadcast_chunk<const N: usize>(
        &self,
        cell: ChunkPos,
        packets: [Packet; N],
    ) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let packets = packets.map(Arc::new);
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            if peer
                .pose
                .is_some_and(|(pose, _)| world::visible(pose.chunk(), cell))
            {
                peer.effects.send_blocks(&packets);
            }
        }
    }

    pub(in crate::play) fn broadcast(&self, origin: [f64; 3], range: f64, packet: Packet) {
        self.broadcast_except(origin, range, packet, None);
    }

    /// ParticleCommand is dispatched at the particle origin. Canvas skips
    /// players outside that region, even for forced, long-distance packets.
    pub(in crate::play) fn command_particles(
        &self,
        world: &TickWorld,
        origin: [f64; 3],
        range: f64,
        packet: Packet,
        viewers: Option<&std::collections::HashMap<i32, [u8; 16]>>,
    ) -> i32 {
        let Some(peers) = self.peers.upgrade() else {
            return 0;
        };
        let recipients = peers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&id, peer)| {
                if self.dimension != Some(peer.dimension)
                    || viewers.is_some_and(|ids| ids.get(&id) != Some(&peer.profile.id))
                {
                    return None;
                }
                let (pose, _) = peer.pose?;
                let distance: f64 = origin
                    .into_iter()
                    .zip(pose.pos)
                    .map(|(a, b)| (a - (b.floor() + 0.5)).powi(2))
                    .sum();
                (distance < range * range)
                    .then(|| (pose.chunk(), peer.entity.clone(), peer.effects.clone()))
            })
            .collect::<Vec<_>>();
        let packet = Arc::new(packet);
        let mut count = 0;
        for (chunk, entity, inbox) in recipients {
            if world.owns(chunk)
                && entity
                    .while_attached(chunk, || inbox.send(&packet))
                    .is_some()
            {
                count += 1;
            }
        }
        count
    }

    pub(in crate::play) fn broadcast_except(
        &self,
        origin: [f64; 3],
        range: f64,
        packet: Packet,
        except: Option<i32>,
    ) {
        let packet = Arc::new(packet);
        self.visit_recipients(false, except, |pose, inbox| {
            // ServerLevel.sendParticles tests the center of the player's
            // current block. Ordinary sound broadcasts use the exact pose.
            let listener = if packet.id == Self::LEVEL_PARTICLES {
                pose.pos.map(|v| v.floor() + 0.5)
            } else {
                pose.pos
            };
            let distance: f64 = origin
                .into_iter()
                .zip(listener)
                .map(|(a, b)| (a - b).powi(2))
                .sum();
            if distance < range * range {
                inbox.send(&packet);
            }
        });
    }

    pub(in crate::play) fn end_portal_sound(&self, pos: [i32; 3], global: bool) {
        self.projected_sound(pos, global, 1038);
    }

    pub(in crate::play) fn projected_sound(&self, pos: [i32; 3], global: bool, event: i32) {
        // EnderEyeItem projects distant sounds to the edge of each player's
        // view using horizontal distance and Java's truncating int cast.
        const VIEW: f64 = 2. * 16.;
        self.visit_recipients(global, None, |pose, inbox| {
            let [x, y, z] = pos;
            let dx = f64::from(x) - pose.pos[0];
            let dz = f64::from(z) - pose.pos[2];
            let d2 = dx * dx + dz * dz;
            if !global && d2 > 64. * 64. {
                return;
            }
            let at = if d2 > VIEW * VIEW {
                let distance = d2.sqrt();
                [
                    (pose.pos[0] + dx / distance * VIEW) as i32,
                    y,
                    (pose.pos[2] + dz / distance * VIEW) as i32,
                ]
            } else {
                pos
            };
            let mut payload = event.to_be_bytes().to_vec();
            payload.extend(crate::protocol::pack_position(at).to_be_bytes());
            payload.extend(0i32.to_be_bytes());
            payload.push(1);
            inbox.send(&Arc::new(Packet { id: 47, payload }));
        });
    }

    fn visit_recipients(&self, global: bool, except: Option<i32>, deliver: impl Fn(Pose, &Inbox)) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let mut joining = Vec::new();
        let roster = peers.lock().unwrap();
        let source = except.and_then(|id| roster.get(&id).map(|p| (id, &p.visibility)));
        for (&id, peer) in roster.iter() {
            if Some(id) == except
                || source
                    .is_some_and(|(sender, visibility)| !peer.visibility.sees(sender, visibility))
                || (!global && self.dimension.is_some_and(|dim| dim != peer.dimension))
            {
                continue;
            }
            if let Some((pose, _)) = peer.pose {
                deliver(pose, &peer.effects);
            } else if peer.mob_active {
                // Position acknowledged and terrain loaded. An interaction
                // can run before the first repeating entity tick publishes it.
                joining.push((
                    peer.staged.clone(),
                    peer.entity.clone(),
                    peer.effects.clone(),
                ));
            }
        }
        drop(roster);
        // The publisher takes staged before roster, so release the roster
        // before checking the confirmed pose. Only this login's attached
        // entity can receive the sound. A pending transfer suppresses it.
        for (staged, entity, inbox) in joining {
            let Some(staged) = staged.upgrade() else {
                continue;
            };
            let staged = staged.lock().unwrap();
            if let Some(player) = staged.as_ref() {
                entity.while_attached(player.pose.chunk(), || deliver(player.pose, &inbox));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_sound_after_login_uses_only_ready_attached_players() {
        let dir = tempfile::tempdir().unwrap();
        let (world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
        let roster = Roster::default();
        let profile = Profile {
            name: "Barrel".into(),
            id: [1; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile).unwrap().unwrap();
        // Freeze the roster immediately before the first pose publication.
        // Keep the login's real entity handle, staged pose and effect inbox.
        let peers = Arc::new(Mutex::new(roster.peers.lock().unwrap().clone()));
        let recipients = PlayerEntities {
            limits: roster.limits.clone(),
            peers: Arc::downgrade(&peers),
            tab_roster: Arc::downgrade(&roster.tab_roster),
            dimension: Some(world.dimension()),
        };
        let sound_count = |origin, except| {
            let packet = Packet {
                id: sound::SOUND,
                payload: vec![],
            };
            recipients.broadcast_except(origin, 16., packet, except);
            slot.effects.drain(true).unwrap().len()
        };
        let mut pose = world.spawn();
        let stage = |p| {
            slot.stage(
                p,
                Default::default(),
                GameMode::Creative,
                Metadata::default(),
            )
        };
        stage(pose);
        assert_eq!(sound_count(pose.pos, None), 0);
        peers.lock().unwrap().get_mut(&slot.id).unwrap().mob_active = true;
        assert_eq!(sound_count(pose.pos, Some(slot.id)), 0);
        assert_eq!(sound_count(pose.pos, None), 1);
        let [x, y, z] = pose.pos;
        let particles = |dy: f64| {
            let particle = Packet {
                id: PlayerEntities::LEVEL_PARTICLES,
                payload: vec![],
            };
            recipients.broadcast([x, y + dy, z], 32., particle);
            slot.effects.drain(false).unwrap().len()
        };
        assert_eq!(particles(32.), 1);
        assert_eq!(particles(-31.5), 0);
        assert_eq!(sound_count([x, y + 16., z], None), 0);
        pose.pos[0] += 16.;
        stage(pose);
        assert_eq!(sound_count(pose.pos, None), 0);
        drop((peers, slot));
        executor.shutdown().unwrap();
    }

    #[test]
    fn audio_can_precede_screen_open_while_block_events_wait_and_backlog_is_bounded()
    -> io::Result<()> {
        let queue = Inbox::default();
        let event = |id| {
            Arc::new(Packet {
                id,
                payload: vec![],
            })
        };
        queue.send(&event(7));
        queue.send(&event(sound::SOUND));
        assert_eq!(queue.drain(true).unwrap(), [event(sound::SOUND)]);
        assert_eq!(queue.drain(false).unwrap(), [event(7)]);
        for id in 0..CAPACITY * 4 {
            queue.send(&event(id as u32));
        }
        assert_eq!(queue.0.lock().unwrap().len(), CAPACITY);
        assert!(
            queue
                .drain(false)?
                .iter()
                .map(|packet| packet.id)
                .eq(0..CAPACITY as u32)
        );
        queue.send(&event(7));
        assert_eq!(queue.drain(false)?, [event(7)]);
        Ok(())
    }

    #[test]
    fn block_entity_backlog_requests_a_snapshot_instead_of_sending_a_partial_pair() {
        let inbox = Arc::new(Inbox::default());
        let receiver = Receiver(RefCell::new(inbox.clone()));
        let block = Arc::new(Packet {
            id: 8,
            payload: vec![],
        });
        let entity = Arc::new(Packet {
            id: 6,
            payload: vec![],
        });
        for _ in 0..CAPACITY - 1 {
            inbox.send_blocks(std::slice::from_ref(&entity));
        }
        inbox.send_blocks(&[block.clone(), entity.clone()]);
        assert_eq!(receiver.block_updates(), (vec![], true));
        inbox.send_blocks(&[block.clone(), entity.clone()]);
        assert_eq!(receiver.block_updates(), (vec![block, entity], false));
    }
}
