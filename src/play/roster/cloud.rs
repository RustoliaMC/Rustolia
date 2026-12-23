//! AreaEffectCloud.serverTick collects all recipients before its event or any
//! radius-on-use change. Deliver only on the cloud's current region owner.
use super::*;
use crate::brewing::Effect;
use crate::effects::cloud::{Cloud, contact};
use std::sync::atomic::Ordering;

fn owner(live: &TickWorld, [x, _, z]: [f64; 3]) -> Option<RegionId> {
    let chunk = ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
    if !live.owns(chunk) {
        return None;
    }
    live.owner(chunk)
}

fn active(peer: &Peer, region: RegionId) -> Option<Pose> {
    let (pose, at) = peer.pose?;
    (at == region
        && peer.mob_active
        && peer.mode != GameMode::Spectator
        && peer.kick.get().is_none())
    .then_some(pose)
}

fn attached(entity: &EntityHandle, live: &TickWorld) -> bool {
    !entity.is_retired()
        && entity
            .attached_chunk()
            .is_some_and(|chunk| live.owns(chunk))
}

impl PlayerEntities {
    // A cloud can outlive the original login. Resolve its saved UUID rather
    // than relying on the throwing player's old, session-local network ID.
    pub(in crate::play) fn cloud_shooter(
        &self,
        shooter: [u8; 16],
        live: &TickWorld,
    ) -> Option<i32> {
        if shooter == [0; 16] {
            return None;
        }
        let id = {
            let players = self.peers.upgrade()?;
            let peers = players.lock().ok()?;
            self.iter(&peers)
                .find_map(|(&id, peer)| (peer.profile.id == shooter).then_some(id))?
        };
        (self.shot_player(id, live) == Some(shooter)).then_some(id)
    }

    pub(in crate::play) fn cloud_candidates(
        &self,
        live: &TickWorld,
        cloud: &Cloud,
        point: [f64; 3],
    ) -> Vec<i32> {
        let (Some(players), Some(region)) = (self.peers.upgrade(), owner(live, point)) else {
            return Vec::new();
        };
        if cloud.waiting {
            return Vec::new();
        }
        // Check attachment outside the roster lock, as for thrown splashes.
        let targets: Vec<_> = self
            .iter(&players.lock().unwrap())
            .filter_map(|(&id, peer)| {
                let pose = active(peer, region)?;
                cloud
                    .eligible(id, point, peer.metadata.geometry().body(pose.pos), pose.pos)
                    .then(|| (id, peer.entity.clone()))
            })
            .collect();
        targets
            .into_iter()
            .filter_map(|(id, entity)| attached(&entity, live).then_some(id))
            .collect()
    }

    pub(in crate::play) fn dose_cloud<'a>(
        &self,
        live: &TickWorld,
        id: i32,
        pulse: impl Into<crate::play::world::CloudPulse<'a>>,
        shooter: [u8; 16],
        effects: &Arc<[Effect]>,
        potion: u32,
    ) -> bool {
        let crate::play::world::CloudPulse {
            source,
            duration_scale,
            custom_color,
            custom_effects,
            approved,
        } = pulse.into();
        if source.waiting || effects.is_empty() || !crate::effects::ActiveEffects::supports(effects)
        {
            return false;
        }
        let (Some(players), Some(region)) = (self.peers.upgrade(), owner(live, source.pos)) else {
            return false;
        };
        let (entity, epoch) = {
            let peers = players.lock().unwrap();
            let Some(peer) = self.peer(&peers, id) else {
                return false;
            };
            (peer.entity.clone(), peer.hit_epoch.load(Ordering::Acquire))
        };
        if !attached(&entity, live) {
            return false;
        }
        let owner_id = self.cloud_shooter(shooter, live);
        let peers = players.lock().unwrap();
        let Some(peer) = self.peer(&peers, id) else {
            return false;
        };
        let Some(pose) = active(peer, region) else {
            return false;
        };
        if peer.hit_epoch.load(Ordering::Acquire) != epoch
            || !approved && !contact(
                source.pos,
                source.radius,
                peer.metadata.geometry().body(pose.pos),
                pose.pos,
            )
        {
            return false;
        }
        let owner = (shooter != [0; 16]).then_some(shooter);
        let shooter = owner_id.and_then(|id| {
            let owner = self.peer(&peers, id)?;
            (owner.profile.id == shooter && owner.kick.get().is_none()).then(|| {
                Arc::new(splash::Shooter {
                    id,
                    uuid: shooter,
                    name: owner.profile.name.clone(),
                })
            })
        });
        peer.splash
            .try_send(Splash {
                cause: EffectCause::AreaEffectCloud {
                    id: source.id,
                    uuid: source.uuid,
                    pos: source.pos,
                    age: source.age,
                    radius: source.radius,
                    potion,
                    custom_effects,
                    custom_color,
                    owner,
                },
                shooter,
                projectile: source.id,
                point: source.pos,
                effects: effects.clone(),
                dose: Some(PotionDose::Cloud {
                    radius: source.radius,
                    duration_scale,
                    approved,
                }),
                extinguish: false,
            })
            .is_ok()
    }
}
