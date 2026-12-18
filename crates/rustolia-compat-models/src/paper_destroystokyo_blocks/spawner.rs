//! CraftCreatureSpawner, CraftTrialSpawner, CraftTrialSpawnerConfiguration and CraftVault.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{
    Uuid,
    block::{
        BlockEntityKind, BlockError, BlockWorld, Compound, CraftBlock, CraftBlockEntityState,
        ItemStack,
    },
};

#[derive(Clone, Debug, PartialEq)]
pub struct SpawnEntry {
    pub entity_type: String,
    pub entity_data: Compound,
    pub rule: Option<SpawnRule>,
    pub equipment: Option<SpawnEquipment>,
}

impl SpawnEntry {
    pub fn of_type(entity_type: impl Into<String>) -> Self {
        Self {
            entity_type: entity_type.into(),
            entity_data: Compound::new(),
            rule: None,
            equipment: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnRule {
    pub block_light: std::ops::RangeInclusive<u8>,
    pub sky_light: std::ops::RangeInclusive<u8>,
}

impl SpawnRule {
    pub fn new(
        block_light: std::ops::RangeInclusive<u8>,
        sky_light: std::ops::RangeInclusive<u8>,
    ) -> Option<Self> {
        let valid = |range: &std::ops::RangeInclusive<u8>| !range.is_empty() && *range.end() <= 15;
        (valid(&block_light) && valid(&sky_light)).then_some(Self {
            block_light,
            sky_light,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpawnEquipment {
    pub loot_table: String,
    pub drop_chances: BTreeMap<String, f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weighted<T> {
    pub value: T,
    weight: std::num::NonZeroU32,
}

impl<T> Weighted<T> {
    pub fn new(value: T, weight: u32) -> Option<Self> {
        Some(Self {
            value,
            weight: std::num::NonZeroU32::new(weight)?,
        })
    }
    pub fn weight(&self) -> u32 {
        self.weight.get()
    }

    fn single(value: T) -> Self {
        Self {
            value,
            weight: std::num::NonZeroU32::MIN,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreatureSpawner {
    pub next_spawn: Option<SpawnEntry>,
    pub potentials: Vec<Weighted<SpawnEntry>>,
    pub delay: i32,
    pub min_spawn_delay: i32,
    pub max_spawn_delay: i32,
    pub max_nearby_entities: i32,
    pub spawn_count: i32,
    pub required_player_range: i32,
    pub spawn_range: i32,
}
pub type CraftCreatureSpawner = CraftBlockEntityState<CreatureSpawner>;

impl Default for CreatureSpawner {
    fn default() -> Self {
        Self {
            next_spawn: None,
            potentials: Vec::new(),
            delay: 20,
            min_spawn_delay: 200,
            max_spawn_delay: 800,
            max_nearby_entities: 6,
            spawn_count: 4,
            required_player_range: 16,
            spawn_range: 4,
        }
    }
}

impl CreatureSpawner {
    pub fn spawned_type(&self) -> Option<&str> {
        self.next_spawn
            .as_ref()
            .map(|entry| entry.entity_type.as_str())
    }
    pub fn set_spawned_entity(&mut self, entry: Option<SpawnEntry>) {
        self.potentials.clear();
        self.next_spawn = entry;
    }
    pub fn set_spawned_type(&mut self, key: Option<&str>) {
        if let Some(key) = key {
            match &mut self.next_spawn {
                Some(entry) => entry.entity_type = key.to_owned(),
                None => self.next_spawn = Some(SpawnEntry::of_type(key)),
            }
        } else {
            self.set_spawned_entity(None);
        }
    }
    pub fn set_min_spawn_delay(&mut self, delay: i32) -> bool {
        if delay > self.max_spawn_delay {
            return false;
        }
        self.min_spawn_delay = delay;
        true
    }
    pub fn set_max_spawn_delay(&mut self, delay: i32) -> bool {
        if delay < self.min_spawn_delay || delay <= 0 {
            return false;
        }
        self.max_spawn_delay = delay;
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftTrialSpawnerConfiguration {
    pub spawn_range: u32,
    pub base_spawns_before_cooldown: f32,
    pub base_simultaneous_entities: f32,
    pub additional_spawns_before_cooldown: f32,
    pub additional_simultaneous_entities: f32,
    pub delay: u32,
    pub potentials: Vec<Weighted<SpawnEntry>>,
    rewards: Vec<Weighted<String>>,
    pub ominous_item_table: Option<String>,
}

impl Default for CraftTrialSpawnerConfiguration {
    fn default() -> Self {
        Self {
            spawn_range: 4,
            base_spawns_before_cooldown: 6.0,
            base_simultaneous_entities: 2.0,
            additional_spawns_before_cooldown: 2.0,
            additional_simultaneous_entities: 1.0,
            delay: 40,
            potentials: Vec::new(),
            rewards: Vec::new(),
            ominous_item_table: None,
        }
    }
}

impl CraftTrialSpawnerConfiguration {
    pub fn possible_rewards(&self) -> BTreeMap<&str, u32> {
        self.rewards
            .iter()
            .map(|entry| (entry.value.as_str(), entry.weight()))
            .collect()
    }
    pub fn set_possible_rewards(&mut self, rewards: Vec<Weighted<String>>) {
        self.rewards = rewards;
    }
    pub fn add_possible_reward(&mut self, reward: Weighted<String>) {
        self.rewards.push(reward);
    }
    pub fn remove_possible_reward(&mut self, table: &str) {
        self.rewards.retain(|reward| reward.value != table);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrialSpawner {
    pub cooldown_end: i64,
    pub next_spawn_attempt: i64,
    pub cooldown_length: i32,
    pub required_player_range: i32,
    pub tracked_players: BTreeSet<Uuid>,
    pub tracked_entities: BTreeSet<Uuid>,
    pub next_spawn: Option<SpawnEntry>,
    pub normal: CraftTrialSpawnerConfiguration,
    pub ominous: CraftTrialSpawnerConfiguration,
    is_ominous: bool,
}
pub type CraftTrialSpawner = CraftBlockEntityState<TrialSpawner>;

impl Default for TrialSpawner {
    fn default() -> Self {
        Self {
            cooldown_end: 0,
            next_spawn_attempt: 0,
            cooldown_length: 36_000,
            required_player_range: 14,
            tracked_players: BTreeSet::new(),
            tracked_entities: BTreeSet::new(),
            next_spawn: None,
            normal: Default::default(),
            ominous: Default::default(),
            is_ominous: false,
        }
    }
}

impl TrialSpawner {
    pub fn configuration(&mut self, ominous: bool) -> &mut CraftTrialSpawnerConfiguration {
        if ominous {
            &mut self.ominous
        } else {
            &mut self.normal
        }
    }

    /// Both configuration views address the same current spawn data.
    pub fn set_spawned_entity(&mut self, ominous: bool, entry: Option<SpawnEntry>) {
        self.configuration(ominous).potentials =
            entry.iter().cloned().map(Weighted::single).collect();
        self.next_spawn = entry;
    }
}

impl CraftTrialSpawner {
    pub fn is_ominous(&self) -> bool {
        self.state()
            .block
            .properties
            .get("ominous")
            .is_some_and(|value| value == "true")
    }
    pub fn set_ominous(
        &mut self,
        world: &mut impl BlockWorld,
        ominous: bool,
    ) -> Result<(), BlockError> {
        if self.state().block.properties.contains_key("ominous") {
            self.edit(world, |trial| trial.is_ominous = ominous)?;
            self.state_mut()
                .block
                .properties
                .insert("ominous".into(), ominous.to_string());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Vault {
    activation_range: f64,
    deactivation_range: f64,
    pub key_item: ItemStack,
    pub loot_table: String,
    pub displayed_loot_table: Option<String>,
    pub next_state_update_time: i64,
    rewarded_players: VecDeque<Uuid>,
    pub connected_players: BTreeSet<Uuid>,
    pub displayed_item: Option<ItemStack>,
}
pub type CraftVault = CraftBlockEntityState<Vault>;

impl Default for Vault {
    fn default() -> Self {
        Self {
            activation_range: 4.0,
            deactivation_range: 4.5,
            key_item: ItemStack {
                item: "minecraft:trial_key".into(),
                count: 1,
                components: Compound::new(),
            },
            loot_table: "minecraft:chests/trial_chambers/reward".into(),
            displayed_loot_table: None,
            next_state_update_time: 0,
            rewarded_players: VecDeque::new(),
            connected_players: BTreeSet::new(),
            displayed_item: None,
        }
    }
}

impl Vault {
    pub const REWARDED_PLAYER_LIMIT: usize = 128;
    pub fn activation_range(&self) -> f64 {
        self.activation_range
    }
    pub fn deactivation_range(&self) -> f64 {
        self.deactivation_range
    }

    pub fn set_activation_range(&mut self, range: f64) -> bool {
        if !range.is_finite() || range > self.deactivation_range {
            return false;
        }
        self.activation_range = range;
        true
    }
    pub fn set_deactivation_range(&mut self, range: f64) -> bool {
        if !range.is_finite() || range < self.activation_range {
            return false;
        }
        self.deactivation_range = range;
        true
    }
    pub fn rewarded_players(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.rewarded_players.iter().copied()
    }
    pub fn add_rewarded_player(&mut self, player: Uuid) -> bool {
        if self.rewarded_players.contains(&player) {
            return false;
        }
        if self.rewarded_players.len() >= Self::REWARDED_PLAYER_LIMIT {
            self.rewarded_players.pop_front();
        }
        self.rewarded_players.push_back(player);
        true
    }
    pub fn remove_rewarded_player(&mut self, player: Uuid) -> bool {
        let Some(index) = self.rewarded_players.iter().position(|id| *id == player) else {
            return false;
        };
        self.rewarded_players.remove(index);
        true
    }
}

pub trait SpawnerWorld: BlockWorld {
    fn spawner_has_nearby_player(&self, at: CraftBlock) -> bool;
    fn reset_spawner_timer(&mut self, at: CraftBlock);
    fn set_next_spawn_data(&mut self, at: CraftBlock, entry: SpawnEntry);
}

impl CraftCreatureSpawner {
    pub fn is_activated(&self, world: &impl SpawnerWorld) -> bool {
        self.state()
            .handle()
            .is_some_and(|at| world.spawner_has_nearby_player(at))
    }

    pub fn reset_timer(&self, world: &mut impl SpawnerWorld) -> Result<(), BlockError> {
        let at = self.state().handle().ok_or(BlockError::Unplaced)?;
        let tile = world.block_entity(at).ok_or(BlockError::Unavailable)?;
        if tile.snapshot.data.kind() != BlockEntityKind::CreatureSpawner {
            return Err(BlockError::WrongEntity);
        }
        world.reset_spawner_timer(at);
        Ok(())
    }
}
