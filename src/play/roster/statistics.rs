//! Owner-side producers may complete after the triggering packet. Accumulate
//! their awards on this login only, never on a reused entity ID.
use super::*;
use crate::advancements::Event;
use crate::play::game::advancements::gameplay::{Entity, OwnerEvent};
use crate::play::game::statistics::LiveCounters;
type Trigger = (Event, std::borrow::Cow<'static, str>, BuiltinDimension);

type Key = (&'static str, &'static str);
#[derive(Default)]
pub(super) struct Pending {
    awards: Mutex<BTreeMap<Key, i32>>,
    live: std::sync::OnceLock<LiveCounters>,
    triggers: Mutex<Vec<(Trigger, u32)>>,
    gameplay: Mutex<Vec<(BuiltinDimension, OwnerEvent)>>,
}

impl Pending {
    pub(super) fn trigger(&self, (event, key, dimension): (Event, &'static str, BuiltinDimension)) {
        self.collect_trigger((event, key.into(), dimension));
    }

    pub(super) fn crafted(&self, recipe: &str, dimension: BuiltinDimension) {
        self.collect_trigger((Event::Crafter, recipe.to_owned().into(), dimension));
    }

    fn collect_trigger(&self, trigger: Trigger) {
        // Critical sections only collect facts. Bukkit and recipe callbacks
        // run on the active login after releasing roster and region locks.
        let mut pending = self.triggers.lock().unwrap();
        // Bound retained entries by the finite set of mob kinds and worlds.
        // Keep repeated attempts in case listeners cancel an earlier award.
        if let Some((_, count)) = pending.iter_mut().find(|(at, _)| *at == trigger) {
            *count = count.saturating_add(1);
        } else {
            pending.push((trigger, 1));
        }
    }

    fn credit(&self, kind: &'static str, key: &'static str, count: i32) {
        let mut totals = self.awards.lock().unwrap();
        let pending = totals.entry((kind, key)).or_default();
        *pending = pending.saturating_add(count);
    }
}

impl PlayerEntities {
    pub(in crate::play) fn patrol_play_time(&self, id: i32) -> Option<i32> {
        let (pending, profile) = {
            let peers = self.peers.upgrade()?;
            let peers = peers.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            (peer.stat_awards.clone(), peer.profile.clone())
        };
        pending.live.get()?.access(
            &profile.name,
            "minecraft:custom",
            "minecraft:play_time",
            None,
        )
    }

    /// Use ServerStatsCounter's live value, including resets on bed entry
    /// and forced statistics. Release the roster lock before reading it.
    pub(in crate::play) fn phantom_rest(&self, id: i32) -> Option<([u8; 16], i32)> {
        let (pending, profile) = {
            let peers = self.peers.upgrade()?;
            let peers = peers.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            peer.mob_target(id)?;
            (peer.stat_awards.clone(), peer.profile.clone())
        };
        let ticks = pending.live.get()?.access(
            &profile.name,
            "minecraft:custom",
            "minecraft:time_since_rest",
            None,
        )?;
        Some((profile.id, ticks.max(1)))
    }

    /// Raid.absorbRaidOmen awards this before the first wave starts.
    pub(in crate::play) fn raid_trigger(&self, uuid: [u8; 16]) {
        self.raid_credit(uuid, false);
    }

    /// Queue the victory stat and criterion on the same login. The
    /// originating raid already excluded spectators and nonliving heroes.
    pub(in crate::play) fn raid_won(&self, uuid: [u8; 16]) {
        self.raid_credit(uuid, true);
    }

    fn raid_credit(&self, uuid: [u8; 16], won: bool) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let peers = players.lock().unwrap();
        if let Some(peer) = self
            .iter(&peers)
            .map(|(_, p)| p)
            .find(|p| p.profile.id == uuid && !p.quitting)
        {
            let key = if won {
                "minecraft:raid_win"
            } else {
                "minecraft:raid_trigger"
            };
            peer.stat_awards.credit("minecraft:custom", key, 1);
            if won {
                peer.stat_awards
                    .trigger((Event::RaidWon, "", peer.dimension));
            }
        }
    }

    /// Registry ids come from the same pinned server as the plugin host.
    /// Edits require the owner of this exact login, including during quit.
    pub fn player_statistic(
        &self,
        registry: &RegistrySnapshot,
        id: i32,
        kind: u32,
        value: u32,
        set: Option<i32>,
    ) -> Option<i32> {
        if set.is_some_and(|n| n < 0 || !self.owns_entity(id)) {
            return None;
        }
        let kind = registry.name("minecraft:stat_type", kind)?;
        let key = registry.name(crate::registry::statistic_target(kind)?, value)?;
        let (pending, name) = {
            let peers = self.peers.upgrade()?;
            let peers = peers.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            (peer.stat_awards.clone(), peer.profile.name.clone())
        };
        pending.live.get()?.access(&name, kind, key, set)
    }

    pub(in crate::play) fn credit_mob(&self, uuid: [u8; 16], entity: &'static str) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let peers = players.lock().unwrap();
        if let Some(peer) = peers.values().find(|p| {
            self.dimension.is_none_or(|d| d == p.dimension) && !p.quitting && p.profile.id == uuid
        }) {
            peer.stat_awards
                .credit("minecraft:custom", "minecraft:mob_kills", 1);
            peer.stat_awards.credit("minecraft:killed", entity, 1);
            if entity == "minecraft:ender_dragon" {
                peer.stat_awards
                    .trigger((Event::Kill, entity, peer.dimension));
            }
        }
    }

    pub(in crate::play) fn credit_gameplay(
        &self,
        uuid: [u8; 16],
        event: impl FnOnce() -> OwnerEvent,
    ) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let recipient = players
            .lock()
            .unwrap()
            .values()
            .find(|peer| {
                self.dimension
                    .is_none_or(|dimension| peer.dimension == dimension)
                    && peer.profile.id == uuid
                    && !peer.quitting
            })
            .map(|peer| (peer.dimension, peer.stat_awards.clone()));
        if let Some((dimension, pending)) = recipient {
            let event = event();
            pending.gameplay.lock().unwrap().push((dimension, event));
        }
    }

    pub(in crate::play) fn credit_breeding(
        &self,
        id: i32,
        uuid: [u8; 16],
        parent: &crate::mobs::Mob,
        partner: &crate::mobs::Mob,
        child: Option<&crate::mobs::Mob>,
    ) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let peers = players.lock().unwrap();
        if let Some(peer) = self.peer(&peers, id)
            && peer.profile.id == uuid
            && !peer.quitting
        {
            peer.stat_awards
                .credit("minecraft:custom", "minecraft:animals_bred", 1);
            peer.stat_awards.gameplay.lock().unwrap().push((
                peer.dimension,
                OwnerEvent::Bred {
                    parent: Entity::mob(parent),
                    partner: Entity::mob(partner),
                    child: child.map(Entity::mob),
                },
            ));
        }
    }

    pub(in crate::play) fn credit_statistic(
        &self,
        id: i32,
        uuid: [u8; 16],
        kind: &'static str,
        key: &'static str,
        count: i32,
    ) {
        let Some(players) = self.peers.upgrade() else {
            return;
        };
        let peers = players.lock().unwrap();
        if let Some(peer) = self.peer(&peers, id)
            && peer.profile.id == uuid
            && !peer.quitting
        {
            peer.stat_awards.credit(kind, key, count);
        }
    }
}

impl Slot {
    pub(in crate::play) fn attach_statistics(&self, counters: LiveCounters) {
        let _ = self.stat_awards.live.set(counters);
    }

    pub(in crate::play) fn credit_killer(&self, uuid: [u8; 16]) {
        let peers = self.roster.peers.lock().unwrap();
        if let Some(peer) = peers
            .values()
            .find(|p| p.dimension == self.dimension() && !p.quitting && p.profile.id == uuid)
        {
            peer.stat_awards
                .credit("minecraft:custom", "minecraft:player_kills", 1);
            peer.stat_awards
                .credit("minecraft:killed", "minecraft:player", 1);
        }
    }

    pub(in crate::play) fn take_gameplay_criteria(&self) -> Vec<(BuiltinDimension, OwnerEvent)> {
        std::mem::take(&mut *self.stat_awards.gameplay.lock().unwrap())
    }

    pub(in crate::play) fn take_criteria(&self) -> Vec<(Trigger, u32)> {
        std::mem::take(&mut *self.stat_awards.triggers.lock().unwrap())
    }

    pub(in crate::play) fn take_stat_awards(&self) -> BTreeMap<Key, i32> {
        std::mem::take(&mut *self.stat_awards.awards.lock().unwrap())
    }
}
