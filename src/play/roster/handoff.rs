//! Commit the paused dispatcher before changing the shared player list.
//! The caller keeps the detach guard until its session and view are ready.
use super::*;
use crate::entity::DetachedEntity;

/// A global score holder can live on any scheduler. Capture its owner
/// together with its login, and revalidate after the location task runs.
#[derive(Clone)]
pub(in crate::play) struct BoardMember {
    pub entity: EntityHandle,
    players: PlayerEntities,
    world: Weak<TickWorld>,
    revision: u64,
}

impl Roster {
    pub(super) fn board_member(&self, peer: &Peer) -> (String, BoardMember) {
        let member = BoardMember {
            entity: peer.entity.clone(),
            players: self.entities(),
            world: peer.live.clone(),
            revision: peer.owner_revision,
        };
        (peer.profile.name.clone(), member)
    }
}

impl BoardMember {
    pub(in crate::play) fn local(&self, world: &TickWorld, chunk: ChunkPos) -> bool {
        std::ptr::eq(self.world.as_ptr(), world)
            && self
                .players
                .current_owner(self.entity.id() as i32, self.revision)
            && world.owns(chunk)
    }

    pub(in crate::play) fn on_owner<T: Send + 'static>(
        &self,
        chunk: ChunkPos,
        action: impl FnOnce(&TickWorld) -> T + Send + 'static,
    ) -> io::Result<Option<T>> {
        let Some(world) = self.world.upgrade() else {
            return Ok(None);
        };
        let member = self.clone();
        let owner = world.clone();
        Slot::on_region(&world, chunk, move || {
            if !member.local(&owner, chunk) || member.entity.while_attached(chunk, || ()).is_none()
            {
                return None;
            }
            Some(action(&owner))
        })
    }
}

impl Slot {
    pub(in crate::play) fn attach_persistent_data(
        &self,
        data: Arc<Mutex<crate::auxiliary::PersistentData>>,
    ) {
        self.roster
            .peers
            .lock()
            .unwrap()
            .get_mut(&self.id)
            .unwrap()
            .persistent_data = Some(data);
    }

    pub(in crate::play) fn team_target(&self) -> (String, BoardMember) {
        let peers = self.roster.peers.lock().unwrap();
        self.roster.board_member(&peers[&self.id])
    }
}

impl PlayerEntities {
    pub fn plugin_persistent_data(
        &self,
        id: i32,
        replacement: Option<crate::nbt::Compound>,
    ) -> Result<crate::nbt::Compound, crate::play::PluginBlockError> {
        use crate::play::PluginBlockError::{Unavailable, WrongOwner};

        let peers = self.peers.upgrade().ok_or(Unavailable)?;
        let data = self
            .peer(&peers.lock().unwrap(), id)
            .and_then(|peer| peer.persistent_data.clone())
            .ok_or(Unavailable)?;
        if replacement.is_some() && !self.owns_entity(id) {
            return Err(WrongOwner);
        }
        let mut data = data.lock().unwrap();
        if let Some(replacement) = replacement {
            data.replace(replacement);
            return Ok(crate::nbt::Compound::new());
        }
        Ok(data.snapshot())
    }

    pub(in crate::play) fn dimension_population(
        &self,
        dimension: &str,
    ) -> (bool, bool) {
        let Some(peers) = self.peers.upgrade() else {
            return (false, false);
        };
        let peers = peers.lock().unwrap();
        let mut joining = false;
        let mut present = false;
        for peer in peers.values().filter(|peer| &*peer.dimension_key == dimension) {
            joining |= peer.joining;
            present |= !peer.joining;
        }
        (joining, present)
    }

    /// Also available during join, before the first pose is published.
    pub fn dimension(&self, id: i32) -> Option<BuiltinDimension> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        Some(self.peer(&peers, id)?.dimension)
    }

    pub fn dimension_key(&self, id: i32) -> Option<Arc<str>> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        Some(self.peer(&peers, id)?.dimension_key.clone())
    }

    /// Entity ownership follows this login's scheduler across handoffs. A
    /// detached entity does not belong to either world. A quitting player
    /// remains attached during the synchronous quit callback.
    pub fn owns_entity(&self, id: i32) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let (entity, live, revision) = {
            let peers = peers.lock().unwrap();
            let Some(peer) = self.peer(&peers, id) else {
                return false;
            };
            (peer.entity.clone(), peer.live.clone(), peer.owner_revision)
        };
        let Some(world) = live.upgrade() else {
            return false;
        };
        // Never take the entity queue lock under the shared roster lock.
        entity
            .attached_chunk()
            .is_some_and(|chunk| world.owns(chunk))
            && self
                .peer(&peers.lock().unwrap(), id)
                .is_some_and(|peer| peer.owner_revision == revision)
    }

    pub(super) fn current_owner(&self, id: i32, revision: u64) -> bool {
        self.peers.upgrade().is_some_and(|peers| {
            self.peer(&peers.lock().unwrap(), id)
                .is_some_and(|peer| peer.owner_revision == revision && !peer.quitting)
        })
    }
}

impl Staged {
    pub(super) fn in_view(&self, players: &PlayerEntities) -> Option<&Self> {
        players
            .dimension_key
            .as_deref()
            .is_none_or(|key| key == &*self.dimension_key)
            .then_some(self)
    }
}

