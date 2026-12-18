use super::super::{
    Key, Location, Uuid,
    ban::{CraftProfileBanList, ProfileTarget, Timestamp},
    persistence::{Compound, CraftPersistentDataContainer, Tag},
    profile::{format_uuid, parse_uuid},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct CraftOfflinePlayer {
    pub identity: ProfileTarget,
    pub online: Option<OnlinePlayer>,
    pub saved: Option<SavedPlayer>,
    statistics: BTreeMap<Statistic, i32>,
}

#[derive(Clone, Debug)]
pub struct OnlinePlayer {
    pub name: String,
    pub connected: bool,
    pub first_played: i64,
    pub last_played: i64,
    pub last_login: i64,
    pub last_seen: i64,
}

#[derive(Clone, Debug)]
pub struct SavedPlayer {
    pub nbt: Compound,
    pub modified: i64,
    pub location: Option<Location>,
    pub last_death: Option<Location>,
    pub respawn: Option<Location>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Statistic {
    Unqualified(Key),
    Material { statistic: Key, material: Key },
    Entity { statistic: Key, entity_type: Key },
}

#[derive(Default)]
pub struct OfflinePlayerLists {
    pub operators: BTreeSet<Uuid>,
    pub whitelist: BTreeSet<Uuid>,
    pub bans: CraftProfileBanList,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidStatistic;

impl CraftOfflinePlayer {
    pub fn new(identity: ProfileTarget) -> Self {
        Self {
            identity,
            online: None,
            saved: None,
            statistics: BTreeMap::new(),
        }
    }
    pub fn name(&self) -> Option<&str> {
        if let Some(player) = &self.online {
            return Some(&player.name);
        }
        if !self.identity.name.is_empty() {
            return Some(&self.identity.name);
        }
        match self.saved_compound("bukkit")?.get("lastKnownName")? {
            Tag::String(name) => name.as_str(),
            _ => None,
        }
    }
    pub fn is_online(&self) -> bool {
        self.online.is_some()
    }
    pub fn is_connected(&self) -> bool {
        self.online.as_ref().is_some_and(|p| p.connected)
    }
    pub fn has_played_before(&self) -> bool {
        self.saved.is_some()
    }
    pub fn is_op(&self, lists: &OfflinePlayerLists) -> bool {
        lists.operators.contains(&self.identity.id)
    }
    pub fn set_op(&self, lists: &mut OfflinePlayerLists, value: bool) {
        if value {
            lists.operators.insert(self.identity.id);
        } else {
            lists.operators.remove(&self.identity.id);
        }
    }
    pub fn is_whitelisted(&self, lists: &OfflinePlayerLists) -> bool {
        lists.whitelist.contains(&self.identity.id)
    }
    pub fn set_whitelisted(&self, lists: &mut OfflinePlayerLists, value: bool) {
        if value {
            lists.whitelist.insert(self.identity.id);
        } else {
            lists.whitelist.remove(&self.identity.id);
        }
    }
    pub fn is_banned(&self, lists: &mut OfflinePlayerLists, now: Timestamp) -> bool {
        lists.bans.is_banned(&self.identity.id, now)
    }
    pub fn set_banned(&self, lists: &mut OfflinePlayerLists, value: bool, now: Timestamp) {
        if value {
            lists.bans.add(self.identity.clone(), None, None, None, now);
        } else {
            lists.bans.pardon(&self.identity.id);
        }
    }
    pub fn serialize(&self) -> BTreeMap<String, String> {
        BTreeMap::from([("UUID".into(), format_uuid(self.identity.id))])
    }
    pub fn deserialize(
        values: &BTreeMap<String, String>,
        by_name: impl FnOnce(&str) -> Option<ProfileTarget>,
    ) -> Option<Self> {
        let identity = if let Some(name) = values.get("name") {
            by_name(name)?
        } else {
            ProfileTarget {
                id: parse_uuid(values.get("UUID")?)?,
                name: String::new(),
            }
        };
        Some(Self::new(identity))
    }
    fn saved_compound(&self, key: &str) -> Option<&Compound> {
        match self.saved.as_ref()?.nbt.get(key)? {
            Tag::Compound(data) => Some(data),
            _ => None,
        }
    }
    fn saved_time(&self, group: &str, key: &str) -> i64 {
        let Some(group) = self.saved_compound(group) else {
            return 0;
        };
        match group.get(key) {
            Some(Tag::Long(time)) => *time,
            _ => self.saved.as_ref().map_or(0, |save| save.modified),
        }
    }
    pub fn first_played(&self) -> i64 {
        self.online.as_ref().map_or_else(
            || self.saved_time("bukkit", "firstPlayed"),
            |p| p.first_played,
        )
    }
    pub fn last_played(&self) -> i64 {
        self.online.as_ref().map_or_else(
            || self.saved_time("bukkit", "lastPlayed"),
            |p| p.last_played,
        )
    }
    pub fn last_login(&self) -> i64 {
        self.online
            .as_ref()
            .map_or_else(|| self.saved_time("Paper", "LastLogin"), |p| p.last_login)
    }
    pub fn last_seen(&self) -> i64 {
        self.online
            .as_ref()
            .map_or_else(|| self.saved_time("Paper", "LastSeen"), |p| p.last_seen)
    }
    pub fn persistent_data(&self) -> CraftPersistentDataContainer {
        CraftPersistentDataContainer::from_compound(
            self.saved_compound("BukkitValues")
                .cloned()
                .unwrap_or_default(),
        )
    }
    pub fn location(&self) -> Option<&Location> {
        self.saved.as_ref()?.location.as_ref()
    }
    pub fn last_death_location(&self) -> Option<&Location> {
        self.saved.as_ref()?.last_death.as_ref()
    }
    pub fn respawn_location(&self, validate: impl FnOnce(&Location) -> bool) -> Option<&Location> {
        self.saved
            .as_ref()?
            .respawn
            .as_ref()
            .filter(|pos| validate(pos))
    }
    pub fn statistic(&self, stat: &Statistic) -> i32 {
        self.statistics.get(stat).copied().unwrap_or(0)
    }
    pub fn set_statistic(&mut self, stat: Statistic, value: i32) -> Result<(), InvalidStatistic> {
        if value < 0 {
            return Err(InvalidStatistic);
        }
        self.statistics.insert(stat, value);
        Ok(())
    }
    pub fn change_statistic(
        &mut self,
        stat: Statistic,
        delta: i32,
    ) -> Result<(), InvalidStatistic> {
        let value = self
            .statistic(&stat)
            .checked_add(delta)
            .ok_or(InvalidStatistic)?;
        self.set_statistic(stat, value)
    }
}

impl PartialEq for CraftOfflinePlayer {
    fn eq(&self, other: &Self) -> bool {
        self.identity.id == other.identity.id
    }
}
impl Eq for CraftOfflinePlayer {}
