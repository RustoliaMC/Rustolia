//! `org.bukkit.spawner` spawner contracts.
//!
//! [`BaseSpawner`] holds the spawner state common to regular and trial
//! spawners; [`Spawner`] adds the vanilla mob-spawner tuning, and
//! [`TrialSpawnerConfiguration`] adds the trial-chambers reward behaviour. A
//! spawn entry ([`SpawnerEntry`]) is an entity id plus weight and optional rule.

/// A single potential spawn (`Spawner.SpawnerEntry`). The entity is an opaque
/// id; `weight` is the selection weight and `spawn_rule` an opaque rule id.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpawnerEntry {
    entity_type: String,
    weight: i32,
    spawn_rule: Option<String>,
}

impl SpawnerEntry {
    /// Build a spawn entry.
    pub fn new(entity_type: &str, weight: i32, spawn_rule: Option<String>) -> Self {
        SpawnerEntry {
            entity_type: entity_type.to_string(),
            weight,
            spawn_rule,
        }
    }

    pub fn entity_type(&self) -> &str {
        &self.entity_type
    }

    pub fn weight(&self) -> i32 {
        self.weight
    }

    pub fn spawn_rule(&self) -> Option<&str> {
        self.spawn_rule.as_deref()
    }
}

/// `BaseSpawner`: state shared by every spawner kind.
pub trait BaseSpawner {
    fn spawned_type(&self) -> Option<&str>;
    fn set_spawned_type(&mut self, creature_type: Option<String>);
    fn delay(&self) -> i32;
    fn set_delay(&mut self, delay: i32);
    fn spawn_range(&self) -> i32;
    fn set_spawn_range(&mut self, range: i32);
    fn potential_spawns(&self) -> &[SpawnerEntry];
    fn add_potential_spawn(&mut self, entry: SpawnerEntry);
    fn set_potential_spawns(&mut self, entries: Vec<SpawnerEntry>);
}

/// `Spawner`: a vanilla mob spawner (`org.bukkit.block.Spawner`).
pub trait Spawner: BaseSpawner {
    fn min_spawn_delay(&self) -> i32;
    fn set_min_spawn_delay(&mut self, delay: i32);
    fn max_spawn_delay(&self) -> i32;
    fn set_max_spawn_delay(&mut self, delay: i32);
    fn spawn_count(&self) -> i32;
    fn set_spawn_count(&mut self, count: i32);
    fn max_nearby_entities(&self) -> i32;
    fn set_max_nearby_entities(&mut self, max: i32);
    fn is_activated(&self) -> bool;
    fn reset_timer(&mut self);
}

/// `TrialSpawnerConfiguration`: the trial-chambers spawner configuration,
/// including the weighted loot-table reward map.
pub trait TrialSpawnerConfiguration: BaseSpawner {
    fn base_spawns_before_cooldown(&self) -> f32;
    fn set_base_spawns_before_cooldown(&mut self, amount: f32);
    fn base_simultaneous_entities(&self) -> f32;
    fn set_base_simultaneous_entities(&mut self, amount: f32);
    fn additional_spawns_before_cooldown(&self) -> f32;
    fn set_additional_spawns_before_cooldown(&mut self, amount: f32);
    fn additional_simultaneous_entities(&self) -> f32;
    fn set_additional_simultaneous_entities(&mut self, amount: f32);
    fn possible_rewards(&self) -> &[(String, i32)];
    fn add_possible_reward(&mut self, table: &str, weight: i32);
    fn remove_possible_reward(&mut self, table: &str);
    fn set_possible_rewards(&mut self, rewards: Vec<(String, i32)>);
}
