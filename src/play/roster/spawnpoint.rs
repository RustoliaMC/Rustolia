//! A login shares its current spawn point with owner callbacks. The
//! connection snapshots it before resolving a respawn or saving the player.
use super::*;
use crate::play::PluginBlockError::Unavailable;
use crate::player_data::RespawnConfig;

#[derive(Default)]
pub(super) struct Mailbox {
    point: Option<RespawnConfig>,
    notices: u8,
    closed: bool,
}

impl Mailbox {
    fn replace(&mut self, point: Option<RespawnConfig>) -> bool {
        if self.closed {
            return false;
        }
        self.point = point;
        true
    }

    fn snapshot(&mut self, closing: bool) -> Option<RespawnConfig> {
        self.closed |= closing;
        self.point.clone()
    }
}

#[derive(Default)]
struct Batch {
    visited: bool,
    names: Vec<String>,
}

impl Slot {
    pub(in crate::play) fn publish_spawnpoint(&self, point: Option<RespawnConfig>) {
        self.spawnpoint_writer()(point);
    }

    pub(in crate::play) fn spawnpoint_writer(&self) -> impl FnOnce(Option<RespawnConfig>) + use<> {
        let spawnpoint = self.spawnpoint.clone();
        move |point| {
            spawnpoint.lock().unwrap().replace(point);
        }
    }

    pub(in crate::play) fn take_spawn_notices(&self) -> u8 {
        std::mem::take(&mut self.spawnpoint.lock().unwrap().notices)
    }

    pub(in crate::play) fn receive_spawnpoint(
        &self,
        saved: &mut Option<RespawnConfig>,
        closing: bool,
    ) {
        *saved = self.spawnpoint.lock().unwrap().snapshot(closing);
    }
}

impl PlayerEntities {
    fn plugin_spawnpoint(&self, id: i32) -> Result<Arc<Mutex<Mailbox>>, PluginBlockError> {
        self.check_plugin_owner(id)?;
        let peers = self.peers.upgrade().ok_or(Unavailable)?;
        let peers = peers.lock().unwrap();
        Ok(self.peer(&peers, id).ok_or(Unavailable)?.spawnpoint.clone())
    }

    pub fn plugin_respawn_config(
        &self,
        id: i32,
    ) -> Result<Option<RespawnConfig>, PluginBlockError> {
        Ok(self.plugin_spawnpoint(id)?.lock().unwrap().point.clone())
    }

    pub fn plugin_set_respawn_config(
        &self,
        id: i32,
        point: Option<RespawnConfig>,
    ) -> Result<(), PluginBlockError> {
        let mailbox = self.plugin_spawnpoint(id)?;
        if mailbox.lock().unwrap().replace(point) {
            Ok(())
        } else {
            Err(Unavailable)
        }
    }
}

// Like the original command, an event edit may set a remote point. No
// chunk is loaded or inspected until the player actually tries to respawn.
fn valid(point: &RespawnConfig) -> bool {
    let [x, y, z] = point.pos;
    (-30_000_000..30_000_000).contains(&x)
        && (-20_000_000..20_000_000).contains(&y)
        && (-30_000_000..30_000_000).contains(&z)
        && (-180.0..=180.0).contains(&point.rotation[0])
        && (-90.0..=90.0).contains(&point.rotation[1])
}

impl Roster {
    #[cfg(test)]
    pub(in crate::play) fn set_spawnpoint(
        &self,
        live: &TickWorld,
        sender: Option<i32>,
        selector: &str,
        point: RespawnConfig,
    ) -> io::Result<Vec<String>> {
        self.set_matching_spawnpoint(live, sender, point, &[], |id, profile| match selector {
            "@s" => Some(id) == sender,
            "@a" => true,
            name => name.eq_ignore_ascii_case(&profile.name),
        })
    }

    pub(in crate::play) fn set_selected_spawnpoint(
        &self,
        live: &TickWorld,
        sender: Option<i32>,
        selected: &[crate::play::game::command::targets::Target],
        point: RespawnConfig,
        worlds: Option<&crate::play::dimensions::Worlds>,
    ) -> io::Result<Vec<String>> {
        let ids: std::collections::HashSet<_> = selected
            .iter()
            .map(|t| (t.actor.id, t.actor.uuid))
            .collect();
        let mounted: Vec<_> = worlds
            .into_iter()
            .flat_map(crate::play::dimensions::Worlds::active_levels)
            .map(|level| level.world.clone())
            .collect();
        self.set_matching_spawnpoint(live, sender, point, &mounted, |id, profile| {
            ids.contains(&(id, profile.id))
        })
    }

