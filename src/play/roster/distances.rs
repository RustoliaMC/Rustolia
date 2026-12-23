use super::*;
use crate::play::PluginBlockError;
use crate::play::world::distances::{Radius, Requested};
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU32, Ordering};

// Per-login settings stay attached to the player across scheduler handoffs.
// Only its connection updates applied radii, after sending the packets.
pub(super) struct Distances {
    client: AtomicI8,
    requested: Requested,
    applied: AtomicU32,
    spectator: AtomicBool,
    affects_spawning: AtomicBool,
}

impl Distances {
    pub(super) fn new(world: &World) -> Self {
        let [view, send, tick] = world.player_distances([-1; 3], None);
        Self {
            client: AtomicI8::new(2), // ClientInformation.createDefault
            requested: Requested::new(-1, -1, -1),
            applied: AtomicU32::new(u32::from_le_bytes([view, send, tick, 0])),
            spectator: AtomicBool::new(false),
            affects_spawning: AtomicBool::new(true),
        }
    }

    pub(super) fn applied(&self) -> [u8; 4] {
        self.applied.load(Ordering::Relaxed).to_le_bytes()
    }
}

impl Slot {
    pub(in crate::play) fn spectator_view(&self) -> bool {
        self.distances.spectator.load(Ordering::Relaxed)
    }

    pub(in crate::play) fn set_loading_mode(&self, mode: GameMode) {
        let spectator = mode == GameMode::Spectator;
        if spectator != self.spectator_view() {
            self.distances.spectator.store(spectator, Ordering::Relaxed);
        }
    }

    pub(in crate::play) fn can_generate(&self, world: &World) -> bool {
        !self.distances.spectator.load(Ordering::Relaxed)
            || world
                .time
                .as_ref()
                .is_none_or(|level| level.rules().spectators_generate_chunks)
    }

    pub(in crate::play) fn set_client_view_distance(&self, radius: i8) {
        self.distances.client.store(radius, Ordering::Relaxed);
    }

    pub(in crate::play) fn distances_for(&self, world: &World, auto: bool) -> [u8; 3] {
        world.player_distances(
            self.distances.requested.read(),
            auto.then(|| self.distances.client.load(Ordering::Relaxed)),
        )
    }

    pub(in crate::play) fn simulation_distance(&self, world: &World) -> u8 {
        self.distances_for(world, false)[2]
    }

    pub(in crate::play) fn publish_distances(&self, view: u8, send: u8, tick: u8) {
        let applied = u32::from_le_bytes([view, send, tick, 0]);
        if self.distances.applied.load(Ordering::Relaxed) != applied {
            self.distances.applied.store(applied, Ordering::Relaxed);
        }
    }
}

impl PlayerEntities {
    pub(in crate::play) fn spawn_targets(&self) -> (Vec<crate::mobs::Target>, Vec<[u8; 4]>) {
        let Some(players) = self.peers.upgrade() else {
            return Default::default();
        };
        self.iter(&players.lock().unwrap())
            .filter(|(_, peer)| peer.distances.affects_spawning.load(Ordering::Acquire))
            .filter_map(|(&id, peer)| Some((peer.mob_target(id)?, peer.distances.applied())))
            .unzip()
    }

    pub fn affects_spawning(&self, id: i32) -> Option<bool> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        Some(self.peer(&peers, id)?.distances.affects_spawning.load(Ordering::Acquire))
    }

    pub fn set_affects_spawning(&self, id: i32, value: bool) -> Result<(), PluginBlockError> {
        self.check_plugin_owner(id)?;
        let peers = self.peers.upgrade().ok_or(PluginBlockError::Unavailable)?;
        let peers = peers.lock().map_err(|_| PluginBlockError::Unavailable)?;
        let peer = self.peer(&peers, id).ok_or(PluginBlockError::Unavailable)?;
        peer.distances.affects_spawning.store(value, Ordering::Release);
        Ok(())
    }

    /// Last applied view, send and tick radii, followed by the client's request.
    pub fn view_distances(&self, id: i32) -> Option<([u8; 3], i8)> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().ok()?;
        let d = &self.peer(&peers, id)?.distances;
        let [view, send, tick, _] = d.applied();
        Some(([view, send, tick], d.client.load(Ordering::Relaxed)))
    }

    /// A value of -1 restores inheritance, including after a dimension change.
    pub fn set_view_distance(&self, id: i32, distance: i32) -> bool {
        self.set_distance(id, Radius::View, distance)
    }

    pub fn set_send_view_distance(&self, id: i32, distance: i32) -> bool {
        self.set_distance(id, Radius::Send, distance)
    }

    pub fn set_simulation_distance(&self, id: i32, distance: i32) -> bool {
        self.set_distance(id, Radius::Simulation, distance)
    }

    fn set_distance(&self, id: i32, field: Radius, distance: i32) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        self.peer(&peers.lock().unwrap(), id)
            .is_some_and(|peer| peer.distances.requested.set(field, distance, true))
    }
}

#[test]
fn spawning_eligibility_changes_targets_on_the_player_owner() -> io::Result<()> {
    use crate::play::PluginBlockError::WrongOwner;
    use crate::queue::{Priority, QueueKind};

    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), TickRate::default())?;
    let center = world.spawn().chunk();
    let (view, _) = world.watch(center)?;
    let roster = Roster::default();
    let slot = roster.reserve(&world, &Profile {
        name: "Spawner".into(),
        id: [9; 16],
        properties: Vec::new(),
    })?.unwrap();
    let id = slot.id;
    {
        let mut peers = roster.peers.lock().unwrap();
        let peer = peers.get_mut(&id).unwrap();
        peer.pose = Some((Pose::default(), 1));
        peer.mode = GameMode::Survival;
    }
    slot.set_mob_active(true);
    let players = roster.entities();
    assert_eq!(players.spawn_targets().0.len(), 1);
    assert_eq!(players.set_affects_spawning(id, false), Err(WrongOwner));
    let (send, receive) = mpsc::channel();
    world.live.queue_task(center, QueueKind::Chunk, Priority::Normal, move || {
        let result = (
            players.set_affects_spawning(id, false),
            players.affects_spawning(id),
            players.spawn_targets().0.len(),
            players.mob_targets().len(),
        );
        let _ = send.send(result);
    }).map_err(io::Error::other)?;
    assert_eq!(receive.recv_timeout(Duration::from_secs(5)).map_err(io::Error::other)?,
        (Ok(()), Some(false), 0, 1));
    drop((slot, view));
    executor.shutdown().unwrap();
    Ok(())
}
