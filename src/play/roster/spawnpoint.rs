//! Keep only the latest command for this login. The connection drains it
//! before checking a bed, resolving a respawn or taking a player snapshot.
use super::*;
use crate::player_data::RespawnConfig;

#[derive(Default)]
pub(super) struct Mailbox {
    point: Option<RespawnConfig>,
    notices: u8,
    closed: bool,
}

#[derive(Default)]
struct Batch {
    visited: bool,
    names: Vec<String>,
}

impl Slot {
    pub(in crate::play) fn take_spawn_notices(&self) -> u8 {
        std::mem::take(&mut self.spawnpoint.lock().unwrap().notices)
    }

    pub(in crate::play) fn receive_spawnpoint(
        &self,
        saved: &mut Option<RespawnConfig>,
        closing: bool,
    ) {
        let mut pending = self.spawnpoint.lock().unwrap();
        pending.closed |= closing;
        if let Some(point) = pending.point.take() {
            *saved = Some(point);
        }
    }
}

// Like the original command, an event edit may set a remote point. No
// chunk is loaded or inspected until the player actually tries to respawn.
fn valid(point: &RespawnConfig, dimension: &str) -> bool {
    let [x, y, z] = point.pos;
    point.dimension == dimension
        && (-30_000_000..30_000_000).contains(&x)
        && (-20_000_000..20_000_000).contains(&y)
        && (-30_000_000..30_000_000).contains(&z)
        && (-180.0..=180.0).contains(&point.rotation[0])
        && (-90.0..=90.0).contains(&point.rotation[1])
}

impl Roster {
    pub(in crate::play) fn set_spawnpoint(
        &self,
        live: &TickWorld,
        sender: Option<i32>,
        selector: &str,
        point: RespawnConfig,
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
                    && match selector {
                        "@s" => own,
                        "@a" => true,
                        name => name.eq_ignore_ascii_case(&peer.profile.name),
                    }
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
                            .is_none_or(|edited| valid(edited, &point.dimension))
                    {
                        pending.point = reply.spawn.or(Some(point));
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