    fn set_matching_spawnpoint(
        &self,
        live: &TickWorld,
        sender: Option<i32>,
        point: RespawnConfig,
        mounted: &[Arc<World>],
        matches: impl Fn(i32, &Profile) -> bool,
    ) -> io::Result<Vec<String>> {
        if live.on_tick_owner() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "cannot wait for spawn targets on a tick owner",
            ));
        }
        let targets: Vec<_> = self
            .peers
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, peer)| {
                let own = Some(**id) == sender;
                peer.kick.get().is_none()
                    && (own || peer.pose.is_some())
                    && matches(**id, &peer.profile)
            })
            .map(|(&id, peer)| {
                (
                    id,
                    peer.profile.name.clone(),
                    peer.live.clone(),
                    peer.owner_revision,
                    peer.entity.clone(),
                    peer.spawnpoint.clone(),
                )
            })
            .collect();
        if targets.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "No player was found",
            ));
        }

        // Submit the whole selection before waiting. Disconnecting the
        // last sender completes the batch even if a task is dropped.
        let accepted = Arc::new(Mutex::new(Some(Batch::default())));
        let mut pending = Vec::new();
        let (done, receipt) = mpsc::channel::<()>();
        // SetSpawnCommand uses the command source's dimension for the
        // saved point, but runs each PlayerSetSpawnEvent on its target.
        for (id, name, owner, revision, entity, mailbox) in targets {
            let Some(live) = owner.upgrade() else {
                continue;
            };
            let Some(chunk) = entity.attached_chunk() else {
                continue;
            };
            let point = point.clone();
            let mounted = mounted.to_vec();
            let done = done.clone();
            let accepted = accepted.clone();
            let controls = self.controls.clone();
            let players = self.entities();
            let queued = live.queue_or_execute(chunk, Priority::Normal, move || {
                let _done = done;
                // A plugin may query this same entity, roster or location.
                // Never retain any of these locks across listener dispatch.
                // An old location task can still be queued after this login
                // moved to the same coordinates in a different dimension.
                if !players.current_owner(id, revision)
                    || entity.while_attached(chunk, || ()).is_none()
                    || accepted.lock().unwrap().is_none()
                    || mailbox.lock().unwrap().closed
                {
                    return;
                }
                let reply = controls.map_or_else(ControlReply::default, |provider| {
                    provider(
                        id,
                        PlayerControl::SetSpawn {
                            point: point.clone(),
                            cause: SpawnChangeCause::Command,
                            notify: false,
                        },
                    )
                });
                let visited = entity.while_attached(chunk, || {
                    let mut batch = accepted.lock().unwrap();
                    let Some(batch) = batch.as_mut() else {
                        return false;
                    };
                    let mut pending = mailbox.lock().unwrap();
                    if pending.closed {
                        return false;
                    }
                    batch.visited = true;
                    if !reply.cancelled
                        && reply
                            .spawn
                            .as_ref()
                            .is_none_or(|edited| {
                                valid(edited)
                                    && (edited.dimension == point.dimension
                                        || mounted.iter().any(|world| {
                                            world.mount.is_active()
                                                && world.matches_dimension_key(&edited.dimension)
                                        }))
                            })
                    {
                        pending.replace(reply.spawn.or(Some(point)));
                        if reply.spawn_notify == Some(true) {
                            pending.notices = pending.notices.saturating_add(1);
                        }
                        batch.names.push(name);
                    }
                    true
                });
                if visited == Some(true) {
                    players.plugin_messages(id, reply.messages);
                }
            });
            if let Ok(Some(task)) = queued {
                pending.push(task);
            }
        }
        drop(done);
        let timed_out = matches!(
            receipt.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        // Close before cancellation. Even an already claimed callback
        // cannot change a player's spawn after we have returned a count.
        let batch = accepted.lock().unwrap().take().unwrap();
        if timed_out {
            for task in pending {
                task.cancel();
            }
        }
        if !batch.visited {
            return Err(io::Error::other("No selected player was available"));
        }
        // SetSpawnCommand tracks only successes. With no onZero handler
        // CommandResponseTracker sends the plural form with a count of 0.
        Ok(batch.names)
    }
}

#[test]
fn spawnpoint_snapshot_keeps_clears_and_seals_the_login() {
    let mut mailbox = Mailbox::default();
    let point = RespawnConfig {
        dimension: "minecraft:the_end".into(),
        pos: [-33, 80, 19],
        rotation: [-125., 30.],
        forced: true,
    };

    assert!(mailbox.replace(Some(point.clone())));
    assert_eq!(mailbox.snapshot(false), Some(point.clone()));
    assert_eq!(mailbox.snapshot(false), Some(point.clone()));
    assert!(mailbox.replace(None));
    assert_eq!(mailbox.snapshot(true), None);
    assert!(!mailbox.replace(Some(point)));
    assert_eq!(mailbox.snapshot(false), None);
}
