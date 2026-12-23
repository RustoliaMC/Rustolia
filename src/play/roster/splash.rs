//! Snapshot recipients on the projectile's tick owner. Both splash
//! callbacks run without a roster or entity lock, even for an empty list.
use super::*;
use crate::brewing::Effect;
use crate::effects::{splash_intensity, water_bottle_contact};
use crate::play::events::{CloudProposal, CloudTuning, PotionSplashEvent, PotionSplashEvents};
use crate::thrown::Thrown;
use std::sync::atomic::Ordering;

pub(in crate::play) struct Shooter {
    pub id: i32,
    pub uuid: [u8; 16],
    pub name: String,
}

#[derive(Clone, Copy)]
pub(in crate::play) enum PotionDose {
    Splash {
        ticks: i32,
        intensity: f64,
        duration_scale: f32,
    },
    Cloud {
        radius: f32,
        duration_scale: f32,
        approved: bool,
    },
}

pub(in crate::play) struct Splash {
    pub cause: EffectCause,
    pub shooter: Option<Arc<Shooter>>,
    pub projectile: i32,
    pub point: [f64; 3],
    pub effects: Arc<[Effect]>,
    pub dose: Option<PotionDose>,
    pub extinguish: bool,
}

struct Candidate {
    epoch: u64,
    entity: EntityHandle,
    intensity: Option<f64>,
    extinguish: bool,
}

impl PlayerEntities {
    pub(in crate::play) fn splash(
        &self,
        shot: &Thrown,
        effects: &[Effect],
        live: &TickWorld,
        water: bool,
        event: Option<(&PotionSplashEvents, PotionSplashEvent)>,
        cloud: Option<CloudProposal>,
    ) -> (bool, bool, bool, Option<CloudTuning>, Option<crate::nbt::Compound>) {
        let lingering = cloud.is_some();
        let point = shot.pose.pos;
        let Some(region) = live.owner(shot.pose.chunk()) else {
            return (false, false, false, None, None);
        };
        if !live.owns(shot.pose.chunk())
            || lingering != (shot.item.id == "minecraft:lingering_potion")
        {
            return (false, false, false, None, None);
        }
        let shooter = self.shot_player(shot.owner, live);
        let players = self.peers.upgrade();
        let mut candidates = BTreeMap::new();
        let mut source = None;
        if let Some(players) = &players {
            let peers = players.lock().unwrap();
            if let Some(uuid) = shooter
                && let Some(peer) = self.peer(&peers, shot.owner)
            {
                source = Some(Arc::new(Shooter {
                    id: shot.owner,
                    uuid,
                    name: peer.profile.name.clone(),
                }));
            }
            for (&id, peer) in self.iter(&peers) {
                let Some((pose, at)) = peer.pose else {
                    continue;
                };
                if at != region
                    || !peer.mob_active
                    || peer.gameplay_overloaded.load(Ordering::Acquire)
                    || peer.mode == GameMode::Spectator
                    || peer.kick.get().is_some()
                {
                    continue;
                }
                let body = peer.metadata.geometry().body(pose.pos);
                // Lingering effects belong to the cloud's later ticks. The
                // water contact event still runs immediately on both paths.
                let intensity = if lingering {
                    None
                } else {
                    splash_intensity(point, shot.ticks, body)
                };
                let extinguish =
                    water && peer.metadata.on_fire && water_bottle_contact(point, body, pose.pos);
                if intensity.is_some() || extinguish {
                    candidates.insert(
                        id,
                        Candidate {
                            epoch: peer.hit_epoch.load(Ordering::Acquire),
                            entity: peer.entity.clone(),
                            intensity,
                            extinguish,
                        },
                    );
                }
            }
        }
        candidates.retain(|_, c| {
            !c.entity.is_retired() && c.entity.attached_chunk().is_some_and(|pos| live.owns(pos))
        });
        let mut approved = (true, true, lingering && !effects.is_empty(), None, None);
        if let Some((callback, mut event)) = event {
            event.cloud = cloud;
            event.players = candidates
                .iter()
                .filter_map(|(&id, c)| Some((id, c.intensity?)))
                .collect();
            event.extinguish = candidates
                .iter()
                .filter_map(|(&id, c)| c.extinguish.then_some(id))
                .collect();
            let reply = callback(event);
            approved = (
                reply.water,
                reply.potion,
                lingering && reply.potion && reply.create_cloud,
                reply.cloud_tuning,
                reply.cloud_particle,
            );
            // Only original candidates can be affected, at most once each.
            let scales: BTreeMap<_, _> = reply.players.into_iter().collect();
            let clear: std::collections::BTreeSet<_> = reply.extinguish.into_iter().collect();
            for (id, candidate) in &mut candidates {
                candidate.extinguish &= reply.water && clear.contains(id);
                candidate.intensity = candidate
                    .intensity
                    .and_then(|_| scales.get(id).copied())
                    .filter(|&n| reply.potion && n > 0. && n <= 1.);
            }
        }
        let Some(players) = players else {
            return approved;
        };
        let effects: Arc<[Effect]> = effects.into();
        let peers = players.lock().unwrap();
        for (id, candidate) in candidates {
            if !candidate.extinguish && (effects.is_empty() || candidate.intensity.is_none()) {
                continue;
            }
            if let Some(peer) = self.peer(&peers, id)
                && peer.mob_active
                && peer.mode != GameMode::Spectator
                && peer.kick.get().is_none()
                && peer.hit_epoch.load(Ordering::Acquire) == candidate.epoch
                && peer.pose.is_some_and(|(_, at)| at == region)
            {
                admit_gameplay(
                    &peer.gameplay_overloaded,
                    &peer.splash,
                    Splash {
                        cause: EffectCause::PotionSplash {
                            id: shot.id,
                            uuid: shot.uuid,
                            pose: shot.pose,
                            ticks: shot.ticks,
                        },
                        projectile: shot.id,
                        shooter: source.clone(),
                        point,
                        effects: effects.clone(),
                        dose: candidate.intensity.map(|intensity| PotionDose::Splash {
                            ticks: shot.ticks,
                            intensity,
                            duration_scale: crate::consumption::drink::Bottle::duration_scale(
                                &shot.item,
                            ),
                        }),
                        extinguish: candidate.extinguish,
                    },
                );
            }
        }
        approved
    }
}
