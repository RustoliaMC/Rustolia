use std::collections::{BTreeMap, BTreeSet};

use super::super::material::{DyeColor, Material};
use super::spawner::{EntitySnapshot, SpawnerEntry};
use super::*;

pub trait Nameable {
    fn custom_name(&self) -> Option<&Component>;
    fn set_custom_name(&mut self, name: Option<Component>);
}

pub trait Inventory {
    fn contents(&self) -> &[Option<ItemStack>];
    fn contents_mut(&mut self) -> &mut [Option<ItemStack>];
}

impl Inventory for Vec<Option<ItemStack>> {
    fn contents(&self) -> &[Option<ItemStack>] {
        self
    }
    fn contents_mut(&mut self) -> &mut [Option<ItemStack>] {
        self
    }
}

pub trait TileStateInventoryHolder: TileState {
    type Inventory: Inventory + ?Sized;

    /// The live inventory for a placed state, otherwise its captured inventory.
    fn inventory(&self) -> &Self::Inventory;
    fn inventory_mut(&mut self) -> &mut Self::Inventory;
    fn snapshot_inventory(&self) -> &Self::Inventory;
    fn snapshot_inventory_mut(&mut self) -> &mut Self::Inventory;
}

pub trait Lockable {
    fn is_locked(&self) -> bool;
    fn lock(&self) -> &str;
    fn set_lock(&mut self, key: Option<&str>);
    fn set_lock_item(&mut self, key: Option<&ItemStack>);
}

pub trait Lidded {
    fn open(&mut self);
    fn close(&mut self);
    fn is_open(&self) -> bool;
}

pub trait LockableTileState: TileState + Lockable + Nameable {}
impl<T: TileState + Lockable + Nameable + ?Sized> LockableTileState for T {}

pub trait Container: LockableTileState + TileStateInventoryHolder {}
impl<T: LockableTileState + TileStateInventoryHolder + ?Sized> Container for T {}

pub trait Lootable {
    fn loot_table(&self) -> Option<&NamespacedKey>;
    fn set_loot_table(&mut self, table: Option<NamespacedKey>);
    fn loot_seed(&self) -> i64;
    fn set_loot_seed(&mut self, seed: i64);
}
pub trait LootableBlockInventory: Lootable {
    fn loot_block(&self) -> Option<Box<dyn Block>>;
    fn is_refill_enabled(&self) -> bool;
    fn has_been_filled(&self) -> bool;
    fn can_player_loot(&self, player: Uuid) -> bool;
    fn has_player_looted(&self, player: Uuid) -> bool;
    fn last_looted(&self, player: Uuid) -> Option<i64>;
    fn set_has_player_looted(&mut self, player: Uuid, looted: bool) -> bool;
    fn has_pending_refill(&self) -> bool;
    fn last_filled(&self) -> i64;
    fn next_refill(&self) -> i64;
    fn set_next_refill(&mut self, time: i64) -> i64;
}