impl Slot {
    /// A rejected transfer leaves the source dispatcher intact. To roll back
    /// an accepted transfer, hand the same guard back before releasing it.
    pub(in crate::play) fn handoff(
        &self,
        detached: &DetachedEntity,
        destination: &World,
        pose: Pose,
    ) -> io::Result<()> {
        if self.entity.id() != detached.id()
            || self.quit.get().is_some()
            || !game::allowed(pose.pos)
            || !pose.rotation.into_iter().all(f32::is_finite)
        {
            return Err(invalid("invalid player handoff"));
        }
        let _arrival = destination
            .mount
            .arrive()
            .ok_or_else(|| invalid("destination world is unloading"))?;
        // Never wait for an owner while holding the staging or roster lock.
        let region =
            self.live
                .borrow()
                .handoff_player(&destination.live, detached, pose.chunk())?;
        self.live.replace(destination.live.clone());
        self.dimension.set(destination.dimension());
        self.dimension_key.replace(Arc::from(destination.dimension_key()));
        self.combat
            .set(!destination.visuals.dont_track_players_in_entity_tracking);
        self.mob_active.set(false);
        self.last_knockback.set([0.; 3]);

        // The persistent publisher takes the same pair in this order.
        // Only Slot::drop removes the peer. Keep its identity, chat, command
        // and latency channels intact while invalidating spatial work.
        let mut staged = self.staged.lock().unwrap();
        let mut peers = self.roster.peers.lock().unwrap();
        let peer = peers.get_mut(&self.id).expect("live player slot");
        self.invalidate_hits(peer);
        peer.mob_active = false;
        peer.owner_revision = peer.owner_revision.wrapping_add(1);
        peer.live = Arc::downgrade(&destination.live);
        peer.dimension = self.dimension();
        peer.dimension_key = self.dimension_key.borrow().clone();
        peer.ender = peer
            .ender
            .as_ref()
            .and_then(|access| access.rebind(destination));
        peer.effects = Arc::default();
        self.effects.0.replace(peer.effects.clone());
        if let Some(next) = staged.as_mut() {
            next.dimension = peer.dimension;
            next.dimension_key = peer.dimension_key.clone();
            next.pose = pose;
            next.body_revision = next.body_revision.wrapping_add(1);
            peer.body_revision = next.body_revision;
        }
        if peer.pose.is_some() {
            peer.pose = Some((pose, region));
        }
        while self.notifications.try_recv().is_ok() {}
        while self.mob_strikes.try_recv().is_ok() {}
        while self.thrown_impacts.try_recv().is_ok() {}
        // Ender pearls follow this login across levels. Their mailbox
        // records the impact dimension and discards on death separately.
        while self.splashes.try_recv().is_ok() {}
        while self.block_lifts.try_recv().is_ok() {}
        Ok(())
    }
}

#[test]
fn player_handoff_rebinds_spawn_callbacks_and_keeps_the_login() -> io::Result<()> {
    use crate::player_data::RespawnConfig;
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let (a, source) = World::open(first.path(), TickRate::new(100.).unwrap())?;
    let (b, destination) = World::open(second.path(), TickRate::new(100.).unwrap())?;
    let (tx, rx) = mpsc::channel();
    let scheduler = b.live.clone();
    let roster = Roster {
        controls: Some(Arc::new(move |_, event| {
            assert!(matches!(event, PlayerControl::SetSpawn { .. }));
            tx.send(scheduler.owns(CENTER)).unwrap();
            ControlReply::default()
        })),
        ..Roster::default()
    };
    let profile = Profile {
        id: [5; 16],
        name: "Visitor".into(),
        properties: Vec::new(),
    };
    let slot = roster.reserve(&a, &profile)?.unwrap();
    let players = roster.entities();
    let handle = players.get(profile.id).unwrap();
    let owns = |world: &World| {
        let players = players.clone();
        let id = slot.id;
        slot.on_owner(&world.live, move || players.owns_entity(id))
    };
    assert_eq!(players.dimension(slot.id), Some(a.dimension()));
    assert!(owns(&a)?);
    let (tx, events) = mpsc::channel();
    let scheduler = b.live.clone();
    let listener: PlayerEvents = Arc::new(move |event| {
        tx.send((event.kind, scheduler.owns(event.chunk))).unwrap();
    });
    slot.join(&a, &listener)?;
    let paused = slot.detach_for_respawn(&a.live)?;
    assert!(!owns(&a)?);
    players.plugin_messages(slot.id, vec!["retained".into()]);
    let pose = Pose {
        pos: [43., 65., 45.],
        ..Default::default()
    };
    slot.stage(
        Pose::default(),
        Default::default(),
        GameMode::Survival,
        Metadata::default(),
    );
    slot.handoff(&paused, &b, pose)?;
    assert!(!players.current_owner(slot.id, 0));
    assert!(players.current_owner(slot.id, 1));
    assert_eq!(players.state(slot.id).unwrap().location.pos, pose.pos);
    assert_eq!(players.state(slot.id).unwrap().dimension, b.dimension());
    assert!(!owns(&b)?);
    assert_eq!(handle.attached_chunk(), None);
    assert_eq!(slot.inbox.try_recv().unwrap(), "retained");
    drop(paused);
    assert_eq!(handle.attached_chunk(), Some(CENTER));
    assert!(owns(&b)?);
    assert_eq!(handle.id(), slot.entity_handle().id());
    assert!(slot.on_owner(&a.live, || ()).is_err());
    let point = RespawnConfig {
        dimension: a.dimension().id().into(),
        pos: [2, 64, 5],
        rotation: [0.; 2],
        forced: true,
    };
    assert_eq!(
        roster.set_spawnpoint(&a.live, Some(slot.id), "@s", point.clone())?,
        ["Visitor"]
    );
    assert!(rx.try_recv().unwrap());
    let mut saved = None;
    slot.receive_spawnpoint(&mut saved, false);
    assert_eq!(saved, Some(point));
    drop(slot);
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [
            (PlayerEventKind::Join, false),
            (PlayerEventKind::Quit, true)
        ]
    );
    source.shutdown().unwrap();
    destination.shutdown().unwrap();
    Ok(())
}
