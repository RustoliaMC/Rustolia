//! TrialSpawner.FullConfig and TrialSpawnerStateData.Packed. Only named
//! chamber pairs are editable. Inline, unknown or conflicting spawners stay
//! opaque and never have arbitrary nested entity fields sent to clients.
use super::*;
mod config;
pub(crate) use config::{Profile, reward};

type Id = [u8; 16];
type Pos = [i32; 3];
const ID: &str = "minecraft:trial_spawner";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Phase {
    Inactive,
    Waiting,
    Active,
    WaitingForReward,
    Ejecting,
    Cooldown,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Waiting => "waiting_for_players",
            Self::Active => "active",
            Self::WaitingForReward => "waiting_for_reward_ejection",
            Self::Ejecting => "ejecting_reward",
            Self::Cooldown => "cooldown",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Trial {
    pub pos: Pos,
    pub phase: Phase,
    pub profile: Profile,
    pub ominous: bool,
    pub range: i32,
    pub cooldown: i64,
    pub players: Vec<Id>,
    pub mobs: Vec<Id>,
    pub total: i32,
    pub next: i64,
    pub end: i64,
    pub spawn: Option<u8>,
    pub loot: Option<&'static str>,
}

fn pos(fields: &Compound) -> Option<Pos> {
    let int = |k| match fields.get(k) {
        Some(&Tag::Int(i)) => Some(i),
        _ => None,
    };
    Some([int("x")?, int("y")?, int("z")?])
}

fn ids(fields: &Compound, key: &str) -> Option<Vec<Id>> {
    let Some(list) = fields.get(key) else {
        return Some(Vec::new());
    };
    let Tag::List(list) = list else { return None };
    if list.len() > 4096 {
        return None;
    }
    let mut ids = Vec::with_capacity(list.len());
    let mut seen = std::collections::HashSet::new();
    for tag in list {
        let Tag::IntArray(words) = tag else {
            return None;
        };
        let words: [i32; 4] = words.as_slice().try_into().ok()?;
        let id: Id = words.map(i32::to_be_bytes).as_flattened().try_into().ok()?;
        if !seen.insert(id) {
            return None;
        }
        ids.push(id);
    }
    Some(ids)
}

impl Trial {
    pub(crate) fn parse(block: &BlockState, fields: &Compound) -> Option<Self> {
        if *block.name() != ID || !matches!(fields.get("id"),Some(Tag::String(n)) if *n==ID) {
            return None;
        }
        let phase = match block
            .property("trial_spawner_state")
            .map(|s| s.to_string_lossy())
            .as_deref()
            .unwrap_or("inactive")
        {
            "inactive" => Phase::Inactive,
            "waiting_for_players" => Phase::Waiting,
            "active" => Phase::Active,
            "waiting_for_reward_ejection" => Phase::WaitingForReward,
            "ejecting_reward" => Phase::Ejecting,
            "cooldown" => Phase::Cooldown,
            _ => return None,
        };
        let ominous = match block.property("ominous") {
            Some(s) if *s == "true" => true,
            Some(s) if *s != "false" => return None,
            _ => false,
        };
        let profile = Profile::parse(fields)?;
        let spawn = match fields.get("spawn_data") {
            None => None,
            Some(data) => {
                let mut choices = if profile.id == "minecraft:slime" {
                    1..=2
                } else {
                    0..=0
                };
                Some(choices.find(|&v| *data == profile.data(v, ominous))?)
            }
        };
        let loot = match fields.get("ejecting_loot_table") {
            None => None,
            Some(Tag::String(name)) => Some(
                [reward(ominous, false), reward(ominous, true)]
                    .into_iter()
                    .find(|&v| *name == v)?,
            ),
            _ => return None,
        };
        let number = |key, default| match fields.get(key) {
            None => Some(default),
            Some(&Tag::Int(i)) if i >= 0 => Some(i),
            _ => None,
        };
        let time = |key| match fields.get(key) {
            None => Some(0),
            Some(&Tag::Long(t)) => Some(t),
            _ => None,
        };
        let range = number("required_player_range", 14)?;
        if !(1..=128).contains(&range) {
            return None;
        }
        Some(Self {
            pos: pos(fields)?,
            phase,
            profile,
            ominous,
            spawn,
            loot,
            range,
            cooldown: i64::from(number("target_cooldown_length", 36000)?),
            players: ids(fields, "registered_players")?,
            mobs: ids(fields, "current_mobs")?,
            total: number("total_mobs_spawned", 0)?,
            next: time("next_mob_spawns_at")?,
            end: time("cooldown_ends_at")?,
        })
    }

    pub(crate) fn update_tag(&self) -> Tag {
        let mut tag = Compound::new();
        if self.phase == Phase::Active {
            tag.insert("next_mob_spawns_at", Tag::Long(self.next));
        }
        if let Some(v) = self.spawn {
            tag.insert("spawn_data", self.profile.data(v, self.ominous));
        }
        Tag::Compound(tag)
    }

    fn write(&self, to: &mut Compound) {
        for (key, ids) in [
            ("registered_players", &self.players),
            ("current_mobs", &self.mobs),
        ] {
            if ids.is_empty() {
                to.remove(key);
            } else {
                to.insert(
                    key,
                    Tag::List(
                        ids.iter()
                            .map(|id| {
                                Tag::IntArray(
                                    id.as_chunks::<4>()
                                        .0
                                        .iter()
                                        .map(|&bytes| i32::from_be_bytes(bytes))
                                        .collect(),
                                )
                            })
                            .collect(),
                    ),
                );
            }
        }
        for (key, value) in [
            (
                "total_mobs_spawned",
                (self.total != 0).then_some(Tag::Int(self.total)),
            ),
            (
                "next_mob_spawns_at",
                (self.next != 0).then_some(Tag::Long(self.next)),
            ),
            (
                "cooldown_ends_at",
                (self.end != 0).then_some(Tag::Long(self.end)),
            ),
            (
                "spawn_data",
                self.spawn.map(|v| self.profile.data(v, self.ominous)),
            ),
            (
                "ejecting_loot_table",
                self.loot.map(|k| Tag::String(k.into())),
            ),
        ] {
            if let Some(value) = value {
                to.insert(key, value);
            } else {
                to.remove(key);
            }
        }
    }

    pub(crate) fn block(&self, old: &BlockState) -> BlockState {
        old.clone()
            .with_property("trial_spawner_state", self.phase.name())
            .with_property("ominous", if self.ominous { "true" } else { "false" })
    }
}

impl ChunkData {
    pub(crate) fn trials(&self) -> Vec<Trial> {
        let mut trials = Vec::new();
        if self.data_version() != DATA_VERSION
            || !matches!(self.fields.get("rustolia:terrain"),Some(Tag::String(n)) if *n=="trial_chambers")
        {
            return trials;
        }
        for record in self.block_entities().unwrap_or_default() {
            let Tag::Compound(fields) = record else {
                continue;
            };
            if matches!(fields.get("id"),Some(Tag::String(n)) if *n==ID)
                && let Some(p) = pos(fields)
                && let Some((_, trial)) = self.trial_at(p)
            {
                trials.push(trial);
            }
        }
        trials
    }

    fn trial_at(&self, p @ [x, y, z]: Pos) -> Option<(usize, Trial)> {
        let block = self.block(x, y, z)?;
        let mut found = None;
        for (i, record) in self.block_entities().ok()?.iter().enumerate() {
            let Tag::Compound(fields) = record else {
                return None;
            };
            if pos(fields)? == p {
                if found.is_some() {
                    return None;
                }
                found = Some((i, Trial::parse(block, fields)?));
            }
        }
        found
    }

    pub(crate) fn save_trial(&mut self, before: &Trial, after: &Trial) -> bool {
        let Some((i, current)) = self.trial_at(before.pos) else {
            return false;
        };
        if before != &current {
            return false;
        }
        let Some(Tag::List(entries)) = self.fields.get_mut("block_entities") else {
            return false;
        };
        let Tag::Compound(data) = &mut entries[i] else {
            return false;
        };
        after.write(data);
        true
    }
}