pub trait Banner: TileState + Nameable {
    fn base_color(&self) -> DyeColor;
    fn set_base_color(&mut self, color: DyeColor);
    fn patterns(&self) -> &[Pattern];
    fn set_patterns(&mut self, patterns: Vec<Pattern>);
    fn add_pattern(&mut self, pattern: Pattern);
    fn pattern(&self, index: usize) -> Option<&Pattern> {
        self.patterns().get(index)
    }
    fn remove_pattern(&mut self, index: usize) -> Option<Pattern>;
    fn set_pattern(&mut self, index: usize, pattern: Pattern) -> Option<Pattern>;
    fn number_of_patterns(&self) -> usize {
        self.patterns().len()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PotionEffect {
    pub kind: NamespacedKey,
    pub duration: i32,
    pub amplifier: i32,
    pub ambient: bool,
    pub particles: bool,
    pub icon: bool,
}
pub trait Beacon: LockableTileState {
    fn entities_in_range(&self) -> Vec<EntityId>;
    fn tier(&self) -> i32;
    fn primary_effect(&self) -> Option<PotionEffect>;
    fn set_primary_effect(&mut self, effect: Option<NamespacedKey>);
    fn secondary_effect(&self) -> Option<PotionEffect>;
    fn set_secondary_effect(&mut self, effect: Option<NamespacedKey>);
    fn effect_range(&self) -> f64;
    fn set_effect_range(&mut self, range: f64);
    fn reset_effect_range(&mut self);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BedColorError;
impl std::fmt::Display for BedColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a bed's color is determined by its block type")
    }
}
impl std::error::Error for BedColorError {}
pub trait Bed: TileState {
    fn color(&self) -> DyeColor;
    fn set_color(&mut self, _color: DyeColor) -> Result<(), BedColorError> {
        Err(BedColorError)
    }
}
pub trait Bell: TileState {
    fn ring(&mut self, entity: Option<EntityId>, direction: Option<BlockFace>) -> bool;
    fn is_shaking(&self) -> bool;
    fn shaking_ticks(&self) -> i32;
    fn is_resonating(&self) -> bool;
    fn resonating_ticks(&self) -> i32;
}
pub trait BrewingStand: Container {
    fn brewing_time(&self) -> i32;
    fn set_brewing_time(&mut self, ticks: i32);
    fn recipe_brew_time(&self) -> i32;
    fn set_recipe_brew_time(&mut self, ticks: i32);
    fn fuel_level(&self) -> i32;
    fn set_fuel_level(&mut self, level: i32);
}
pub trait Chest: Container + Lidded + LootableBlockInventory {
    fn block_inventory(&self) -> &Self::Inventory;
    fn block_inventory_mut(&mut self) -> &mut Self::Inventory;
    fn is_blocked(&self) -> bool;
}
pub trait EnderChest: Lidded + TileState {
    fn is_blocked(&self) -> bool;
}

pub trait Furnace: Container {
    fn burn_time(&self) -> i16;
    fn set_burn_time(&mut self, time: i16);
    fn cook_time(&self) -> i16;
    fn set_cook_time(&mut self, time: i16);
    fn cook_time_total(&self) -> i32;
    fn set_cook_time_total(&mut self, time: i32);
    fn recipes_used(&self) -> &BTreeMap<NamespacedKey, i32>;
    fn set_recipes_used(&mut self, recipes: BTreeMap<NamespacedKey, i32>);
    fn cook_speed_multiplier(&self) -> f64;
    fn set_cook_speed_multiplier(&mut self, multiplier: f64);
    fn recipe_used_count(&self, recipe: &NamespacedKey) -> i32 {
        self.recipes_used().get(recipe).copied().unwrap_or(0)
    }
    fn has_recipe_used_count(&self, recipe: &NamespacedKey) -> bool {
        self.recipes_used().contains_key(recipe)
    }
    fn set_recipe_used_count(&mut self, recipe: NamespacedKey, count: i32);
}
pub trait Hopper: Container + LootableBlockInventory {
    fn transfer_cooldown(&self) -> i32;
    fn set_transfer_cooldown(&mut self, cooldown: i32);
}
pub trait Lectern: TileStateInventoryHolder {
    fn page(&self) -> i32;
    fn set_page(&mut self, page: i32);
}
pub trait EntityBlockStorage: TileState {
    type Entity;
    fn is_full(&self) -> bool;
    fn entity_count(&self) -> i32;
    fn max_entities(&self) -> i32;
    fn set_max_entities(&mut self, max: i32);
    fn release_entities(&mut self) -> Vec<Self::Entity>;
    fn add_entity(&mut self, entity: Self::Entity);
    fn clear_entities(&mut self);
}
pub trait SculkSensor: TileState {
    fn last_vibration_frequency(&self) -> i32;
    fn set_last_vibration_frequency(&mut self, frequency: i32);
    fn listener_range(&self) -> i32;
    fn set_listener_range(&mut self, range: i32);
}
pub trait SculkCatalyst: TileState {
    fn bloom_at(&mut self, position: Vector, charge: i32);
    fn bloom(&mut self, block: &dyn Block, charge: i32) {
        self.bloom_at(block.position().map(f64::from), charge);
    }
}
pub trait SculkShrieker: TileState {
    fn warning_level(&self) -> i32;
    fn set_warning_level(&mut self, level: i32);
    fn try_shriek(&mut self, player: Option<PlayerId>);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkullType {
    Skeleton,
    Wither,
    Zombie,
    Player,
    Creeper,
    Dragon,
    Piglin,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayerProfile {
    pub id: Option<Uuid>,
    pub name: Option<String>,
    pub properties: Vec<ProfileProperty>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolvableProfile {
    Static(PlayerProfile),
    Dynamic(PlayerProfile),
}
pub trait Skull: TileState + Nameable {
    fn profile(&self) -> Option<&ResolvableProfile>;
    fn set_profile(&mut self, profile: Option<ResolvableProfile>);
    fn has_owner(&self) -> bool;
    fn owner(&self) -> Option<&str>;
    fn set_owner(&mut self, name: Option<&str>) -> bool;
    fn owning_player(&self) -> Option<PlayerProfile>;
    fn set_owning_player(&mut self, player: PlayerProfile);
    fn player_profile(&self) -> Option<&PlayerProfile>;
    fn set_player_profile(&mut self, profile: PlayerProfile);
    fn owner_profile(&self) -> Option<&PlayerProfile>;
    fn set_owner_profile(&mut self, profile: Option<PlayerProfile>);
    fn note_block_sound(&self) -> Option<&NamespacedKey>;
    fn set_note_block_sound(&mut self, sound: Option<NamespacedKey>);
    fn rotation(&self) -> BlockFace;
    fn set_rotation(&mut self, rotation: BlockFace);
    fn skull_type(&self) -> SkullType;
    fn set_skull_type(&mut self, skull_type: SkullType);
}

pub trait BaseSpawner {
    fn spawned_type(&self) -> Option<&NamespacedKey>;
    fn set_spawned_type(&mut self, kind: Option<NamespacedKey>);
    fn delay(&self) -> i32;
    fn set_delay(&mut self, delay: i32);
    fn required_player_range(&self) -> i32;
    fn set_required_player_range(&mut self, range: i32);
    fn spawn_range(&self) -> i32;
    fn set_spawn_range(&mut self, range: i32);
    fn spawned_entity(&self) -> Option<&EntitySnapshot>;
    fn set_spawned_entity(&mut self, snapshot: Option<EntitySnapshot>);
    fn set_spawned_entry(&mut self, entry: SpawnerEntry);
    fn potential_spawns(&self) -> &[SpawnerEntry];
    fn set_potential_spawns(&mut self, entries: Vec<SpawnerEntry>);
    fn add_potential_spawn(&mut self, entry: SpawnerEntry);
}
pub trait TrialSpawnerConfiguration: BaseSpawner {
    fn base_spawns_before_cooldown(&self) -> f32;
    fn set_base_spawns_before_cooldown(&mut self, amount: f32);
    fn base_simultaneous_entities(&self) -> f32;
    fn set_base_simultaneous_entities(&mut self, amount: f32);
    fn additional_spawns_before_cooldown(&self) -> f32;
    fn set_additional_spawns_before_cooldown(&mut self, amount: f32);
    fn additional_simultaneous_entities(&self) -> f32;
    fn set_additional_simultaneous_entities(&mut self, amount: f32);
    fn possible_rewards(&self) -> &BTreeMap<NamespacedKey, i32>;
    fn add_possible_reward(&mut self, table: NamespacedKey, weight: i32);
    fn remove_possible_reward(&mut self, table: &NamespacedKey);
    fn set_possible_rewards(&mut self, rewards: BTreeMap<NamespacedKey, i32>);
}
pub trait TrialSpawner: TileState {
    fn cooldown_end(&self) -> i64;
    fn set_cooldown_end(&mut self, ticks: i64);
    fn next_spawn_attempt(&self) -> i64;
    fn set_next_spawn_attempt(&mut self, ticks: i64);
    fn cooldown_length(&self) -> i32;
    fn set_cooldown_length(&mut self, ticks: i32);
    fn required_player_range(&self) -> i32;
    fn set_required_player_range(&mut self, range: i32);
    fn tracked_players(&self) -> Vec<PlayerId>;
    fn is_tracking_player(&self, player: PlayerId) -> bool;
    fn start_tracking_player(&mut self, player: PlayerId);
    fn stop_tracking_player(&mut self, player: PlayerId);
    fn tracked_entities(&self) -> Vec<EntityId>;
    fn is_tracking_entity(&self, entity: EntityId) -> bool;
    fn start_tracking_entity(&mut self, entity: EntityId);
    fn stop_tracking_entity(&mut self, entity: EntityId);
    fn is_ominous(&self) -> bool;
    fn set_ominous(&mut self, ominous: bool);
    fn normal_configuration(&self) -> &dyn TrialSpawnerConfiguration;
    fn normal_configuration_mut(&mut self) -> &mut dyn TrialSpawnerConfiguration;
    fn ominous_configuration(&self) -> &dyn TrialSpawnerConfiguration;
    fn ominous_configuration_mut(&mut self) -> &mut dyn TrialSpawnerConfiguration;
}
pub trait Vault: TileState {
    fn activation_range(&self) -> f64;
    fn set_activation_range(&mut self, range: f64);
    fn deactivation_range(&self) -> f64;
    fn set_deactivation_range(&mut self, range: f64);
    fn key_item(&self) -> &ItemStack;
    fn set_key_item(&mut self, item: ItemStack);
    fn loot_table(&self) -> &NamespacedKey;
    fn set_loot_table(&mut self, table: NamespacedKey);
    fn displayed_loot_table(&self) -> Option<&NamespacedKey>;
    fn set_displayed_loot_table(&mut self, table: Option<NamespacedKey>);
    fn next_state_update_time(&self) -> i64;
    fn set_next_state_update_time(&mut self, time: i64);
    fn rewarded_players(&self) -> Vec<Uuid>;
    fn add_rewarded_player(&mut self, player: Uuid) -> bool;
    fn remove_rewarded_player(&mut self, player: Uuid) -> bool;
    fn has_rewarded_player(&self, player: Uuid) -> bool;
    fn connected_players(&self) -> &BTreeSet<Uuid>;
    fn has_connected_player(&self, player: Uuid) -> bool {
        self.connected_players().contains(&player)
    }
    fn displayed_item(&self) -> &ItemStack;
    fn set_displayed_item(&mut self, item: ItemStack);
}
pub trait CalibratedSculkSensor: SculkSensor {}
pub trait Comparator: TileState {}
pub trait DaylightDetector: TileState {}
pub trait EnchantingTable: TileState + Nameable {}
pub trait HangingSign: Sign {}
pub trait Jigsaw: TileState {}
pub trait TestBlock: TileState {}
pub trait TestInstanceBlock: TileState {}
pub trait SuspiciousSand: BrushableBlock {}

pub trait Barrel: Container + LootableBlockInventory + Lidded {}
pub trait Beehive: EntityBlockStorage {
    fn flower(&self) -> Option<Location>;
    fn set_flower(&mut self, location: Option<Location>);
    fn is_sedated(&self) -> bool;
}
pub trait BlastFurnace: Furnace {}
pub trait BrushableBlock: Lootable + TileState {
    fn item(&self) -> &ItemStack;
    fn set_item(&mut self, item: Option<ItemStack>);
}
pub trait Campfire: TileState {
    fn size(&self) -> usize;
    fn item(&self, slot: usize) -> Option<&ItemStack>;
    fn set_item(&mut self, slot: usize, item: Option<ItemStack>);
    fn cook_time(&self, slot: usize) -> i32;
    fn set_cook_time(&mut self, slot: usize, time: i32);
    fn cook_time_total(&self, slot: usize) -> i32;
    fn set_cook_time_total(&mut self, slot: usize, time: i32);
    fn stop_cooking(&mut self);
    fn start_cooking(&mut self);
    fn stop_cooking_slot(&mut self, slot: usize) -> bool;
    fn start_cooking_slot(&mut self, slot: usize) -> bool;
    fn is_cooking_disabled(&self, slot: usize) -> bool;
}
pub trait ChiseledBookshelf: TileStateInventoryHolder {
    fn last_interacted_slot(&self) -> i32;
    fn set_last_interacted_slot(&mut self, slot: i32);
    fn slot_at(&self, position: Vector) -> Option<usize>;
}
pub trait CommandBlock: TileState {
    fn command(&self) -> &str;
    fn set_command(&mut self, command: Option<&str>);
    fn name(&self) -> &Component;
    fn set_name(&mut self, name: Option<Component>);
    fn legacy_name(&self) -> &str;
    fn set_legacy_name(&mut self, name: Option<&str>);
}
pub trait Conduit: TileState {
    fn is_active(&self) -> bool;
    fn is_hunting(&self) -> bool;
    fn frame_blocks(&self) -> Vec<BlockLocation>;
    fn frame_block_count(&self) -> usize;
    fn range(&self) -> i32;
    fn target(&self) -> Option<EntityId>;
    fn set_target(&mut self, target: Option<EntityId>) -> bool;
    fn has_target(&self) -> bool {
        self.target().is_some()
    }
    fn hunting_area(&self) -> BoundingBox;
}
pub trait CopperGolemStatue: TileState {}
pub trait Crafter: Container + LootableBlockInventory {
    fn crafting_ticks(&self) -> i32;
    fn set_crafting_ticks(&mut self, ticks: i32);
    fn is_slot_disabled(&self, slot: usize) -> bool;
    fn set_slot_disabled(&mut self, slot: usize, disabled: bool);
    fn is_triggered(&self) -> bool;
    fn set_triggered(&mut self, triggered: bool);
}
pub trait CreakingHeart: TileState {
    fn creaking(&self) -> Option<EntityId>;
    fn set_creaking(&mut self, entity: Option<EntityId>);
    fn spawn_creaking(&mut self) -> Option<EntityId>;
    fn spread_resin(&mut self) -> Option<Location>;
}
pub trait CreatureSpawner: TileState + BaseSpawner {
    fn set_creature_type_by_name(&mut self, name: Option<&str>);
    fn creature_type_name(&self) -> &str;
    fn min_spawn_delay(&self) -> i32;
    fn set_min_spawn_delay(&mut self, delay: i32);
    fn max_spawn_delay(&self) -> i32;
    fn set_max_spawn_delay(&mut self, delay: i32);
    fn spawn_count(&self) -> i32;
    fn set_spawn_count(&mut self, count: i32);
    fn max_nearby_entities(&self) -> i32;
    fn set_max_nearby_entities(&mut self, count: i32);
    fn is_activated(&self) -> bool;
    fn reset_timer(&mut self);
    fn set_spawned_item(&mut self, item: ItemStack);
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PotSide {
    Back,
    Left,
    Right,
    Front,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WobbleStyle {
    Positive,
    Negative,
}
pub trait DecoratedPot: TileStateInventoryHolder + Lootable {
    fn set_sherd(&mut self, side: PotSide, sherd: Option<Material>);
    fn sherd(&self, side: PotSide) -> Material;
    fn sherds(&self) -> BTreeMap<PotSide, Material>;
    fn shards(&self) -> Vec<Material>;
    fn start_wobble(&mut self, style: WobbleStyle);
}
pub trait Dispenser: Container + LootableBlockInventory {
    fn projectile_source(&self) -> Option<BlockLocation>;
    fn dispense(&mut self) -> bool;
}
pub trait DoubleChest {
    type Inventory: Inventory + ?Sized;

    fn inventory(&self) -> &Self::Inventory;
    fn left_side(&self, use_snapshot: bool) -> Option<Box<dyn BlockState>>;
    fn right_side(&self, use_snapshot: bool) -> Option<Box<dyn BlockState>>;
    fn location(&self) -> Option<Location>;
    fn world(&self) -> Option<WorldId> {
        self.location()?.world
    }
}
pub trait Dropper: Container + LootableBlockInventory {
    fn drop_item(&mut self);
}
pub trait EndGateway: TileState {
    fn exit_location(&self) -> Option<Location>;
    fn set_exit_location(&mut self, location: Option<Location>);
    fn is_exact_teleport(&self) -> bool;
    fn set_exact_teleport(&mut self, exact: bool);
    fn age(&self) -> i64;
    fn set_age(&mut self, age: i64);
}
pub trait Jukebox: TileStateInventoryHolder {
    fn playing(&self) -> Material;
    fn set_playing(&mut self, record: Option<Material>);
    fn has_record(&self) -> bool;
    fn record(&self) -> &ItemStack;
    fn set_record(&mut self, record: Option<ItemStack>);
    fn is_playing(&self) -> bool;
    fn start_playing(&mut self) -> bool;
    fn stop_playing(&mut self);
    fn eject(&mut self) -> bool;
}
pub trait PotentSulfur: TileState {}
pub trait Shelf: TileStateInventoryHolder {}
pub trait ShulkerBox: Container + LootableBlockInventory + Lidded {
    fn color(&self) -> Option<DyeColor>;
}
pub trait Smoker: Furnace {}
