//! Named configurations from TrialSpawnerConfigs.bootstrap. Chamber templates
//! store holders, not a spawn list copied into each block entity.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Profile {
    pub id: &'static str,
    family: &'static str,
    baby: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Config {
    pub total: i32,
    pub simultaneous: i32,
    pub interval: i64,
}

impl Profile {
    /// TrialSpawnerConfig.DEFAULT with no entity chosen yet.
    pub(crate) const DEFAULT: Self = Self {
        id: "",
        family: "default",
        baby: false,
    };

    /// SpawnEggItem retargets only the spawned entity. Counts and timing
    /// stay with the configuration family; Java's retained data replaces
    /// any chamber-specific baby flag or slime size.
    pub(crate) fn retarget(self, kind: crate::mobs::Kind) -> Self {
        Self {
            id: kind.id(),
            family: self.family,
            baby: false,
        }
    }

    pub(super) fn parse(fields: &Compound) -> Option<Self> {
        let key = |which: &str| {
            let Tag::String(s) = fields.get(which)? else {
                return None;
            };
            Some(s.to_string_lossy())
        };
        // Without either holder the spawner uses the built-in default
        // configuration, as a freshly placed block entity does.
        if fields.get("normal_config").is_none() && fields.get("ominous_config").is_none() {
            return Some(Self::DEFAULT);
        }
        let normal = key("normal_config")?;
        let ominous = key("ominous_config")?;
        let path = normal
            .strip_prefix("minecraft:trial_chamber/")?
            .strip_suffix("/normal")?;
        if ominous
            .strip_prefix("minecraft:trial_chamber/")?
            .strip_suffix("/ominous")?
            != path
        {
            return None;
        }
        let (family, id) = match path {
            "breeze" => ("breeze", "minecraft:breeze"),
            "melee/husk" => ("melee", "minecraft:husk"),
            "melee/spider" => ("melee", "minecraft:spider"),
            "melee/zombie" => ("melee", "minecraft:zombie"),
            "small_melee/baby_zombie" => ("baby", "minecraft:zombie"),
            "small_melee/cave_spider" => ("small", "minecraft:cave_spider"),
            "small_melee/silverfish" => ("small", "minecraft:silverfish"),
            "small_melee/slime" => ("small", "minecraft:slime"),
            _ => {
                let (speed, monster) = path.split_once('/')?;
                let speed = match speed {
                    "ranged" => "ranged",
                    "slow_ranged" => "slow",
                    _ => return None,
                };
                let id = match monster {
                    "poison_skeleton" => "minecraft:bogged",
                    "skeleton" => "minecraft:skeleton",
                    "stray" => "minecraft:stray",
                    _ => return None,
                };
                (speed, id)
            }
        };
        Some(Self {
            family,
            id,
            baby: family == "baby",
        })
    }

    pub(crate) fn config(self, ominous: bool, additional: usize) -> Config {
        // Every multiplier is a multiple of 1/2. Java floors after adding
        // the contributions from all additional players.
        let (total, simultaneous, per, twice_cap, interval) = match self.family {
            "default" => (6, 2, 2, 2, 40),
            "breeze" if ominous => (4, 2, 1, 1, 20),
            "breeze" => (2, 1, 1, 1, 20),
            "baby" => (6, 2, 2, 1, 20),
            "slow" => (6, 4, 2, 4, 160),
            "small" if ominous => (12, 4, 2, 1, 20),
            _ if ominous && self.id == "minecraft:spider" => (12, 4, 2, 1, 20),
            _ => (6, 3, 2, 1, 20),
        };
        let extra = additional as i32;
        Config {
            total: total + per * extra,
            simultaneous: simultaneous + twice_cap * extra / 2,
            interval,
        }
    }

    pub(crate) fn choose(self, random: &mut impl crate::random::RandomSource) -> u8 {
        if self.id == "minecraft:slime" {
            if random.next_bounded(4) < 3 { 1 } else { 2 }
        } else {
            random.next_bounded(1);
            0
        }
    }

    pub(crate) fn baby(self) -> bool {
        self.baby
    }

    pub(super) fn data(self, variant: u8, ominous: bool) -> Tag {
        let mut entity = Compound::new();
        if !self.id.is_empty() {
            entity.insert("id", Tag::String(self.id.into()));
        }
        if self.baby {
            entity.insert("IsBaby", Tag::Byte(1));
        }
        if self.id == "minecraft:slime" {
            entity.insert("Size", Tag::Byte(variant as i8));
        }
        let mut result = Compound::new();
        result.insert("entity", Tag::Compound(entity));
        if ominous {
            let table = match self.id {
                "minecraft:zombie" | "minecraft:husk" => {
                    Some("minecraft:equipment/trial_chamber_melee")
                }
                "minecraft:skeleton" | "minecraft:bogged" | "minecraft:stray" => {
                    Some("minecraft:equipment/trial_chamber_ranged")
                }
                _ => None,
            };
            if let Some(table) = table {
                let mut equipment = Compound::new();
                equipment.insert("loot_table", Tag::String(table.into()));
                equipment.insert("slot_drop_chances", Tag::Float(0));
                result.insert("equipment", Tag::Compound(equipment));
            }
        }
        Tag::Compound(result)
    }
}

pub(crate) fn reward(ominous: bool, key: bool) -> &'static str {
    match (ominous, key) {
        (false, true) => "minecraft:spawners/trial_chamber/key",
        (false, false) => "minecraft:spawners/trial_chamber/consumables",
        (true, true) => "minecraft:spawners/ominous/trial_chamber/key",
        (true, false) => "minecraft:spawners/ominous/trial_chamber/consumables",
    }
}
