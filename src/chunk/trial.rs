//! TrialSpawner.FullConfig and TrialSpawnerStateData.Packed. Only the
//! default configuration and named chamber pairs are editable. Inline,
//! unknown or conflicting spawners stay opaque and never have arbitrary
//! nested entity fields sent to clients.
use super::*;
use std::io;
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

/// The mob named by retained spawn data, if the entity holds only its ID.
fn egg_kind(data: &Tag) -> Option<crate::mobs::Kind> {
    let Tag::Compound(data) = data else {
        return None;
    };
    let Some(Tag::Compound(entity)) = data.get("entity") else {
        return None;
    };
    let Some(Tag::String(id)) = entity.get("id") else {
        return None;
    };
    let id = id.to_string_lossy();
    crate::mobs::Kind::from_id(&id).filter(|kind| kind.id() == id)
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
        let (profile, spawn) = match fields.get("spawn_data") {
            None => (profile, None),
            Some(data) => {
                let find = |profile: Profile| {
                    let mut choices = if profile.id == "minecraft:slime" {
                        1..=2
                    } else {
                        0..=0
                    };
                    choices.find(|&v| *data == profile.data(v, ominous))
                };
                match find(profile) {
                    Some(v) => (profile, Some(v)),
                    None => {
                        // A spawn egg replaces only the entity; the
                        // configuration holders keep their counts.
                        let profile = profile.retarget(egg_kind(data)?);
                        (profile, Some(find(profile)?))
                    }
                }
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
        if self.data_version() != DATA_VERSION {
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

    /// The editable spawner at `pos`; `None` for opaque or missing data.
    pub(crate) fn trial(&self, pos: Pos) -> Option<Trial> {
        self.trial_at(pos).map(|(_, trial)| trial)
    }

    /// Called on an editable chunk after the block was replaced. A fresh
    /// spawner holds only the default configuration and no spawn data.
    pub(crate) fn place_trial_spawner(&mut self, pos: Pos) -> io::Result<()> {
        if !self.add_empty_entity(pos, ID)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cannot replace existing trial spawner data",
            ));
        }
        if self.trial(pos).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid new trial spawner",
            ));
        }
        Ok(())
    }

    /// Drop the block entity of a replaced or broken spawner. Its private
    /// state never becomes an item.
    pub(crate) fn remove_trial_spawner(&mut self, pos: Pos) -> io::Result<()> {
        // A block placed without data has nothing to clean up.
        let Some((index, _)) = self.find_block_entity_id(pos, ID)? else {
            return Ok(());
        };
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        entries.remove(index);
        Ok(())
    }

    /// SpawnEggItem on a trial spawner. Returns the stored spawner, or
    /// `None` when the entity is opaque or the stored data changed.
    pub(crate) fn retarget_trial(
        &mut self,
        pos: Pos,
        kind: crate::mobs::Kind,
    ) -> Option<(Trial, Trial)> {
        let before = self.trial(pos)?;
        let mut after = before.clone();
        after.profile = before.profile.retarget(kind);
        after.spawn = Some(u8::from(kind.id() == "minecraft:slime"));
        if !self.save_trial(&before, &after) {
            return None;
        }
        Some((before, self.trial(pos).filter(|saved| *saved == after)?))
    }

    pub(crate) fn save_trial(&mut self, before: &Trial, after: &Trial) -> bool {
        let Some((i, current)) = self.trial_at(before.pos) else {
            return false;
        };
        if before != &current {
            return false;
        }
        let Some(Tag::List(entries)) = Arc::make_mut(&mut self.fields).get_mut("block_entities")
        else {
            return false;
        };
        let Tag::Compound(data) = &mut entries[i] else {
            return false;
        };
        after.write(data);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::Kind;
    use crate::region::ChunkPos;

    const POS: [i32; 3] = [-3, 64, 7];

    fn fixture() -> ChunkData {
        let mut chunk = crate::storage::flat_chunk(ChunkPos::new(-1, 0));
        let [x, y, z] = POS;
        chunk
            .set_block(x, y, z, BlockState::new(ID))
            .expect("spawner block");
        chunk
    }

    fn kind(id: &str) -> Kind {
        Kind::from_id(id).expect("known mob")
    }

    #[test]
    fn player_placed_spawner_is_editable_outside_trial_chambers() {
        let mut chunk = fixture();
        assert!(chunk.fields.get("rustolia:terrain").is_none());
        assert!(chunk.trials().is_empty());
        chunk.place_trial_spawner(POS).unwrap();
        assert!(chunk.place_trial_spawner(POS).is_err());
        let chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
        let trials = chunk.trials();
        assert_eq!(trials.len(), 1);
        assert_eq!(trials[0].profile, Profile::DEFAULT);
        assert_eq!(trials[0].spawn, None);
        assert_eq!(trials[0].profile.config(false, 0).total, 6);
        assert_eq!(trials[0].profile.config(false, 2).simultaneous, 4);
    }

    #[test]
    fn spawn_egg_retargets_the_entity_and_survives_reload() {
        let mut chunk = fixture();
        chunk.place_trial_spawner(POS).unwrap();
        let (before, after) = chunk.retarget_trial(POS, kind("minecraft:pig")).unwrap();
        assert_eq!(before.profile, Profile::DEFAULT);
        assert_eq!(after.profile.id, "minecraft:pig");
        assert_eq!(after.spawn, Some(0));
        let mut chunk = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
        let stored = chunk.trial(POS).unwrap();
        assert_eq!(stored, after);
        // The client sees the new entity in the spawn data it receives.
        let Tag::Compound(update) = stored.update_tag() else {
            unreachable!()
        };
        let Some(Tag::Compound(data)) = update.get("spawn_data") else {
            panic!("missing spawn data");
        };
        let Some(Tag::Compound(entity)) = data.get("entity") else {
            panic!("missing entity");
        };
        assert_eq!(entity.get("id"), Some(&Tag::String("minecraft:pig".into())));
        let (_, slime) = chunk.retarget_trial(POS, kind("minecraft:slime")).unwrap();
        assert_eq!(slime.spawn, Some(1));
        assert_eq!(chunk.trial(POS).unwrap(), slime);
        let before = chunk.to_nbt();
        chunk.remove_trial_spawner(POS).unwrap();
        assert!(chunk.block_entities().unwrap().is_empty());
        assert_ne!(chunk.to_nbt(), before);
        // Nothing is left to clean up, so removal stays harmless.
        chunk.remove_trial_spawner(POS).unwrap();
        assert!(chunk.retarget_trial(POS, kind("minecraft:pig")).is_none());
    }

    #[test]
    fn named_chamber_pair_keeps_its_counts_when_retargeted() {
        let mut chunk = fixture();
        chunk.place_trial_spawner(POS).unwrap();
        let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Some(Tag::Compound(fields)) = entries.last_mut() else {
            unreachable!()
        };
        fields.insert(
            "normal_config",
            Tag::String("minecraft:trial_chamber/small_melee/baby_zombie/normal".into()),
        );
        fields.insert(
            "ominous_config",
            Tag::String("minecraft:trial_chamber/small_melee/baby_zombie/ominous".into()),
        );
        let chamber = chunk.trial(POS).unwrap();
        assert!(chamber.profile.baby());
        // The same mob as the named profile still drops the baby flag.
        let (_, after) = chunk.retarget_trial(POS, kind("minecraft:zombie")).unwrap();
        assert!(!after.profile.baby());
        assert_eq!(
            after.profile.config(false, 0).total,
            chamber.profile.config(false, 0).total
        );
        assert_eq!(chunk.trial(POS).unwrap(), after);
    }

    #[test]
    fn foreign_spawn_data_stays_opaque() {
        let mut chunk = fixture();
        chunk.place_trial_spawner(POS).unwrap();
        let Some(Tag::List(entries)) = Arc::make_mut(&mut chunk.fields).get_mut("block_entities")
        else {
            unreachable!()
        };
        let Some(Tag::Compound(fields)) = entries.last_mut() else {
            unreachable!()
        };
        let mut entity = Compound::new();
        entity.insert("id", Tag::String("minecraft:pig".into()));
        entity.insert("NoAI", Tag::Byte(1));
        let mut data = Compound::new();
        data.insert("entity", Tag::Compound(entity));
        fields.insert("spawn_data", Tag::Compound(data));
        assert!(chunk.trial(POS).is_none());
        assert!(chunk.trials().is_empty());
        let before = chunk.to_nbt();
        assert!(chunk.retarget_trial(POS, kind("minecraft:cow")).is_none());
        assert_eq!(chunk.to_nbt(), before);
    }
}
