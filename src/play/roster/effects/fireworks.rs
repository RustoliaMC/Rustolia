//! Capture victims on the impact owner, then deliver each hit to the
//! connection that owns that player's damage cooldown and Bukkit callbacks.
use super::*;
use crate::play::roster::splash::Shooter;
use std::sync::atomic::{AtomicU64, Ordering};

pub(in crate::play) struct FireworkHit {
    pub owner: Option<Arc<Shooter>>,
    pub source: Arc<FireworkSource>,
    pub damage: f32,
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl Receiver {
    pub(in crate::play) fn firework_hits(
        &self,
    ) -> io::Result<impl Iterator<Item = FireworkHit> + use<>> {
        let inbox = self.0.borrow();
        let mut hits = inbox.1.fireworks.lock().unwrap();
        Ok(std::mem::take(&mut *hits)
            .into_iter()
            .filter(|hit| hit.life.load(Ordering::Acquire) == hit.epoch))
    }
}

impl PlayerEntities {
    pub(in crate::play) fn active_boosts(
        &self,
    ) -> Vec<(i32, [u8; 16], Arc<[crate::play::game::boost::Rocket]>)> {
        let Some(players) = self.peers.upgrade() else {
            return Vec::new();
        };
        let peers = players.lock().unwrap();
        self.iter(&peers)
            .filter(|(_, peer)| !peer.quitting)
            .filter_map(|(&id, peer)| Some((id, peer.profile.id, peer.rockets.clone()?)))
            .collect()
    }

    pub(in crate::play) fn firework_hits(
        &self,
        live: &TickWorld,
        owner: i32,
        source: FireworkSource,
        attached: Option<(i32, f32)>,
        mut damage: impl FnMut([f64; 3], f64) -> Option<f32>,
    ) -> Option<Arc<Shooter>> {
        let players = self.peers.upgrade()?;
        let region = live.owner(source.pose.chunk())?;
        let (owner, targets) = {
            let peers = players.lock().unwrap();
            let owner = self
                .peer(&peers, owner)
                .filter(|p| p.profile.id == source.shooter_uuid)
                .map(|shooter| {
                    Arc::new(Shooter {
                        id: owner,
                        uuid: shooter.profile.id,
                        name: shooter.profile.name.clone(),
                    })
                });
            let targets = self
                .iter(&peers)
                .filter_map(|(&id, peer)| {
                    let (pose, at) = peer.pose?;
                    if (source.attached
                        && attached.is_none()
                        && peer.profile.id == source.shooter_uuid)
                        || at != region
                        || !peer.mob_active
                        || peer.quitting
                        || peer.kick.get().is_some()
                        || !matches!(peer.mode, GameMode::Survival | GameMode::Adventure)
                    {
                        return None;
                    }
                    let height = peer.metadata.geometry().body([0.; 3]).max[1];
                    Some((
                        id,
                        peer.entity.clone(),
                        peer.effects.clone(),
                        peer.hit_epoch.clone(),
                        peer.hit_epoch.load(Ordering::Acquire),
                        pose.pos,
                        height,
                    ))
                })
                .collect::<Vec<_>>();
            (owner, targets)
        };
        // No roster lock is held across ownership and collision checks.
        let source = Arc::new(source);
        for (id, entity, inbox, life, epoch, pos, height) in targets {
            if entity.is_retired() || !entity.attached_chunk().is_some_and(|p| live.owns(p)) {
                continue;
            }
            let Some(damage) = attached
                .filter(|(target, _)| *target == id)
                .map(|(_, amount)| amount)
                .or_else(|| damage(pos, height))
            else {
                continue;
            };
            let mut pending = inbox.1.fireworks.lock().unwrap();
            if impact_room(&pending, "firework damage") {
                pending.push(FireworkHit {
                    owner: owner.clone(),
                    source: source.clone(),
                    damage,
                    life,
                    epoch,
                });
            }
        }
        owner
    }
}
