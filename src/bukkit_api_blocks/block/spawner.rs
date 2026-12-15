//! Spawner entries, equipment, and independently editable spawn light rules.

use std::{collections::BTreeMap, fmt};

use super::{NamespacedKey, PersistentData};

pub type SpawnRuleMap = BTreeMap<String, BTreeMap<String, i32>>;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SpawnRule {
    block: [i32; 2],
    sky: [i32; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpawnRuleError {
    NegativeLight,
    ReversedRange,
}
impl fmt::Display for SpawnRuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeLight => f.write_str("light level must be nonnegative"),
            Self::ReversedRange => f.write_str("minimum light level exceeds maximum"),
        }
    }
}
impl std::error::Error for SpawnRuleError {}

impl SpawnRule {
    pub fn new(
        min_block: i32,
        max_block: i32,
        min_sky: i32,
        max_sky: i32,
    ) -> Result<Self, SpawnRuleError> {
        if min_block > max_block || min_sky > max_sky {
            return Err(SpawnRuleError::ReversedRange);
        }
        if min_block < 0 || min_sky < 0 {
            return Err(SpawnRuleError::NegativeLight);
        }
        Ok(Self {
            block: [min_block, max_block],
            sky: [min_sky, max_sky],
        })
    }
    pub const fn min_block_light(&self) -> i32 {
        self.block[0]
    }
    pub const fn max_block_light(&self) -> i32 {
        self.block[1]
    }
    pub const fn min_sky_light(&self) -> i32 {
        self.sky[0]
    }
    pub const fn max_sky_light(&self) -> i32 {
        self.sky[1]
    }

    fn set_min(range: &mut [i32; 2], min: i32) -> Result<(), SpawnRuleError> {
        if min < 0 {
            return Err(SpawnRuleError::NegativeLight);
        }
        if min > range[1] {
            return Err(SpawnRuleError::ReversedRange);
        }
        range[0] = min;
        Ok(())
    }
    fn set_max(range: &mut [i32; 2], max: i32) -> Result<(), SpawnRuleError> {
        if max < 0 {
            return Err(SpawnRuleError::NegativeLight);
        }
        range[1] = max;
        Ok(())
    }
    pub fn set_min_block_light(&mut self, min: i32) -> Result<(), SpawnRuleError> {
        Self::set_min(&mut self.block, min)
    }
    pub fn set_max_block_light(&mut self, max: i32) -> Result<(), SpawnRuleError> {
        Self::set_max(&mut self.block, max)
    }
    pub fn set_min_sky_light(&mut self, min: i32) -> Result<(), SpawnRuleError> {
        Self::set_min(&mut self.sky, min)
    }
    pub fn set_max_sky_light(&mut self, max: i32) -> Result<(), SpawnRuleError> {
        Self::set_max(&mut self.sky, max)
    }

    pub fn serialize(&self) -> SpawnRuleMap {
        let range =
            |[min, max]: [i32; 2]| BTreeMap::from([("min".into(), min), ("max".into(), max)]);
        BTreeMap::from([
            ("block-light".into(), range(self.block)),
            ("sky-light".into(), range(self.sky)),
        ])
    }
    pub fn deserialize(map: &SpawnRuleMap) -> Result<Self, SpawnRuleError> {
        let get = |range, limit| {
            map.get(range)
                .and_then(|values| values.get(limit))
                .copied()
                .unwrap_or(0)
        };
        Self::new(
            get("block-light", "min"),
            get("block-light", "max"),
            get("sky-light", "min"),
            get("sky-light", "max"),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntitySnapshot {
    pub entity_type: NamespacedKey,
    pub data: PersistentData,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EquipmentSlot {
    Hand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Equipment {
    pub loot_table: NamespacedKey,
    pub drop_chances: BTreeMap<EquipmentSlot, f32>,
}
impl Equipment {
    pub fn new(loot_table: NamespacedKey, drop_chances: BTreeMap<EquipmentSlot, f32>) -> Self {
        Self {
            loot_table,
            drop_chances,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpawnerEntry {
    pub snapshot: EntitySnapshot,
    pub spawn_weight: i32,
    pub spawn_rule: Option<SpawnRule>,
    pub equipment: Option<Equipment>,
}
impl SpawnerEntry {
    pub fn new(snapshot: EntitySnapshot, spawn_weight: i32, spawn_rule: Option<SpawnRule>) -> Self {
        Self {
            snapshot,
            spawn_weight,
            spawn_rule,
            equipment: None,
        }
    }
    pub fn with_equipment(mut self, equipment: Equipment) -> Self {
        self.equipment = Some(equipment);
        self
    }
}
