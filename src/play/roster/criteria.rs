//! The owner records criteria such as successful cures on the active
//! login. Player callbacks run only after the mob and roster locks are released.
use super::*;
use crate::advancements::Event;
use crate::mobs::{Kind, Mob};

impl PlayerEntities {
    fn credit_criteria(&self, uuid: [u8; 16], events: impl Iterator<Item = (Event, &'static str)>) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let peers = peers.lock().unwrap();
        if let Some(peer) = peers.values().find(|peer| {
            peer.profile.id == uuid
                && !peer.quitting
                && self.dimension.is_none_or(|d| d == peer.dimension)
        }) {
            for (event, key) in events {
                peer.stat_awards.trigger((event, key, peer.dimension));
            }
        }
    }

    pub(in crate::play) fn crafter_crafted(
        &self,
        [x, y, z]: [i32; 3],
        recipe: &str,
        _inputs: &[Option<crate::player_data::Item>],
    ) {
        // Vanilla's crafter recipe predicates have no ingredient conditions.
        // Use the actual input recipe even when a plugin edits the output.
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let area = crate::registry::CollisionBox {
            min: [x - 8, y - 8, z - 8].map(f64::from),
            max: [x + 9, y + 9, z + 9].map(f64::from),
        };
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            let Some((pose, _)) = peer.pose else { continue };
            if !peer.quitting
                && peer.kick.get().is_none()
                && area.intersects_entity(&peer.metadata.geometry().body(pose.pos))
            {
                peer.stat_awards.crafted(recipe, peer.dimension);
            }
        }
    }

    pub(in crate::play) fn construct_beacon(&self, [x, y, z]: [i32; 3], levels: i32) {
        if levels < 1 {
            return;
        }
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let area = crate::registry::CollisionBox {
            min: [x - 10, y - 9, z - 10].map(f64::from),
            max: [x + 10, y + 5, z + 10].map(f64::from),
        };
        for (_, peer) in self.iter(&peers.lock().unwrap()) {
            let Some((pose, _)) = peer.pose else { continue };
            if !peer.quitting
                && peer.kick.get().is_none()
                && area.intersects_entity(&peer.metadata.geometry().body(pose.pos))
            {
                let key = if levels == 4 { "4" } else { "" };
                peer.stat_awards
                    .trigger((Event::Beacon, key, peer.dimension));
            }
        }
    }

    /// Constructed entities credit non-spectators intersecting the
    /// enlarged spawn box. Dragon respawns use the fight's player set.
    pub(in crate::play) fn summoned(
        &self,
        live: &TickWorld,
        kind: &'static str,
        area: Option<crate::registry::CollisionBox>,
    ) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let recipients: Vec<_> = self
            .iter(&peers.lock().unwrap())
            .filter_map(|(_, peer)| {
                if peer.quitting || peer.kick.get().is_some() {
                    return None;
                }
                let pos = peer.pose?.0.pos;
                let eligible = if let Some(bounds) = &area {
                    peer.mode != GameMode::Spectator
                        && bounds.intersects_entity(&peer.metadata.geometry().body(pos))
                } else {
                    let [x, y, z] = pos;
                    kind == "minecraft:ender_dragon"
                        && !peer.metadata.dead
                        && x * x + (y - 128.).powi(2) + z * z <= 192. * 192.
                };
                eligible.then(|| {
                    (
                        peer.entity.clone(),
                        peer.stat_awards.clone(),
                        peer.dimension,
                    )
                })
            })
            .collect();
        for (entity, awards, dimension) in recipients {
            if entity.attached_chunk().is_some_and(|key| live.owns(key)) {
                awards.trigger((Event::Summon, kind, dimension));
            }
        }
    }

    pub(in crate::play) fn tamed(&self, uuid: [u8; 16], mob: &Mob) {
        let variant = match mob.kind {
            Kind::Cat => Some((Event::Cat, mob.cat.variant)),
            Kind::Wolf => Some((Event::Wolf, mob.wolf.variant)),
            _ => None,
        };
        self.credit_criteria(uuid, std::iter::once((Event::Tame, "")).chain(variant));
    }

    pub(in crate::play) fn cured_villager(&self, uuid: [u8; 16]) {
        self.credit_criteria(uuid, std::iter::once((Event::Cure, "")));
    }

    /// Called only for a raider whose head item matched the captain banner.
    /// The voluntary_exile advancement is a kill predicate in this version.
    pub(in crate::play) fn ghast_kill(&self, uuid: [u8; 16], reflected: bool, overworld: bool) {
        self.credit_criteria(
            uuid,
            [
                reflected.then_some((Event::GhastKill, "fireball")),
                overworld.then_some((Event::GhastKill, "overworld")),
            ]
            .into_iter()
            .flatten(),
        );
    }

    pub(in crate::play) fn raid_captain(&self, uuid: [u8; 16]) {
        self.credit_criteria(uuid, std::iter::once((Event::RaidCaptain, "")));
    }

    /// SculkCatalystListener credits the last player attacker only when
    /// it receives a death with available experience and positive reward.
    pub(in crate::play) fn kill_near_catalyst(&self, uuid: [u8; 16]) {
        self.credit_criteria(uuid, std::iter::once((Event::KillNearCatalyst, "")));
    }

    /// VibrationSystem.User.isValidVibration rejects careful stepping
    /// before the sensor considers occlusion or accepts the vibration.
    pub(in crate::play) fn avoided_vibration(&self, uuid: [u8; 16]) {
        self.credit_criteria(uuid, std::iter::once((Event::AvoidVibration, "")));
    }

    pub(in crate::play) fn allay_delivery(&self, collector: [u8; 16]) {
        self.credit_criteria(collector, std::iter::once((Event::AllayDelivery, "")));
    }

    /// AllayAi.getLikedPlayer additionally checks the game mode and distance,
    /// even when the deposit target was a note block instead of the player.
    pub(in crate::play) fn allay_cake(&self, liked: [u8; 16], origin: [f64; 3]) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let peers = players.lock().unwrap();
        let Some(peer) = self
            .iter(&peers)
            .map(|(_, p)| p)
            .find(|p| p.profile.id == liked)
        else {
            return;
        };
        if !peer.quitting
            && peer.kick.get().is_none()
            && matches!(peer.mode, GameMode::Creative | GameMode::Survival)
            && let Some((pose, _)) = peer.pose
            && (0..3)
                .map(|i| (pose.pos[i] - origin[i]).powi(2))
                .sum::<f64>()
                < 64. * 64.
        {
            peer.stat_awards
                .trigger((Event::AllayCake, "", peer.dimension));
        }
    }

    pub(in crate::play) fn fished(&self, uuid: [u8; 16], stacks: &[crate::player_data::Item]) {
        let fish = [
            "minecraft:cod",
            "minecraft:salmon",
            "minecraft:pufferfish",
            "minecraft:tropical_fish",
        ];
        self.credit_criteria(
            uuid,
            fish.into_iter()
                .filter(|id| stacks.iter().any(|item| item.id == *id))
                .map(|id| (Event::Fish, id)),
        );
    }
}
