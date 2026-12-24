//! Living entities are mutated only on the region that owns their chunk.
//! Readers see an immutable slice per chunk. A move replaces both slices in
//! a single publication, including on the tick before a split or unload.
use super::*;
use crate::auxiliary::EntityPose;
use crate::chunk_wire::ChunkIds;
use crate::fluids::Fluids;
use crate::loot::{LiveLootLocation, LiveReward};
use crate::mobs::{BeforeExtinguish, Kind, Mob};
use crate::play::game::advancements::gameplay::{
    Damage as CriterionDamage, Entity as CriterionEntity, OwnerEvent, Source as CriterionSource,
};
use crate::properties::Difficulty;
use std::collections::HashSet;
use std::sync::atomic::AtomicI32;

mod index;
use index::EntityIndex;
mod alerts;
mod allays;
mod armor_stands;
mod displays;
pub(in crate::play) use displays::Display;
mod attributes;
mod bat;
mod command_ride;
#[cfg(test)]
mod death_loot;
mod harm;
#[cfg(test)]
mod live_loot_tests;
mod phantom;
mod protection;
mod reinforcement;
mod spyglass;
mod summon;
pub(in crate::play) use summon::SummonOutcome;
mod view;
mod waypoints;
pub(in crate::play) use armor_stands::{ArmorStand, StandAction, StandReply};
pub(crate) use summon::can_summon;
mod arrows;
pub(in crate::play) use arrows::ArrowReply;
pub use arrows::ArrowSource;
mod bees;
mod blaze;
mod breeze;
mod construct;
mod copper;
mod cure_effect;
mod dispensed;
mod nether;
pub(in crate::play) mod pick;
mod piglin;
pub(super) mod portal;
mod portal_piglin;
pub use blaze::FireballHit;
mod boats;
use boats::CartCommand;
pub(in crate::play) use boats::{Boat, CommandMetadata};
mod breeding;
mod bullets;
mod merchant;
mod move_guard;
mod vault;
pub(in crate::play) use bullets::{Bullet, BulletHit};
pub(super) mod cauldrons;
mod cloud;
pub(in crate::play) use cloud::{CloudPulse, CloudSnapshot};
mod cloud_apply;
mod cloud_overlap;
mod contact;
mod conversion;
mod cramming;
mod creeper;
mod creeper_blast;
mod crystals;
mod cure;
mod reputation;
mod terrain_ids;
pub(in crate::play) use crystals::Crystal;
mod creaking;
mod egg_goal;
mod eggs;
mod enderman;
mod endermite;
mod equine;
mod exposure;
pub(super) use exposure::EyeLight;
mod eyes;
mod falling;
mod fang_damage;
mod fangs;
mod ominous;
mod placed_crystals;
pub(super) mod tnt;
mod wither;
pub(in crate::play) use falling::Falling;
mod falling_damage;
mod family;
mod fireworks;
mod raids;
mod village;
mod wandering;
pub(super) use village::Sites;
mod cushions;
mod decorations;
mod frames;
mod name_tag;
mod paintings;
pub(in crate::play) use cushions::{Cushion, CushionPlacement};
pub(in crate::play) use paintings::Painting;
mod residents;
pub(in crate::play) use frames::{Frame, FrameAction, FrameResult};
mod ghastling;
mod grazing;
mod hearts;
pub(super) use hearts::{Hearts, heart_protects};
mod hives;
pub(super) use hives::Hives;
mod growth;
mod hatch;
mod husbandry;
mod illagers;
mod infestation;
mod jockey;
mod ravager;
mod shrieker;
mod skeleton_trap;
mod warden;
pub(in crate::play) use husbandry::{AnimalAction, AnimalUse, PetReply};
mod fishing;
mod landing;
mod leads;
mod trader_llama;
pub(in crate::play) use leads::{KnotAction, LeadUse};
mod lightning;
mod mounts;
pub(in crate::play) use mounts::Parked;
mod natural;
mod nearby;
pub(super) use natural::{Claim, SpawnBounds, claims, spawn_bounds};
mod oozing;
mod pearl_log;
mod pearl_save;
mod piston;
mod population;
mod powder;
mod shulker;
mod shulker_support;
mod silverfish;
mod sniffer;
mod snow;
mod sonic;
mod sounds;
mod spawner;
mod splash;
mod splash_hook;
mod sulfur;
mod sun_flee;
pub(super) use spawner::Spawners;
mod store;
mod sweep;
mod tempt;
mod thrown;
mod thrown_mobs;
use sweep::Impact;
pub(in crate::play) use sweep::Sweep;
mod conduit;
mod enderman_blocks;
mod fish;
mod fish_bucket;
mod puffer_state;
mod shoulder;
mod weaving;
mod wind;
mod wind_event;
mod witch_potion;
mod wither_break;
pub(in crate::play) use wind::Gust;
pub(super) use wind::rays as explosion_rays;
mod plugin_entities;
mod targeting;
#[cfg(test)]
mod tick_tests;
mod wolf;
mod wolf_event;
mod wool;
mod xp_bottle;

const FIRST_ID: i32 = 1 << 28;
const END_ID: i32 = 1 << 29; // Ground items and XP orbs start here.

impl Chunks {
    pub(super) fn ticks_entities(&self, live: &TickWorld, key: ChunkPos) -> bool {
        self.contains_key(&key)
            && live.owns(key)
            && live
                .tick_readiness(key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
    }

    // Outside the scheduler's column scope the key list falls back to all
    // visible columns. Check readiness before cloning even a single group.
    pub(super) fn entity_groups<T: Clone>(
        &self,
        live: &TickWorld,
        index: &HashMap<ChunkPos, T>,
    ) -> Vec<(ChunkPos, T)> {
        if index.is_empty() {
            return Vec::new();
        }
        self.entity_ticking_keys()
            .iter()
            .filter_map(|&key| {
                let group = index.get(&key)?;
                self.ticks_entities(live, key).then(|| (key, group.clone()))
            })
            .collect()
    }
}

// Only source columns were simulated in full. Other destinations contain
// arrivals only and may already have dormant residents.
pub(super) fn publish_groups<T: Clone>(
    index: &mut HashMap<ChunkPos, Arc<Vec<T>>>,
    sources: impl Iterator<Item = ChunkPos>,
    mut next: HashMap<ChunkPos, Vec<T>>,
) {
    for key in sources {
        if let Some(group) = next.remove(&key).filter(|g| !g.is_empty()) {
            index.insert(key, Arc::new(group));
        } else {
            index.remove(&key);
        }
    }
    for (key, group) in next {
        if !group.is_empty() {
            Arc::make_mut(index.entry(key).or_default()).extend(group);
        }
    }
}

#[derive(Default)]
struct State {
    waypoints: waypoints::Catalog,
    by_chunk: HashMap<ChunkPos, Arc<Vec<Mob>>>,
    // Only Nether levels need distant biome charge sources.
    charge_columns: Option<HashSet<ChunkPos>>,
    portal_arrivals: HashMap<ChunkPos, (u16, Arc<Subscribers>)>,
    parked: HashMap<[u8; 16], Parked>,
    mounted_generation: store::Mounted,
    // Retain terminal metadata briefly for observers that missed the
    // death tick, particularly with remove-red-death-animation enabled.
    removed: VecDeque<Mob>,
}

pub(super) fn prepare_saved_mob(
    mob: &mut Mob,
    registry: &RegistrySnapshot,
    dimension: crate::level::BuiltinDimension,
) -> io::Result<()> {
    if registry
        .id("minecraft:entity_type", mob.kind.id())
        .is_none()
    {
        return Err(invalid("saved mob absent from active registry"));
    }
    if matches!(
        mob.kind,
        Kind::Villager | Kind::ZombieVillager | Kind::WanderingTrader
    ) {
        mob.villager.set_dimension(dimension)?;
        mob.villager.trades.validate(registry)?;
        for stack in mob.villager.inventory.iter().flatten() {
            if !crate::menu::supported_with_registry(stack, registry) {
                return Err(invalid("invalid saved villager inventory"));
            }
        }
    }
    if let Some(stacks) = &mob.pillager_inventory {
        for stack in stacks.iter() {
            crate::menu::metadata(registry, stack)?;
        }
    }
    if matches!(mob.kind, Kind::Witch | Kind::CopperGolem)
        && let Some(stack) = mob.carried_item()
    {
        crate::menu::metadata(registry, stack)?;
    }
    if mob.kind == Kind::CopperGolem
        && let Some(poppy) = &mob.saddle
    {
        crate::menu::metadata(registry, poppy)?;
    }
    if let Some(item) = mob.mouth.as_deref() {
        if !crate::menu::supported_with_registry(item, registry) {
            return Err(invalid("unsupported animal mouth stack"));
        }
        crate::menu::metadata(registry, item)?;
    }
    for stack in mob.allay.held.iter().chain(&mob.allay.cargo) {
        if !crate::menu::supported_with_registry(stack, registry) {
            return Err(invalid("invalid allay item"));
        }
        crate::menu::metadata(registry, stack)?;
    }
    if let Some(armor) = &mob.wolf.armor {
        crate::menu::metadata(registry, armor)?;
    }
    if mob.kind.horse_family() || mob.kind.nautilus() || mob.kind == Kind::HappyGhast {
        for stack in mob
            .horse
            .slots
            .iter()
            .flatten()
            .chain(mob.horse.armor.iter())
            .chain(mob.saddle.iter())
        {
            crate::menu::metadata(registry, stack)?;
        }
    }
    Ok(())
}

impl State {
    fn insert(&mut self, mob: Mob) {
        if mob.attributes.has(crate::attributes::Key::Transmit) {
            self.waypoints.changed(true);
        }
        if let Some(columns) = &mut self.charge_columns
            && natural::charge_candidate(&mob)
        {
            columns.insert(mob.pose.chunk());
        }
        Arc::make_mut(self.by_chunk.entry(mob.pose.chunk()).or_default()).push(mob);
    }

    // Death retains the actor for tracking, so a batch normally replaces
    // each slot in place. A callback may have discarded a resident and
    // shifted later slots. Never overwrite a different identity.
    fn publish_impact(
        &mut self,
        Impact {
            pos, index, mob, ..
        }: Impact,
    ) -> bool {
        let Some(members) = self.by_chunk.get_mut(&pos) else {
            return false;
        };
        let same = |m: &Mob| m.id == mob.id && m.uuid == mob.uuid;
        let index = if members.get(index).is_some_and(same) {
            index
        } else if let Some(current) = members.iter().position(same) {
            current
        } else {
            return false;
        };
        let killed = mob.health <= 0.;
        Arc::make_mut(members)[index] = mob;
        killed
    }
}

/// None skips this stage. An empty batch records that a pass generated no
/// residents, so it must not run again when the chunk comes back into view.
pub(super) struct Population {
    cell: ChunkPos,
    structure: Option<Vec<Mob>>,
    carts: Vec<Boat>,
    stands: Vec<ArmorStand>,
    animals: Option<Vec<Mob>>,
}

type StriderTemperatureEvents =
    Box<dyn Fn(i32, crate::play::HitMob, bool, Arc<ChunkData>, &Arc<TickWorld>) -> bool + Send + Sync>;

pub(super) struct Simulation {
    in_place_java: bool,
    pub(super) treasure: Arc<treasure::Treasure>,
    vaults_enabled: bool,
    pub(super) dimension: crate::level::BuiltinDimension,
    pub(super) border: Arc<super::border::Live>,
    pub(super) registry: Arc<RegistrySnapshot>,
    biomes: exposure::Biomes,
    thunder_chance: i32,
    skeleton_horse_chance: f64,
    baby_zombie_movement_modifier: f64,
    wandering_trader: crate::config::WanderingTrader,
    pillager_patrols: crate::config::PillagerPatrols,
    hanging_tick_frequency: u32,
    zombie_villager_infection_chance: Option<f64>,
    zombie_aggressive_towards_villager: bool,
    enable_zombie_pigmen_portal_spawns: bool,
    nerf_pigmen_from_nether_portals: bool,
    mob_spawn_range: i8,
    monster_spawn_max_light_level: u8,
    pub(super) disable_creeper_lingering_effect: bool,
    zombies_target_turtle_eggs: bool,
    piglins_guard_chests: bool,
    parrots_are_unaffected_by_player_movement: bool,
    animal_foods: Option<Arc<crate::consumption::Consumables>>,
    piglin_interests: piglin::Interests,
    spawn_enchanting: crate::mobs::SpawnEnchanting,
    axes: Vec<u32>,
    puffer_safe: Vec<u32>,
    pub(super) piglin_guarded: Vec<u32>,
    phantoms: crate::config::Phantoms,
    pub(super) seed: i64,
    world_spawn: Arc<save::WorldSpawn>,
    wool: wool::Wool,
    pub(super) dirty: Arc<Dirty>,
    pub(super) circuit: Weak<std::sync::OnceLock<circuit::Simulation>>,
    pub(super) targeting: Option<Arc<crate::targeting::Targeting>>,
    forage: grazing::Forage,
    age_lock: Option<super::super::paper_events::AgeLockEvents>,
    dragon_fireball_hit: Option<super::super::paper_events::DragonFireballHitEvents>,
    sheep_dye: Option<super::super::paper_events::SheepDyeEvents>,
    sheep_regrow: Option<super::super::paper_events::SheepRegrowEvents>,
    pub(super) spawner: crate::config::Spawner,
    pub(super) farming: crate::config::Farming,
    combat: crate::config::Combat,
    projectiles: std::sync::RwLock<Arc<thrown::Loading>>,
    default_mode: Arc<Mutex<GameMode>>,
    shots: Mutex<thrown::Shots>,
    clouds: Mutex<cloud::Groups>,
    pub(super) boats: Mutex<HashMap<ChunkPos, Vec<Boat>>>,
    cart_commands: Mutex<Vec<CartCommand>>,
    bullets: Mutex<HashMap<ChunkPos, Vec<Bullet>>>,
    eyes: Mutex<HashMap<ChunkPos, Arc<Vec<eyes::Eye>>>>,
    fangs: Mutex<EntityIndex<fangs::Fang>>,
    warden_signals: Mutex<HashMap<ChunkPos, Vec<warden::Noise>>>,
    raids: Mutex<raids::Raids>,
    ominous: Mutex<EntityIndex<ominous::Spawner>>,
    dispensing: Mutex<ominous::Cache>,
    falls: Mutex<falling::Groups>,
    tnt: Mutex<tnt::Groups>,
    spikes: Mutex<Option<crystals::Spikes>>,
    object_tags: Mutex<store::ObjectTags>,
    frames: Mutex<frames::Frames>,
    cushions: Mutex<EntityIndex<Cushion>>,
    paintings: Mutex<EntityIndex<Painting>>,
    painting_variants: paintings::Variants,
    cushion_events: Option<crate::play::CushionEvents>,
    name_entity_events: Option<crate::play::NameEntityEvents>,
    decoration_events: Option<crate::play::DecorationEvents>,
    stands: Mutex<HashMap<ChunkPos, Vec<ArmorStand>>>,
    displays: Mutex<HashMap<ChunkPos, Vec<Display>>>,
    maps: Option<Arc<crate::maps::MapStore>>,
    placed_crystals: Mutex<placed_crystals::Placed>,
    chain_end_crystal_explosions: bool,
    crystal_chain: Mutex<crystals::Chain>,
    potions: Option<Arc<crate::brewing::Brewing>>,
    pub(super) trees: farming::TreeRules,
    pub(super) aquatic: farming::AquaticRules,
    pub(super) garden: farming::GardenRules,
    pub(super) wither_blocks: farming::WitherBlocks,
    pub(super) lava_barriers: Vec<bool>,
    pub(super) cactus_check_survival_before_growth: bool,
    pub(super) disable_grass_light_checks: bool,
    pub(super) disable_snow_light_checks: bool,
    pub(super) decay_events: Option<DecayEvents>,
    breed_events: Option<events::BreedEvents>,
    fertilize_events: Option<events::FertilizeEvents>,
    turtle_events: Option<events::TurtleEvents>,
    bat_events: Option<events::BatEvents>,
    strider_temperature_events: OnceLock<StriderTemperatureEvents>,
    piglin_barter_events: Option<events::PiglinBarterEvents>,
    phantom_events: Option<events::PhantomEvents>,
    career_events: Option<events::CareerEvents>,
    pub(super) village_defense_events: Option<events::VillageDefenseEvents>,
    villager_item_events: Option<events::VillagerItemEvents>,
    trade_events: Option<crate::play::TradeEvents>,
    villagers: crate::config::Villagers,
    enter_hive_events: Option<events::EnterHiveEvents>,
    regain_events: Option<events::MobRegainEvents>,
    golem_events: Option<events::GolemEvents>,
    copper_sort_events: Option<events::CopperSortEvents>,
    shear_entity_events: Option<events::ShearEntityEvents>,
    cure_effect_events: Option<events::CureEffectEvents>,
    conversion_events: Option<ConversionEvents>,
    slime_split_events: Option<SlimeSplitEvents>,
    slime_spawn_events: Option<SlimeSpawnEvents>,
    creeper_events: Option<events::CreeperEvents>,
    difficulty: Option<Arc<crate::difficulty::SavedDifficulty>>,
    fallback_difficulty: Difficulty,
    pub(super) fire_events: Option<FireEvents>,
    pub(super) form_events: Option<FormEvents>,
    pub(super) block_destroy_events: Option<crate::play::BlockDestroyEvents>,
    pub(super) block_explode_events: Option<events::BlockExplodeEvents>,
    pub(super) crystal_hit_events: Option<events::CrystalHitEvents>,
    boat_damage_events: Option<events::BoatDamageEvents>,
    vehicle_events: Option<events::VehicleEvents>,
    pub(super) entity_explode_events: Option<events::EntityExplodeEvents>,
    pub(super) entity_change_block_events: Option<EntityChangeBlockEvents>,
    pub(super) enderman_attack_events: Option<events::EndermanAttackPlayerEvents>,
    pub(super) pig_zombie_anger_events: Option<events::PigZombieAngerEvents>,
    pub(super) warden_anger: Option<events::WardenAngerEvents>,
    witch_events: Option<events::WitchEvents>,
    pub(super) fish_bucket_events: Option<events::FishBucketEvents>,
    puffer_state_events: Option<events::PufferStateEvents>,
    pub(super) enderman_escape_events: Option<events::EndermanEscapeEvents>,
    pub(super) creeper_prime_events: Option<events::CreeperPrimeEvents>,
    pub(super) entity_teleport_events: Option<events::EntityTeleportEvents>,
    creature_spawn_events: Option<events::CreatureSpawnEvents>,
    pre_spawner_spawn_events: Option<events::PreSpawnerSpawnEvents>,
    spawner_spawn_events: Option<events::SpawnerSpawnEvents>,
    mob_move_events: Option<events::MobMoveEvents>,
    entity_jump_events: Option<events::EntityJumpEvents>,
    pub(super) entity_damage_item_events: Option<events::EntityDamageItemEvents>,
    mob_resurrect_events: Option<events::MobResurrectEvents>,
    spell_events: Option<events::SpellEvents>,
    fang_spawn_events: Option<events::FangSpawnEvents>,
    pub(super) compost_events: Option<events::CompostEvents>,
    shulker_duplicate_events: Option<events::ShulkerDuplicateEvents>,
    pub(super) growth_events: Option<GrowthEvents>,
    pub(super) harvest_events: Option<crate::play::HarvestEvents>,
    egg_hatch_events: Option<EggHatchEvents>,
    water_bottle_events: Option<PotionSplashEvents>,
    potion_splash_events: Option<PotionSplashEvents>,
    cloud_apply_events: Option<CloudApplyEvents>,
    xp_bottle_events: Option<XpBottleEvents>,
    pub(super) gateway_world: std::sync::OnceLock<Weak<World>>,
    portals: portal::Routes,
    block_gateways: bool,
    lightning: Mutex<EntityIndex<lightning::Bolt>>,
    hooks: Mutex<EntityIndex<fishing::Hook>>,
    fishing_events: Option<FishingEvents>,
    leash_events: Option<crate::play::LeashEvents>,
    knot_events: Option<crate::play::KnotEvents>,
    mob_death_events: Option<crate::play::MobDeathEvents>,
    armor_stand_events: Option<crate::play::ArmorStandEvents>,
    horse_events: Option<HorseEvents>,
    wolf_events: Option<WolfEvents>,
    wolf_sit_events: Option<WolfSitEvents>,
    pub(super) piston_events: Option<PistonEvents>,
    pub(super) piston_break_events: Option<PistonBreakEvents>,
    pub(super) plate_events: Option<PlateEvents>,
    pub(super) game_events: Option<GameEvents>,
    pub(super) geyser_events: Option<crate::play::GeyserEvents>,
    pub(super) tnt_events: Option<crate::play::TntEvents>,
    pub(super) raid_events: Option<RaidEvents>,
    pub(super) trial_spawn_events: Option<events::TrialSpawnEvents>,
    pub(super) vault_events: Option<events::VaultEvents>,
    pub(super) sculk_bloom_events: Option<events::SculkBloomEvents>,
    pub(super) sculk: crate::sculk::Rules,
    ride_events: Option<RideEvents>,
    lightning_events: Option<LightningEvents>,
    skeleton_trap_events: Option<events::SkeletonTrapEvents>,
    pub(super) ground_damage_events: Option<GroundDamageEvents>,
    gateway_events: Option<GatewayEvents>,
    projectile_hit_events: Option<ProjectileHitEvents>,
    firework_events: Option<FireworkEvents>,
    arrow_events: Option<events::ArrowEvents>,
    wind_launch_events: Option<events::WindLaunchEvents>,
    wind_prime_events: Option<events::WindPrimeEvents>,
    arrow_pickup_events: Option<events::ArrowPickupEvents>,
    uncertainty: i32,
    pub(super) small_fireball_events: Option<events::SmallFireballEvents>,
    pub(super) fireball_prime_events: Option<events::FireballPrimeEvents>,
    bell_events: Option<BellEvents>,
    target_hit_events: Option<TargetHitEvents>,
    pub(super) dispense_events: Option<DispenseEvents>,
    pub(super) inventory_move_events: Option<InventoryMoveEvents>,
    pub(super) hopper_settings: crate::hopper::Settings,
    tnt_settings: crate::config::TntSettings,
    pub(super) inventory_search_events: Option<InventorySearchEvents>,
    pub(super) inventory_prepare_events: Option<InventoryPrepareEvents>,
    pub(super) inventory_pickup_events: Option<InventoryPickupEvents>,
    pub(super) cauldron_events: Option<events::CauldronEvents>,
    pub(super) owner: Weak<TickWorld>,
    published: super::Index,
    pub(super) dragon: Weak<super::dragon::Runtime>,
    pub(super) fluids: Option<Arc<Fluids>>,
    pub(super) loot: Option<Arc<crate::loot::LootTables>>,
    pub(super) players: PlayerEntities,
    natural_spawn_pass: Mutex<()>,
    spawn_limits: Arc<crate::play::limits::WorldLimits>,
    remove_red_death_animation: bool,
    collision_mode: crate::config::EntityCollisionMode,
    player_cramming: cramming::PlayerSettings,
    pub(super) environment: crate::config::EnvironmentSettings,
    pub(super) vanilla_fixes: crate::config::VanillaFixes,
    pub(super) reload: Arc<super::reload::LiveConfig>,
    disable_signals: bool,
    pub(super) beacon_events: Option<events::BeaconEvents>,
    pub(super) anvil_damage_events: Option<events::AnvilDamageEvents>,
    pub(super) grindstone_events: Option<events::GrindstoneEvents>,
    pub(super) note_events: Option<events::NoteEvents>,
    pub(super) target_events: Option<events::TargetEvents>,
    pub(super) crystal_prime_events: Option<events::CrystalPrimeEvents>,
    pub(super) crafter_events: Option<events::CrafterEvents>,
    pub(super) flower_pot_events: Option<events::FlowerPotEvents>,
    pub(super) campfire_events: Option<events::CampfireEvents>,
    mc30391: bool,
    mc227337: bool,
    prevent_excessive_velocity_move_out_of_region: bool,
    poi_loads: Arc<Mutex<village::PoiLoads>>,
    mc245394: bool,
    pub(super) visuals: crate::config::Visuals,
    sea_level: i32,
    populate: bool,
    natural_spawning: bool,
    pub(super) clock: super::super::time::Time,
    sound_seed: Mutex<crate::random::LegacyRandomSource>,
    // Item and XP drops publish concurrently across regions. Only a paired
    // ground and mob snapshot needs exclusive access.
    pub(super) rewards: std::sync::RwLock<()>,
    next: AtomicI32,
    state: Mutex<State>,
    store: Mutex<Option<store::Store>>,
}

impl Mob {
    fn contact_actor(&self) -> crate::play::HitMob {
        crate::play::HitMob {
            uuid: self.uuid,
            kind: self.kind.id(),
            pose: self.pose,
            health: self.health,
        }
    }

    fn contact_entity(&self) -> crate::play::PlateEntity {
        crate::play::PlateEntity::Mob(self.id, self.contact_actor())
    }
}

impl Simulation {
    pub(super) fn entity_counts(&self, counts: &mut HashMap<ChunkPos, usize>) {
        for (&pos, group) in &self.state.lock().unwrap().by_chunk {
            *counts.entry(pos).or_default() += group.iter().filter(|mob| mob.health > 0.).count();
        }
        // Take only one store lock at a time. Each group represents live
        // entities, independent of the number of viewers tracking them.
        macro_rules! count_groups {
            ($($field:ident),*) => {$(
                for (&pos, group) in self.$field.lock().unwrap().iter() {
                    *counts.entry(pos).or_default() += group.len();
                }
            )*};
        }
        count_groups!(
            boats, stands, displays, shots, clouds, bullets, eyes, falls, tnt
        );
        for frame in self.frames.lock().unwrap().values().flatten() {
            *counts.entry(frame.pose().chunk()).or_default() += 1;
        }
        for painting in self.paintings.lock().unwrap().values() {
            *counts.entry(painting.pose.chunk()).or_default() += 1;
        }
        for cushion in self.cushions.lock().unwrap().values() {
            *counts.entry(cushion.pose.chunk()).or_default() += 1;
        }
        for crystal in self.placed_crystals.lock().unwrap().entities() {
            *counts.entry(crystal.pose.chunk()).or_default() += 1;
        }
    }

    fn gameplay_editable(&self, loaded: &Loaded) -> bool {
        loaded.editable && (!loaded.copied || self.in_place_java)
    }

    pub(super) fn configure_projectiles(&self, settings: &crate::config::Projectiles) {
        *self.projectiles.write().unwrap() = Arc::new(thrown::Loading::new(settings));
    }

    pub(super) fn spawner_settings(&self) -> crate::config::Spawner {
        self.reload
            .current()
            .as_deref()
            .map_or(&self.spawner, |s| &s.spawner)
            .clone()
    }

    fn combat_settings(&self) -> crate::config::Combat {
        self.reload
            .current()
            .as_deref()
            .map_or(&self.combat, |s| &s.combat)
            .clone()
    }

    // Take a small snapshot by persistent shooter ID, including suspended
    // shots restored ahead of login. Never hold the shot lock over chunk I/O.
    pub(super) fn ticket_centers(
        &self,
        shooter: [u8; 16],
        owner: i32,
    ) -> Vec<pearl_tickets::TicketRequest> {
        let mut centers = Vec::new();
        let shots = self.shots.lock().unwrap();
        for (&center, group) in shots.iter() {
            for flight in group.iter() {
                if flight.shooter == shooter
                    && let Some(request) = flight.request(owner, center)
                {
                    centers.push(request);
                }
            }
        }
        self.portals.pending_tickets(shooter, owner, &mut centers);
        centers
    }

    // Snapshot nearby actors without retaining the mob lock during events.
    pub(super) fn vibration_actors(
        &self,
        chunks: &Chunks,
        listeners: &mut Vec<ChunkPos>,
    ) -> Vec<Arc<Vec<Mob>>> {
        let state = self.state.lock().unwrap();
        let keys = chunks.entity_ticking_keys();
        for key in keys.iter() {
            if let Some(group) = state.by_chunk.get(key)
                && group
                    .iter()
                    .any(|mob| mob.health > 0. && mob.kind.id() == "minecraft:warden")
            {
                listeners.push(*key);
            }
        }
        if listeners.is_empty() && self.game_events.is_none() {
            return Vec::new();
        }
        let mut groups: Vec<_> = keys
            .iter()
            .filter(|key| {
                self.game_events.is_some()
                    || listeners
                        .iter()
                        .any(|pos| key.x.abs_diff(pos.x) <= 1 && key.z.abs_diff(pos.z) <= 1)
            })
            .filter_map(|key| state.by_chunk.get(key).filter(|v| !v.is_empty()).cloned())
            .collect();
        groups.sort_unstable_by_key(|group| group[0].pose.chunk());
        groups
    }

    pub(super) fn plate_contacts(&self, keys: &[ChunkPos], scan: &mut circuit::PlateScan<'_>) {
        // Copy only event subjects which intersect a plate. Each collection
        // lock is released before reading the next or invoking any listener.
        {
            let groups = self.state.lock().unwrap();
            for group in keys.iter().filter_map(|k| groups.by_chunk.get(k)) {
                for mob in group.iter().filter(|m| m.health > 0.) {
                    scan.visit_living(mob.kind.id(), false, mob.body(mob.pose.pos), || {
                        Some(crate::play::PlateEntity::Mob(
                            mob.id,
                            crate::play::HitMob {
                                uuid: mob.uuid,
                                kind: mob.kind.id(),
                                pose: mob.pose,
                                health: mob.health,
                            },
                        ))
                    });
                }
            }
        }
        {
            let stands = self.stands.lock().unwrap();
            for stand in keys.iter().filter_map(|k| stands.get(k)).flatten() {
                scan.visit_living(
                    "minecraft:armor_stand",
                    stand.appearance.marker(),
                    stand.body(),
                    || Some(stand.contact_actor()),
                );
            }
        }
        {
            let boats = self.boats.lock().unwrap();
            for boat in keys.iter().filter_map(|k| boats.get(k)).flatten() {
                scan.vehicle(boat.body(), boat.is_cart(), || boat.snapshot());
            }
        }
        {
            let falls = self.falls.lock().unwrap();
            for group in keys.iter().filter_map(|k| falls.get(k)) {
                for fall in group.iter() {
                    scan.visit(fall.body(), false, || fall.contact_actor(&self.registry));
                }
            }
        }
        {
            let groups = self.tnt.lock().unwrap();
            for primed in keys.iter().filter_map(|k| groups.get(k)).flatten() {
                scan.visit(primed.body(), false, || Some(primed.contact_actor()));
            }
        }
        {
            // Arrow actors may resolve their living shooter. Release the
            // flight index before looking at any other entity collection.
            let flights = {
                let shots = self.shots.lock().unwrap();
                keys.iter()
                    .filter_map(|k| shots.get(k).cloned())
                    .collect::<Vec<_>>()
            };
            for group in flights {
                for flight in group
                    .iter()
                    .filter(|f| f.shot.hit.is_none() && !f.pending_launch)
                {
                    scan.visit(flight.shot.body(), false, || {
                        self.arrow_source(&flight.shot, flight.shooter)
                            .map(|source| crate::play::PlateEntity::Arrow(Box::new(source)))
                    });
                }
            }
        }
        {
            let clouds = self.clouds.lock().unwrap();
            for group in keys.iter().filter_map(|k| clouds.get(k)) {
                for cloud in group.iter() {
                    scan.visit(cloud.body(), false, || None);
                }
            }
        }
        let bullets = self.bullets.lock().unwrap();
        for bullet in keys.iter().filter_map(|k| bullets.get(k)).flatten() {
            scan.visit(bullet.body(), false, || None);
        }
    }

    // ChestBlock.isCatSittingOnChest checks the entire unit cube above a
    // lid. A sitting cat near a seam can block either neighboring chest.
    pub(super) fn sitting_cat(&self, [x, y, z]: [i32; 3]) -> bool {
        let lid = crate::registry::CollisionBox {
            min: [0., 1., 0.],
            max: [1., 2., 1.],
        }
        .translated([x, y, z].map(f64::from));
        let range = |n: i32| (n.saturating_sub(1) >> 4)..=(n.saturating_add(1) >> 4);
        let state = self.state.lock().unwrap();
        range(z).any(|cz| {
            range(x).any(|cx| {
                state
                    .by_chunk
                    .get(&ChunkPos::new(cx, cz))
                    .is_some_and(|group| {
                        group.iter().any(|mob| {
                            mob.kind == Kind::Cat
                                && mob.wolf.seated
                                && mob.body(mob.pose.pos).intersects_entity(&lid)
                        })
                    })
            })
        })
    }

    fn cramming_contacts(
        &self,
        columns: &HashSet<ChunkPos>,
        snapshot: &[Arc<Vec<Mob>>],
        active: &HashMap<ChunkPos, Vec<Mob>>,
        players: &[crate::mobs::Target],
        include_mob: impl Fn(ChunkPos) -> bool,
    ) -> cramming::Contacts {
        let exclude_spawners = self
            .reload
            .get(self.spawner.spawned_entities_have_no_collision, |s| {
                s.spawner.spawned_entities_have_no_collision
            });
        let mut bodies = cramming::Contacts::default();
        let mut passenger_ids = HashSet::new();
        for group in snapshot.iter().map(Arc::as_ref).chain(active.values()) {
            let Some(first) = group.first() else {
                continue;
            };
            let key = first.pose.chunk();
            if !columns.contains(&key) {
                continue;
            }
            // All members of a published or moved group share its chunk.
            let include = include_mob(key);
            for mob in group {
                passenger_ids.extend(
                    [mob.brain.rider.upgrade(), mob.camel.rear.upgrade()]
                        .into_iter()
                        .flatten()
                        .map(|seat| seat.player),
                );
                if include
                    && !self.player_cramming.only_players
                    && crate::mobs::cramming_candidate(mob, self.player_cramming.ignore_climbing)
                    && !(exclude_spawners && mob.from_spawner)
                {
                    bodies.insert(key, mob.id, mob.body(mob.pose.pos));
                }
            }
        }
        let vehicles = self.boats.lock().unwrap();
        for key in columns {
            if let Some(group) = vehicles.get(key) {
                for boat in group {
                    passenger_ids.extend(boat.driver_seats().map(|seat| seat.player));
                    if !self.player_cramming.only_players || self.player_cramming.allow_vehicles {
                        bodies.insert(*key, boat.id, boat.body());
                    }
                }
            }
        }
        for player in players
            .iter()
            .filter(|p| p.vulnerable && !passenger_ids.contains(&p.id))
        {
            let [x, _, z] = player.pos.map(|coord| coord.floor() as i32);
            let key = ChunkPos::new(x >> 4, z >> 4);
            if columns.contains(&key) {
                bodies.insert(key, player.id, player.body);
            }
        }
        bodies
    }

    pub(super) fn plugin_poi_tickets(&self) -> HashMap<[i32; 3], i32> {
        let state = self.state.lock().unwrap();
        village::memory_tickets(state.by_chunk.values().flat_map(|group| group.iter()))
    }

    /// Retain immutable groups without copying every mob's navigation path
    /// or building a player-specific index under the region publication lock.
    pub(super) fn mob_snapshot(&self, center: ChunkPos) -> Vec<Arc<Vec<Mob>>> {
        let state = self.state.lock().unwrap();
        if state.by_chunk.is_empty() {
            return Vec::new();
        }
        grid(center)
            .filter_map(|pos| state.by_chunk.get(&pos))
            .cloned()
            .collect()
    }

    pub(super) fn dragon_id(&self) -> io::Result<i32> {
        // Client replicas derive each multipart ID from its parent's ID.
        self.next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
                (id <= END_ID - 9).then_some(id + 9)
            })
            .map_err(|_| invalid("dragon entity ID range exhausted"))
    }

    fn allocate(&self) -> io::Result<i32> {
        self.next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
                (id < END_ID).then_some(id + 1)
            })
            .map_err(|_| invalid("mob entity ID range exhausted"))
    }

    pub(super) fn difficulty(&self) -> Difficulty {
        self.difficulty
            .as_ref()
            .map_or(self.fallback_difficulty, |saved| saved.get().0)
    }

    pub(super) fn allowed(&self, kind: Kind) -> bool {
        !kind.hostile() || self.difficulty() != Difficulty::Peaceful
    }

    fn creative_damage(&self, player: i32) -> bool {
        self.players
            .state(player)
            .is_some_and(|p| p.mode == crate::properties::GameMode::Creative)
    }

    fn player_damage(&self, mob: &mut Mob, damage: f32, knockback: [f64; 2], player: i32) -> bool {
        if mob.invulnerable && self.creative_damage(player) {
            mob.creative_hit(&self.registry, damage, knockback, player)
        } else {
            mob.hurt(&self.registry, damage, knockback, Some(player))
        }
    }

    pub(super) fn spawners_enabled(&self) -> bool {
        self.clock.rules().spawner_blocks_work
    }

    fn equip(
        &self,
        mob: &mut Mob,
        random: &mut impl crate::random::RandomSource,
        group: Option<bool>,
    ) {
        self.equip_spawn(mob, random, group, false);
    }

    fn equip_spawn(
        &self,
        mob: &mut Mob,
        random: &mut impl crate::random::RandomSource,
        group: Option<bool>,
        ruin_drowned: bool,
    ) {
        let difficulty = self.difficulty();
        let effective = self.clock.effective_difficulty(difficulty);
        mob.roll_gear(random, effective, difficulty == Difficulty::Hard, group, ruin_drowned);
        let special = ((effective - 2.) / 2.).clamp(0., 1.);
        let halloween = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .is_ok_and(|d| {
                matches!(
                    crate::civil_time::civil_from_days((d.as_secs() / 86400) as i64),
                    (_, 10, 31)
                )
            });
        self.spawn_enchanting
            .finish(&self.registry, mob, random, special, halloween);
        // A ruin drowned rolls its offhand after Zombie.finalizeSpawn.
        if ruin_drowned && mob.equipped_item(1).is_none() {
            mob.gear.shell = random.next_float() < 0.03;
        }
        if mob.kind.zombie() {
            mob.zombie_attributes(effective);
        }
    }

    fn spawn(&self, kind: Kind, pos: [f64; 3], persistent: bool) -> io::Result<Mob> {
        self.spawn_at(
            kind,
            EntityPose {
                pos,
                ..Default::default()
            },
            persistent,
        )
    }

    fn spawn_at(&self, kind: Kind, pose: EntityPose, persistent: bool) -> io::Result<Mob> {
        if self
            .registry
            .id("minecraft:entity_type", kind.id())
            .is_none()
        {
            return Err(invalid("entity type absent from active registry"));
        }
        let mut mob = Mob::new(
            self.allocate()?,
            kind,
            pose,
            persistent || kind == Kind::ElderGuardian,
        )?;
        mob.baby_speed = self.baby_zombie_movement_modifier;
        if let Some(cube) = &mut mob.sulfur_cube {
            cube.tnt_explodes = self.clock.rules().tnt_explodes;
            mob.resize_sulfur_cube(2);
        }
        if kind.nautilus() {
            use crate::random::RandomSource;
            let mut random = mob.brain.rng();
            mob.nautilus.hunt = random.next_int_inclusive(2400, 3600);
            mob.brain.random = random.state().seed;
        }
        if kind.fish() || kind == Kind::Axolotl {
            use crate::random::RandomSource;
            let mut random = mob.brain.rng();
            mob.fish.initialize(kind, &mut random);
            mob.brain.random = random.state().seed;
        }
        if kind == Kind::ZombieVillager {
            use crate::random::RandomSource;
            let mut random = mob.brain.rng();
            mob.villager.roll_profession(&mut random);
            mob.brain.random = random.state().seed;
        }
        if matches!(kind, Kind::Villager | Kind::ZombieVillager) {
            mob.villager.set_dimension(self.dimension)?;
        }
        Ok(mob)
    }

    // The loader owns immutable terrain. Resolve all requests, including
    // occasional lighting and neighboring biome queries, off the tick worker.
    // Even a malformed final chunk must leave the entire view unpublished.
    pub(super) fn plan(
        &self,
        prepared: &[save::Prepared],
        save: &Save,
    ) -> io::Result<Vec<Population>> {
        use crate::level::BuiltinDimension;
        let mounted = save.in_place_java();
        if save.is_copy() && !mounted {
            return Ok(Vec::new());
        }
        // End noise settings disable original mob generation. Structure
        // marker spawns are independent of that pass and the mob-spawn rule.
        let generator = save
            .generator()
            .filter(|_| self.populate && self.dimension != BuiltinDimension::End);
        let mut plan = Vec::new();
        for chunk in prepared
            .iter()
            .filter(|c| c.editable && (!mounted || c.generated))
        {
            let cell = chunk.data.pos();
            let requests = match self.dimension {
                BuiltinDimension::Overworld => {
                    let mut requests = chunk.data.hut_spawns()?;
                    requests.extend(chunk.data.elder_spawns()?);
                    requests.extend(chunk.data.template_resident_spawns()?);
                    requests
                }
                BuiltinDimension::End => chunk.data.sentry_spawns()?,
                BuiltinDimension::Nether => Vec::new(),
            };
            let templates = match self.dimension {
                BuiltinDimension::Overworld => chunk.data.village_spawns()?,
                BuiltinDimension::Nether => chunk.data.bastion_residents()?,
                _ => Vec::new(),
            };
            let markers = !requests.is_empty() || !templates.is_empty();
            if !markers && (!chunk.generated || generator.is_none()) {
                continue;
            }
            let history = match self.store.lock().unwrap().as_ref() {
                Some(store) => store.generation_flags(cell)?,
                None => self.state.lock().unwrap().mounted_generation.flags(cell),
            };
            let structure = markers && history & store::STRUCTURE == 0;
            let generate = generator.filter(|_| chunk.generated && history & store::ANIMALS == 0);
            if !structure && generate.is_none() {
                continue;
            }
            let mut batch = Population {
                cell,
                structure: None,
                carts: Vec::new(),
                stands: Vec::new(),
                animals: None,
            };
            if structure {
                let mut residents = Vec::with_capacity(requests.len());
                let structure_generator = save.generator();
                let mut random = residents::overworld_region_random(
                    structure_generator.map_or(self.seed, crate::generation::Generator::seed),
                    cell,
                );
                for (name, pos) in requests {
                    let edit = chunk.data.legacy_spawn_edit(name, pos.map(|coord| coord.floor() as i32));
                    let apply_edit = |mob: Mob| -> io::Result<Mob> {
                        let Some(edit) = edit else { return Ok(mob) };
                        let mut tag = mob.save();
                        for (key, value) in edit.iter() {
                            tag.insert(key.clone(), value.clone());
                        }
                        Mob::load(mob.id, &tag)
                    };
                    // The hut explicitly sets persistence. EndCityPiece creates
                    // an ordinary, naturally persistent AbstractGolem.
                    let kind = if name == "minecraft:shulker" {
                        Kind::Shulker
                    } else {
                        Kind::from_id(name).ok_or_else(|| invalid("unknown structure mob"))?
                    };
                    if kind == Kind::Allay {
                        use crate::random::RandomSource;
                        let count = 1 + reward_random()?.next_bounded(3);
                        for _ in 0..count {
                            residents.push(apply_edit(self.spawn(kind, pos, true)?)?);
                        }
                        continue;
                    }
                    let mut mob = self.spawn(kind, pos, kind != Kind::Shulker)?;
                    if kind == Kind::Drowned {
                        // OceanRuinPiece supplies persistence and calls finalizeSpawn.
                        self.equip_spawn(&mut mob, &mut random, None, true);
                        mob = apply_edit(mob)?;
                        if let Some(mount) = self.ruin_drowned_mount(
                            &mut mob,
                            &chunk.data,
                            structure_generator,
                            &mut random,
                        )? {
                            residents.push(mount);
                        }
                        residents.push(mob);
                        continue;
                    }
                    if kind == Kind::Cat {
                        mob.cat.initialize_in_hut(&mut reward_random()?);
                        mob.spawn_origin = Some(crate::mobs::SpawnOrigin::ChunkGen);
                    }
                    residents.push(apply_edit(mob)?);
                }
                if !templates.is_empty() {
                    self.template_entities(
                        &chunk.data,
                        save,
                        templates,
                        &mut residents,
                        &mut batch,
                        &mut random,
                    )?;
                }
                batch.structure = Some(residents);
            }
            if let Some(source) = generate {
                let animals = population::animals(
                    &chunk.data,
                    &self.registry,
                    source.seed(),
                    self.dimension,
                    || self.biomes.population_biome(&chunk.data, source),
                )?;
                batch.animals = Some(self.generated_animals(&chunk.data, source, animals)?);
            }
            if batch
                .structure
                .iter()
                .chain(&batch.animals)
                .flatten()
                .any(|mob| mob.pose.chunk() != cell)
            {
                return Err(invalid("generated spawn outside source chunk"));
            }
            plan.push(batch);
        }
        Ok(plan)
    }

    // A competing loader may have already installed some chunks. Only
    // the region owner can commit a generation pass. Each successful marker
    // update and its residents enter the next checkpoint together.
    pub(super) fn activate(
        &self,
        chunks: &Chunks,
        plan: Vec<Population>,
        prepared: &[save::Prepared],
    ) -> io::Result<()> {
        let peaceful = self.difficulty() == Difficulty::Peaceful;
        if plan.is_empty() && !peaceful {
            return Ok(());
        }
        let spawn_mobs = !plan.is_empty() && self.clock.rules().spawn_mobs;
        let store = (!plan.is_empty()).then(|| self.store.lock().unwrap());
        // The checkpoint collects stand, vehicle and processed marker
        // snapshots separately. Publish every part of the group together
        // even if a cart leaves its original chunk by the next save.
        let _checkpoint = plan
            .iter()
            .any(|batch| !batch.carts.is_empty() || !batch.stands.is_empty())
            .then(|| self.rewards.read().unwrap());
        let mut vehicles = Vec::new();
        let mut displays = Vec::new();
        let mut state = self.state.lock().unwrap();
        // ChunkEntitySlices uses EntityType.canSpawn even for LOAD. Only
        // discard saved monsters in chunks this owner is actually loading.
        if peaceful {
            for chunk in prepared.iter().filter(|c| c.editable) {
                let cell = chunk.data.pos();
                if !chunks.contains_key(&cell)
                    && let Some(group) = state.by_chunk.get_mut(&cell)
                    && group.iter().any(|m| m.kind.hostile())
                {
                    Arc::make_mut(group).retain(|m| !m.kind.hostile());
                    if group.is_empty() {
                        state.by_chunk.remove(&cell);
                    }
                }
            }
        }
        let mut result = Ok(());
        for Population {
            cell,
            structure,
            carts,
            stands,
            animals,
        } in plan
        {
            if chunks.contains_key(&cell) {
                continue;
            }
            let flags = u8::from(structure.is_some()) * store::STRUCTURE
                | u8::from(animals.is_some()) * store::ANIMALS;
            let fresh = match store.as_deref().and_then(Option::as_ref) {
                Some(store) => match store.record_generation(cell, flags) {
                    Ok(fresh) => fresh,
                    Err(error) => {
                        result = Err(error);
                        break;
                    }
                },
                None => state.mounted_generation.record(cell, flags),
            };
            if let Some(mobs) = structure
                && fresh & store::STRUCTURE != 0
            {
                if !carts.is_empty() {
                    vehicles.push((cell, carts));
                }
                if !stands.is_empty() {
                    displays.push((cell, stands));
                }
                for mob in mobs {
                    // Difficulty can change while the loader prepares this view.
                    if !peaceful || !mob.kind.hostile() {
                        state.insert(mob);
                    }
                }
            }
            if let Some(mobs) = animals
                && fresh & store::ANIMALS != 0
                && spawn_mobs
            {
                for mob in mobs {
                    state.insert(mob);
                }
            }
        }
        drop(state);
        if !vehicles.is_empty() {
            let mut boats = self.boats.lock().unwrap();
            for (cell, carts) in vehicles {
                boats.entry(cell).or_default().extend(carts);
            }
        }
        if !displays.is_empty() {
            let mut active = self.stands.lock().unwrap();
            for (cell, stands) in displays {
                active.entry(cell).or_default().extend(stands);
            }
        }
        result
    }

    pub(super) fn capture_java_mobs<T>(
        &self,
        ground: impl FnOnce() -> T,
    ) -> (T, Vec<Arc<Vec<Mob>>>) {
        let _rewards = self.rewards.write().unwrap();
        let ground = ground();
        let state = self.state.lock().unwrap();
        let mut groups = state.by_chunk.values().cloned().collect::<Vec<_>>();
        self.portals.snapshot(&mut groups);
        let parked = state
            .parked
            .values()
            .filter_map(|mount| match mount {
                Parked::Animal(mob) | Parked::Boat(_, Some(mob)) => Some((**mob).clone()),
                Parked::Boat(_, None) => None,
            })
            .collect();
        groups.push(Arc::new(parked));
        drop(state);
        drop(_rewards);
        // Keep the common all-persistent snapshot shared. Never remove an
        // entity from a live chunk, pending portal transfer or parked mount.
        for group in &mut groups {
            if group.iter().any(|mob| !mob.save_entity) {
                *group = Arc::new(
                    group
                        .iter()
                        .filter(|mob| mob.save_entity)
                        .cloned()
                        .collect(),
                );
            }
        }
        (ground, groups)
    }

    pub(super) fn checkpoint<T>(
        &self,
        save: &save::Save,
        pearls: PearlSave,
        ground: impl FnOnce() -> T,
    ) -> io::Result<T> {
        // Serialize checkpoints before taking a snapshot. Never hold a
        // publication lock during encoding, file syncs or replacement.
        let store = self.store.lock().unwrap();
        let store = store
            .as_ref()
            .ok_or_else(|| invalid("missing native mob store"))?;
        let (
            snapshot,
            raids,
            groups,
            mut parked,
            flights,
            owners,
            clouds,
            mut residents,
        ) = {
            let _rewards = self.rewards.write().unwrap();
            let snapshot = ground();
            let object_tags = self.snapshot_object_tags();
            let raids = self.raids.lock().unwrap().clone();
            let owners = (pearls == PearlSave::Suspended).then(|| self.players.pearl_owners());
            // Match boat destruction and its item publication at the same
            // checkpoint boundary, including boats in suspended chunks.
            let boats = self
                .boats
                .lock()
                .unwrap()
                .values()
                .flatten()
                .cloned()
                .collect();
            let state = self.state.lock().unwrap();
            let mut groups = state.by_chunk.values().cloned().collect::<Vec<_>>();
            self.portals.snapshot(&mut groups);
            (
                snapshot,
                raids,
                groups,
                state.parked.clone(),
                self.checkpoint_flights(),
                owners,
                self.clouds
                    .lock()
                    .unwrap()
                    .values()
                    .cloned()
                    .collect::<Vec<_>>(),
                self.portals.checkpoint_objects(store::ResidentGroups {
                    object_tags,
                    riders: Default::default(),
                    falls: self.falls.lock().unwrap().values().cloned().collect(),
                    tnt: self
                        .tnt
                        .lock()
                        .unwrap()
                        .values()
                        .flatten()
                        .copied()
                        .collect(),
                    frames: self.frames.lock().unwrap().clone(),
                    displays: self.display_records(),
                    cushions: self.cushions.lock().unwrap().snapshot(),
                    paintings: self.paintings.lock().unwrap().snapshot(),
                    stands: self
                        .stands
                        .lock()
                        .unwrap()
                        .values()
                        .flatten()
                        .cloned()
                        .collect(),
                    eyes: self.eyes.lock().unwrap().values().cloned().collect(),
                    fangs: self.fangs.lock().unwrap().values().cloned().collect(),
                    ominous: self.ominous.lock().unwrap().values().cloned().collect(),
                    bullets: self
                        .bullets
                        .lock()
                        .unwrap()
                        .values()
                        .flatten()
                        .cloned()
                        .collect(),
                    boats,
                }),
            )
        };
        let mut mobs: Vec<_> = groups
            .iter()
            .flat_map(|group| group.iter())
            .filter(|mob| mob.save_entity && mob.health > 0.)
            .cloned()
            .collect();
        // Filter before building the rider index so no orphan mount UUIDs
        // survive. A parked boat can still be saved without its passenger.
        parked.retain(|_, mount| match mount {
            Parked::Animal(mob) => mob.save_entity,
            Parked::Boat(_, passenger) => {
                passenger.take_if(|mob| !mob.save_entity);
                true
            }
        });
        let tickets = village::memory_tickets(mobs.iter());
        residents.riders = mounts::capture(&mut mobs, &mut residents.boats, parked);
        mobs.sort_unstable_by_key(|mob| mob.uuid);
        // Never consult the cached runtime owner ID: a suspended pearl may
        // still carry the ID of a login that ended since its last tick.
        let mut shots = flights
            .iter()
            .flat_map(|group| group.iter())
            .filter(|f| {
                f.shot.kind != crate::thrown::Kind::Pearl
                    || pearls == PearlSave::All
                    || owners
                        .as_ref()
                        .is_some_and(|players| !players.contains_key(&f.shooter))
            })
            .map(|f| (&f.shot, f.shooter))
            .collect::<Vec<_>>();
        let previous;
        if pearls == PearlSave::KeepPrevious {
            previous = store.saved_pearls()?;
            shots.extend(previous.iter().map(|(shot, shooter)| (shot, *shooter)));
        }
        let clouds = clouds
            .iter()
            .flat_map(|group| group.iter())
            .collect::<Vec<_>>();
        self.save_raids(save, raids)?;
        store.stage_residents(residents);
        store.save(&mobs, &shots, &clouds)?;
        save.record_tickets(tickets);
        Ok(snapshot)
    }

    pub(super) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        // The same fence can have both animals and boats tied to it. Check
        // support, allocate its transient ID and fire a break event once.
        let mut knots = leads::Knots::default();
        self.tick_residents(chunks, live, ground, flow, &mut knots)?;
        crate::scheduler::trace::mark("mob_publish");
        self.tick_boats(chunks, live, ground, flow, &mut knots)
    }

    fn push_player_contacts(
        &self,
        live: &TickWorld,
        mobs: &mut HashMap<ChunkPos, Vec<Mob>>,
        mode: crate::config::EntityCollisionMode,
        no_spawner_collision: bool,
        ticking: impl Fn(ChunkPos) -> bool,
    ) {
        if mode == crate::config::EntityCollisionMode::NoCollisions {
            return;
        }
        let teams = self.clock.teams();
        self.players.entity_pushes(live, &teams, |players| {
            crate::mobs::push_players(
                players,
                mobs,
                mode,
                no_spawner_collision,
                self.player_cramming.collision_limit,
                self.player_cramming.player_collisions,
                ticking,
                |mob| {
                    if teams.all().is_empty() {
                        return None;
                    }
                    let team = teams.by_member(&crate::play::operators::format_uuid(mob.uuid))?;
                    Some((team.name.as_str(), team.collision))
                },
            );
        });
    }

    /// Returns whether the callback changed position and invalidated the travel contact.
    fn approve_mob_move(
        &self,
        mob: &mut Mob,
        previous: EntityPose,
        live: &TickWorld,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
    ) -> bool {
        let Some(handler) = &self.mob_move_events else {
            return false;
        };
        let from = crate::play::PlayerLocation {
            pos: previous.pos,
            rotation: previous.rotation,
        };
        let to = crate::play::PlayerLocation {
            pos: mob.pose.pos,
            rotation: mob.pose.rotation,
        };
        if from == to || mob.brain.cart.is_some() || mob.brain.mob_mount.is_some() {
            return false;
        }
        let actor = events::GameplayActor {
            world: self.dimension,
            id: mob.id,
        };
        let approved = handler(actor, from, to).filter(|edited| {
            let pose = EntityPose {
                pos: edited.pos,
                rotation: edited.rotation,
                ..mob.pose
            };
            *edited == to
                || (game::allowed(pose.pos)
                    && pose.validate().is_ok()
                    && terrain.contains_key(&pose.chunk())
                    && live.owns(pose.chunk()))
        });
        let destination = approved.unwrap_or(from);
        mob.pose.pos = destination.pos;
        mob.pose.rotation = destination.rotation;
        if destination != to
            && let Some(seat) = mob.front_rider()
        {
            use crate::mobs::VehicleMoveOutcome;
            let mut movement = seat.vehicle_move.lock().unwrap();
            if matches!(movement.outcome, Some(VehicleMoveOutcome::Accepted { .. })) {
                movement.outcome = Some(VehicleMoveOutcome::Rejected);
            }
        }
        let changed = destination.pos != to.pos;
        if changed {
            mob.pose.grounded = destination.pos == from.pos && previous.grounded;
        }
        changed
    }

    fn travel_resident(
        &self,
        mob: &mut Mob,
        live: Option<&TickWorld>,
        fluids: Option<&Fluids>,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        input: [f32; 2],
        mut jump: bool,
        lids: &[crate::registry::CollisionBox],
    ) -> io::Result<Option<[i32; 3]>> {
        let no_ai = mob.no_ai;
        if let Some(handler) = &self.entity_jump_events
            && let Some(powder_jump) = mob.ground_jump_request(&self.registry, fluids, block, jump)?
            && !handler(
                events::GameplayActor {
                    world: self.dimension,
                    id: mob.id,
                },
                mob.uuid,
            )
        {
            jump = false;
            // Travel can generate a fresh request from powder snow even
            // without goal input. Suppress that request for this step.
            mob.no_ai |= powder_jump;
        }
        if mob.kind.cube_size().is_some() && jump && mob.pose.grounded {
            self.voice(mob, "jump");
        }
        let border = self
            .border
            .at(self.clock.game_time())
            .edges(self.border.limit);
        let result = mob.travel_among_lids(
            &self.registry,
            fluids,
            block,
            input,
            jump,
            lids,
            Some(border),
            live,
        );
        mob.no_ai = no_ai;
        result
    }

    fn tick_residents(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        knots: &mut leads::Knots,
    ) -> io::Result<()> {
        let fluids = flow.map(|s| s.tables.as_ref());
        let guard_velocity = self.guard_velocity();
        self.expire_poi_loads();
        self.tick_crystal_chain(chunks, live, ground, flow)?;
        self.restore_objects(chunks, live);
        self.tick_hooks(chunks, live, ground)?;
        self.tick_stands(chunks, live, ground)?;
        let signals = self.warden_signals(chunks);
        crate::scheduler::trace::mark("mob_init");
        let collision_mode = self
            .reload
            .get(self.collision_mode, |s| s.entity_collision_mode);
        let no_spawner_collision = self
            .reload
            .get(self.spawner.spawned_entities_have_no_collision, |s| {
                s.spawner.spawned_entities_have_no_collision
            });
        let ticking = |pos| {
            live.tick_readiness(pos)
                .is_some_and(|state| state.status == FullChunkStatus::EntityTicking)
        };
        let mut groups = {
            let mut state = self.state.lock().unwrap();
            self.portals.resume(&mut state, chunks, live);
            chunks.entity_groups(live, &state.by_chunk)
        };
        let bell_reveals = village::bell_reveals(self, chunks, &groups);
        if groups.is_empty() {
            self.push_player_contacts(
                live,
                &mut HashMap::new(),
                collision_mode,
                no_spawner_collision,
                ticking,
            );
            return Ok(());
        }
        groups.sort_unstable_by_key(|(pos, _)| *pos);
        let (players, player_visibility) = self.players.mob_combat_targets();
        let leash_holders = self.quad_leashes(&groups, chunks);
        crate::scheduler::trace::mark("mob_groups");
        let mut village = village::Village::begin(self, chunks, &groups, ground)?;
        crate::scheduler::trace::mark("village");
        let mut zombie_doors = egg_goal::Doors::default();
        let mut strikes = Vec::new();
        let mut knockback = HashMap::new();
        let mut bounces = Vec::new();
        let mut elders = Vec::new();
        let mut wither_actions = Vec::new();
        // Ghast flight can probe destinations more than two columns away.
        // Capture the published Arc handles for the full loaded area.
        let terrain = chunks.take_terrain(TerrainKind::Residents, |pos, loaded| {
            loaded.editable && ground.writable_entities(pos)
        });
        let mut climate = self.climate().with_neighbors(&terrain);
        climate.eye_light = std::mem::take(&mut chunks.eye_light);
        let block = terrain_ids::reader(&terrain, &self.registry);
        village.arbitrate(self, chunks, &groups, &block);
        // Validate occupied tickets once for all nighttime zombie searches,
        // including saved claims whose villagers are currently unloaded.
        let patrol_sites: Vec<_> = if !climate.bright_outside()
            && groups
                .iter()
                .any(|(_, g)| g.iter().any(|m| m.kind.patrols_village() && !m.no_ai))
        {
            village::reservations(chunks, &groups)
                .into_iter()
                .filter_map(|(p @ [x, y, z], count)| {
                    let data = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
                    let poi = crate::auxiliary::PoiType::for_block(data.block(x, y, z)?)?;
                    (count > 0 && poi.max_tickets > 0).then_some(p)
                })
                .collect()
        } else {
            Vec::new()
        };
        crate::scheduler::trace::mark("terrain");
        let sun = sun_flee::Sun::new(self, &terrain);
        let (mut lid_boxes, lid_pushes) = chunks.moving_lids();
        let mut sentries = shulker::Lids::default();
        sentries.collect(&groups, &mut lid_boxes);
        let mut alerts = alerts::Batch::default();
        crate::scheduler::trace::mark("sun_lids");
        let decisions = targeting::Decisions::new(self, live, &terrain, &players, &groups);
        crate::scheduler::trace::mark("targeting");
        let filter = |mob: &Mob, old, next, reason| decisions.decide(mob, old, next, reason);
        let resident = |mob: &Mob, id, rng: &mut crate::random::LegacyRandomSource| {
            decisions.prey(mob, id, rng, &block)
        };
        let hunt = enderman::Hunt::new(&groups, &players);
        let nearby_items = if groups.iter().any(|(_, members)| {
            members
                .iter()
                .any(|m| m.brain.raid.is_some() || matches!(m.kind, Kind::Dolphin | Kind::Piglin))
        }) {
            ground.village_items(chunks)
        } else {
            HashMap::new()
        };
        let mut fish = fish::Schools::new(self, live, &groups, &players, &block, &nearby_items);
        let mut illagers = illagers::Goals::new(self, live, &groups, &players, &block);
        let mut banner_takes = Vec::new();
        let mut piglin_pickups = piglin::Pickups::default();
        // The piglin sensor handles currency alongside other wanted stacks.
        // Disable the older ingot-only search so it cannot queue a second take.
        let mut no_ingots = nether::Pickups::new(chunks, ground, false);
        let mut pickups = nether::Pickups::new(
            chunks,
            ground,
            self.clock.rules().mob_griefing
                && groups.iter().any(|(_, members)| {
                    members
                        .iter()
                        .any(|m| matches!(m.kind, Kind::Fox | Kind::Panda))
                }),
        );
        let wolves = wolf::Pack::new(self, chunks, live, &block, &players, &groups);
        let mut caravans = wolf::Caravans::default();
        let residents = groups.iter().any(|(_, group)| {
            group
                .iter()
                .any(|m| matches!(m.kind, Kind::Villager | Kind::IronGolem))
        });
        let bees = bees::Flight::new(self, chunks, &terrain, &block);
        let mut couriers = allays::Couriers::new(self, live, ground, &players, &block);
        let mut infestation = infestation::Goals::default();
        let mut carry = Vec::new();
        let mut grazing = grazing::Batch::default();
        let mut bee_actions = Vec::new();
        let mut animal_events = Vec::new();
        let mut cauldrons = cauldrons::Batch::default();
        let mut melting = Vec::new();
        let mut snow_trails = Vec::new();
        let mut copper_golems = Vec::new();
        let mut dolphins = Vec::new();
        let mut sonic_hits = Vec::new();
        let mut ravagers = ravager::Batch::default();
        let mut riding = false;
        let mut landings = Vec::new();
        let mut stepped_eggs = Vec::new();
        let mut egg_goals = egg_goal::Targets::default();
        let mut hissing_cats = Vec::new();
        let mut staged_drops = Vec::new();
        let mut deaths = Vec::new();
        let mut silverfish = Vec::new();
        let mut removed = Vec::new();
        let mut removals = Vec::new();
        let mut detonations = Vec::new();
        let mut departures = Vec::new();
        let sulfur_items = groups
            .iter()
            .any(|(_, group)| group.iter().any(|mob| mob.sulfur_cube.is_some()))
            .then(|| sulfur::CubeItems::load(&self.registry))
            .transpose()?;
        let mut sulfur_detonations = Vec::new();
        let mut hot_cubes = Vec::new();
        let mut sulfur_pickups = Vec::new();
        let mut next = HashMap::<ChunkPos, Vec<Mob>>::with_capacity(groups.len());
        let mut flower_gifts = Vec::new();
        let mut horsemen = Vec::new();
        let peaceful = self.difficulty() == Difficulty::Peaceful;
        let (void_damage, void_offset) = self.gateway_world.get().and_then(Weak::upgrade)
            .map_or((self.environment.void_damage, self.environment.void_offset), |world| world.runtime_void());
        let cats = std::cell::OnceCell::new();
        let mut mates = breeding::Mates::collect(&groups, live);
        let mut eggs = sniffer::Eggs::default();
        let parents = family::Parents::collect(&groups, live);
        let mut food = tempt::Foods::collect(&players, |pos| terrain.contains_key(&pos));
        food.filter = Some(&filter);
        let live_settings = self.reload.current();
        let fixes = live_settings
            .as_deref()
            .map_or(&self.vanilla_fixes, |s| &s.vanilla_fixes);
        let skip_death = live_settings
            .as_deref()
            .map_or(self.remove_red_death_animation, |s| {
                s.combat.remove_red_death_animation
            });
        crate::scheduler::trace::mark("mob_setup");
        // An arrival can precede its destination's turn. Reserve every
        // source up front to avoid repeated growth of large Mob buffers.
        for (pos, group) in &groups {
            next.insert(*pos, Vec::with_capacity(group.len() + group.len() / 16));
        }
        let navigation_game_time = self.clock.game_time();
        for &(pos, ref group) in &groups {
            debug_assert!(live.owns(pos));
            let strider_passenger = |mob: &Mob| {
                mob.kind == Kind::Strider && mob.brain.mob_mount.is_some()
            };
            // A strider vehicle updates its temperature before its passenger,
            // including when a ride command changed the group order.
            let passengers: &[Mob] = if group.iter().any(strider_passenger) {
                group
            } else {
                &[]
            };
            let ordinary = group.iter().filter(|mob| !strider_passenger(mob));
            let riding_striders = passengers.iter().filter(|mob| strider_passenger(mob));
            for source in ordinary.chain(riding_striders) {
                // Mob.checkDespawn precedes ticking, including for persistent
                // monsters. Discard without death animation, loot or XP.
                if source.warden.as_ref().is_some_and(|w| w.discard) {
                    continue;
                }
                if peaceful && source.kind.hostile() {
                    continue;
                }
                riding |= source.brain.mob_mount.is_some() || source.mob_passenger().is_some();
                // Keep the published Arc immutable for concurrent observers
                // and this tick's pre-movement AI and collision queries.
                let mut farmland_landing = None;
                let mut bounce = None;
                let mut mob = source.clone();
                mob.brain.navigation_game_time = Some(navigation_game_time);
                if mob.sulfur_cube.is_some() && mob.health > 0. {
                    sulfur_items
                        .as_ref()
                        .unwrap()
                        .refresh(&self.registry, &mut mob);
                    if self.tick_sulfur_cube(chunks, &mut mob) {
                        sulfur_detonations.push(mob.clone());
                        removals.push(source);
                        removed.push(mob);
                        continue;
                    }
                }
                if mob.kind == Kind::Villager {
                    village.apply_claims(&mut mob);
                }
                // Aerial goals may cross empty sections without a palette.
                // Missing chunks still stop movement at the loaded boundary.
                let airborne = matches!(
                    mob.kind,
                    Kind::Bat | Kind::Parrot | Kind::Ghast | Kind::HappyGhast | Kind::Wither
                ) || mob.phantom.is_some();
                let block = |x, y, z| {
                    block(x, y, z).or_else(|| {
                        if !airborne || !self.dimension.build_range().contains(&y) {
                            return None;
                        }
                        let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
                        if chunk.block(x, y, z).is_some() {
                            return None;
                        }
                        self.registry.default_block_state("minecraft:air")
                    })
                };
                {
                    if mob.kind == Kind::HappyGhast && leash_holders.contains(&mob.uuid) {
                        mob.brain.ghast.holder_ticks = 5;
                    }
                    if mob.kind == Kind::HappyGhast
                        && mob.health > 0.
                        && mob.tick_ghast_seats(&players)
                        && !mob.silent
                    {
                        self.play_sound(
                            "minecraft:entity.happy_ghast.harness_goggles_up",
                            6,
                            mob.pose.pos,
                            1.,
                            1.,
                        );
                    }
                    if mob.kind == Kind::Creaking {
                        self.creaking_life(live, chunks, &mut mob);
                    }
                    mob.brain.mc94054 = fixes.mc94054;
                    mob.brain.mc121706 = fixes.mc121706;
                    if mob.kind == Kind::Bat {
                        self.disturb_bat(chunks, &mut mob);
                    }
                    mob.brain.boarding_cooldown = mob.brain.boarding_cooldown.saturating_sub(1);
                    if let Some(id) = mob.brain.cart
                        && !self.has_cart_seat(pos, id, &mob)
                    {
                        mob.brain.cart = None;
                        mob.brain.boarding_cooldown = 60;
                    }
                    if natural::despawn(&mut mob, &players, &terrain, self, &climate)? {
                        continue;
                    }
                    if mob.kind == Kind::SkeletonHorse
                        && mob.health > 0.
                        && mob.horse.trap
                        && !self.skeleton_trap(chunks, &mut mob, &players, &mut horsemen)?
                    {
                        continue;
                    }
                    if mob.kind == Kind::Creeper && mob.health > 0. {
                        if self.creeper_fuse(&mut mob) {
                            // Publish the completed fuse in place. The blast
                            // needs the state and reward locks to be free.
                            detonations.push(mob.clone());
                            next.entry(pos).or_default().push(mob);
                            continue;
                        }
                        mob.brain.nearby_cat = cats
                            .get_or_init(|| creeper::Cats::collect(&groups))
                            .nearby(&mob);
                    }
                    // ZombieVillager.tick advances an existing cure before super.tick.
                    if mob.kind == Kind::ZombieVillager
                        && mob.health > 0.
                        && self.cure_due(&mut mob, &block)
                    {
                        if self.convert_mob(&mob, chunks, &mut next)? {
                            continue;
                        }
                        // A veto ends this attempt instead of firing every tick.
                        mob.conversion_time = None;
                        mob.villager.curer = None;
                        let strength = crate::effects::Kind::Strength;
                        if mob.effects.get(strength).is_some()
                            && self.cure_effect(chunks, &mob, strength, None)
                        {
                            mob.effects.remove(strength);
                        }
                    }
                    if mob.health > 0.
                        && mob.zombifies(self.dimension != crate::level::BuiltinDimension::Nether)
                    {
                        let cargo = mob.nether.as_ref().unwrap().inventory.clone();
                        let loose = if cargo.is_empty() {
                            Vec::new()
                        } else {
                            ground.prepare(chunks, ground::Source::Mob(mob.pose.pos), cargo)?
                        };
                        if self.convert_mob(&mob, chunks, &mut next)? {
                            staged_drops.extend(loose);
                            continue;
                        }
                    }
                    // Skeleton.tick checks the previous contact before super.tick.
                    if mob.kind == Kind::Skeleton
                        && mob.conversion_due()
                        && self.convert_mob(&mob, chunks, &mut next)?
                    {
                        continue;
                    }
                    if mob.kind == Kind::Spider && mob.ticks == 0 {
                        self.natural_spider(&mut mob)?;
                    }
                    mob.ticks = mob.ticks.wrapping_add(1);
                    if mob.kind == Kind::Parrot {
                        mob.brain.shoulder_ticks = mob.brain.shoulder_ticks.saturating_add(1);
                    }
                    if mob.ticks >= 2 {
                        mob.brain.spawn_animation = false;
                    }
                    mob.advance_damage();
                    if mob.kind.zombie() && (mob.gear.break_doors || mob.brain.march.is_some()) {
                        egg_goal::Doors::prepare(self, &mut mob);
                    }
                    mob.tick_effects(&self.registry);
                    if bell_reveals.contains(&mob.id) {
                        village::apply_glow(&mut mob)?;
                    }
                    if mob.kind == Kind::Bee && mob.health > 0. {
                        let wet = mob.immersion(&self.registry, &block)[0] > 0.;
                        mob.tick_bee(&self.registry, wet);
                    }
                    let mut sequence = source.damage_sequence;
                    if mob.brain.infested_hits > 0
                        || !mob.brain.reinforcement_targets.is_empty()
                        || mob.health <= 0.
                    {
                        // A timed effect hit uses the victim's pre-AI pose.
                        self.hurt_effects(chunks, &mut mob, sequence, &mut silverfish)?;
                        sequence = mob.damage_sequence;
                    }
                    let living = source.health > 0. && mob.health > 0.;
                    if source.health <= 0. {
                        let tearing = mob.brain.creaking.tearing;
                        mob.death_ticks = if skip_death && !tearing {
                            20
                        } else {
                            mob.death_ticks + 1
                        };
                        if mob.death_ticks >= if tearing { 46 } else { 20 } {
                            if mob.creaking_home.is_some() && (tearing || source.death_ticks >= 20)
                            {
                                self.crumble_creaking(&mob);
                            }
                            // LivingEntity.tickDeath precedes tickEffects. Test the
                            // snapshot before decrementing the final duration.
                            if !source.effects.is_empty()
                                || matches!(source.kind.cube_size(), Some(2 | 4))
                                || source.sulfur_split_count() > 0
                            {
                                removals.push(source);
                            }
                            removed.push(mob);
                            continue;
                        }
                    } else if mob.health <= 0. {
                        // A lethal effect skips AI. Death time begins next tick.
                        deaths.push(mob.clone());
                    } else if !mob.no_ai && !mob.brain.unaware {
                        if mob.kind.camel() {
                            self.camel_before_travel(&mut mob, chunks, &block);
                        }
                        if mob.kind == Kind::Drowned {
                            mob.brain.drowned.water = mob.immersion(&self.registry, &block)[0] > 0.;
                            mob.brain.drowned.bright = climate.bright_outside();
                            mob.brain.drowned.sea_level = self.sea_level;
                        }
                        if mob.kind.guardian() {
                            mob.brain.guardian.water =
                                mob.immersion(&self.registry, &block)[0] > 0.;
                        }
                        self.ambient(&mut mob);
                        decisions.base_tick(&mut mob);
                        if mob.kind.spider()
                            && let Some(chunk) = terrain.get(&pos)
                        {
                            climate.eye_light(&mut mob, chunk, &self.registry, false)?;
                        }
                        // Blaze.aiStep damps descent before the normal goal,
                        // travel and gravity passes, including during a chase.
                        if mob.kind == Kind::Blaze && !mob.pose.grounded && mob.pose.motion[1] < 0.
                        {
                            mob.pose.motion[1] *= 0.6;
                        }
                        if mob.kind == Kind::Strider {
                            let vehicle = mob.brain.mob_mount.and_then(|id| {
                                grid(pos)
                                    .filter_map(|cell| next.get(&cell))
                                    .flatten()
                                    .find(|m| m.id == id)
                                    .or_else(|| group.iter().find(|m| m.id == id))
                            });
                            mob.strider_temperature_on(&self.registry, &block, vehicle, |mob, cold| {
                                self.approve_strider_temperature(chunks, mob, cold)
                            });
                        }
                        if mob.kind == Kind::Enderman
                            && let Some(intent) =
                                enderman_blocks::select(&mut mob, self.clock.rules().mob_griefing)
                        {
                            carry.push(intent);
                        }
                        let following = if mob.leash.is_some() {
                            self.lead_goal(
                                chunks,
                                ground,
                                &mut mob,
                                &block,
                                &mut staged_drops,
                                knots,
                            )?
                        } else {
                            None
                        };
                        if mob.kind == Kind::Armadillo {
                            wolves.armadillo(
                                &mut mob,
                                ground,
                                &mut staged_drops,
                                &mut animal_events,
                            )?;
                        }
                        decisions.avoid(&mut mob, &block);
                        let previous_prey = mob.brain.prey;
                        let caravan = if mob.kind.llama() {
                            caravans.follow(&wolves, &mut mob)
                        } else {
                            None
                        };
                        let ocelot_goal = if mob.kind == Kind::Ocelot {
                            mob.cat.stalking = false;
                            wolves.stray(&mut mob, true)
                        } else {
                            None
                        };
                        let mut opponent = if mob.kind == Kind::SnowGolem {
                            wolves.snow_target(&mut mob)
                        } else if mob.kind.llama() {
                            wolves.llama_target(&mut mob)
                        } else if matches!(
                            mob.kind,
                            Kind::IronGolem | Kind::PolarBear | Kind::Ocelot
                        ) {
                            wolves.opponent(&mut mob, None)
                        } else if matches!(mob.kind, Kind::Fox | Kind::Panda) {
                            wolves.wild_animal(
                                &mut mob,
                                climate.bright_outside(),
                                ground,
                                &mut staged_drops,
                            )?
                        } else {
                            None
                        };
                        if mob.kind == Kind::Cat {
                            wolves.cat_wake(&mob, ground, &mut staged_drops)?;
                        }
                        let pet_goal = if matches!(mob.kind, Kind::Wolf | Kind::Cat | Kind::Parrot)
                        {
                            wolves.goal(&mut mob, &mut opponent)
                        } else {
                            None
                        };
                        if mob.kind == Kind::Cat {
                            opponent = wolves.cat_target(&mut mob, &decisions);
                        }
                        opponent = decisions.opponent(&mut mob, previous_prey, opponent);
                        let mate = if mob.wolf.following
                            || caravan.is_some()
                            || mob.cat.threat.is_some()
                            || mob.cat.rest.as_ref().is_some_and(|r| r.target.is_some())
                            || mob.brain.tempted.is_some()
                                && matches!(mob.kind, Kind::Cat | Kind::Ocelot)
                            || opponent.is_some()
                            || mob.wolf.sit_goal == Some(true)
                            || mob.wolf.teleport.is_some()
                        {
                            mob.brain.mate = None;
                            mob.brain.love_ticks = 0;
                            None
                        } else {
                            let goal = mates.approach(&mut mob);
                            eggs.observe(&mob, goal);
                            goal
                        };
                        let lure = if mob.kind.llama() && (opponent.is_some() || caravan.is_some())
                        {
                            mob.brain.tempted = None;
                            None
                        } else {
                            food.approach(&mut mob)
                        };
                        let goal = if matches!(mob.kind, Kind::Wolf | Kind::Cat) {
                            pet_goal.or(mate)
                        } else if mob.kind == Kind::Ocelot {
                            ocelot_goal.or(mate)
                        } else if mob.kind.farm_animal()
                            && mob.kind != Kind::Rabbit
                            && mob.baby()
                            && mob.brain.tempted.is_none()
                            && mob.brain.panic <= 0
                            && mob.hurt_ticks != 9
                        {
                            parents.follow(&mut mob)
                        } else {
                            mob.brain.parent = None;
                            mate.or(lure)
                        };
                        let goal = if mob.kind == Kind::Rabbit {
                            grazing.rabbit_goal(
                                self, chunks, &mut mob, &players, &groups, &block, goal,
                            )?
                        } else if matches!(mob.kind, Kind::Fox | Kind::Panda) {
                            if mob.brain.avoiding
                                || mob.brain.avoid_target.is_some()
                                || mob.brain.panic > 0
                                || mob.brain.prey.is_some()
                                || mob.fox.as_ref().is_some_and(|f| f.sleeping())
                                || mob.panda.as_ref().is_some_and(|p| p.blocked())
                                || following.is_some()
                                || goal.is_some()
                            {
                                following.or(goal)
                            } else {
                                let pickup = pickups.mouth_item(self, &mob).map(|p| (p, p));
                                if mob.kind == Kind::Fox {
                                    grazing
                                        .berries(
                                            self,
                                            chunks,
                                            &mut mob,
                                            &block,
                                            ground,
                                            &mut staged_drops,
                                        )?
                                        .or(pickup)
                                } else {
                                    pickup
                                }
                            }
                        } else if mob.kind == Kind::Villager {
                            village.goal(self, chunks, &block, &players, &mut mob)?
                        } else if let Some(copper) = &mob.copper {
                            following.or_else(|| {
                                copper.target.map(|p| {
                                    let center = p.map(|v| f64::from(v) + 0.5);
                                    (center, center)
                                })
                            })
                        } else if mob.kind == Kind::WanderingTrader {
                            self.trader_wander(&mut mob, &groups, &block)?
                        } else if self.zombies_target_turtle_eggs
                            && matches!(
                                mob.kind,
                                Kind::Zombie
                                    | Kind::Husk
                                    | Kind::Drowned
                                    | Kind::ZombieVillager
                                    | Kind::ZombifiedPiglin
                            )
                        {
                            following.or(egg_goals.tick(self, &terrain, &mut mob)?)
                        } else {
                            following.or(goal)
                        };
                        let goal = if mob.kind.patrols_village() {
                            let patrol = mob.village_goal(
                                if goal.is_none() { &patrol_sites } else { &[] },
                                &self.registry,
                                &block,
                            );
                            goal.or(patrol)
                        } else {
                            goal
                        };
                        let sleeping =
                            mob.kind == Kind::Villager && mob.villager.ai.sleeping.is_some();
                        let trading = matches!(mob.kind, Kind::Villager | Kind::WanderingTrader)
                            && mob.villager.trades.customer().is_some();
                        let resting_or_ordered_to_sit = mob.wolf.sit_goal == Some(true)
                            || (mob.leash.is_none()
                                && mob
                                    .copper
                                    .as_ref()
                                    .is_some_and(|c| c.waiting || c.action != 0))
                            || mob.in_shell()
                            || mob.cat.still()
                            || mob.panda.as_ref().is_some_and(|p| p.blocked())
                            || mob
                                .fox
                                .as_ref()
                                .is_some_and(|f| f.sleeping() || f.flags & 4 != 0)
                            || sleeping
                            || mob.kind == Kind::WanderingTrader && mob.trader.drinking > 0
                            || trading;
                        let (input, jump, strike) = if resting_or_ordered_to_sit
                            || mob.wolf.teleport.is_some()
                            || matches!(mob.kind, Kind::Giant | Kind::Mannequin)
                        {
                            ([0.; 2], false, None)
                        } else if let Some(steering) = sniffer::steer(
                            self,
                            live,
                            &block,
                            &mut mob,
                            goal.is_some(),
                            |mob, point| {
                                staged_drops.extend(ground.prepare(
                                    chunks,
                                    ground::Source::Mob(point),
                                    self.reward(
                                        chunks,
                                        "minecraft:gameplay/sniffer_digging",
                                        LiveReward::Gift(mob),
                                    )?,
                                )?);
                                Ok(())
                            },
                        )? {
                            steering
                        } else if village.offer_flower(
                            self,
                            &mut mob,
                            opponent.is_some(),
                            &mut flower_gifts,
                        ) {
                            ([0.; 2], false, None)
                        } else if let Some(steering) = sun.steer(&mut mob, &block) {
                            steering
                        } else if mob.kind == Kind::Wither {
                            self.tick_wither(
                                chunks,
                                live,
                                &mut mob,
                                &players,
                                &groups,
                                &block,
                                &filter,
                                &mut wither_actions,
                            )?;
                            ([0.; 2], false, None)
                        } else if mob.kind == Kind::Creaking {
                            self.creaking_ai(&mut mob, &block, &players, &filter)
                        } else if mob.kind == Kind::Warden {
                            self.warden_ai(
                                chunks,
                                live,
                                &mut mob,
                                &block,
                                &players,
                                &groups,
                                &signals,
                                &mut sonic_hits,
                            )?
                        } else if mob.brain.raid.is_some()
                            && let Some(step) =
                                illagers.banner_step(&mut mob, &nearby_items, &mut banner_takes)
                        {
                            step
                        } else if mob.kind == Kind::Cat
                            && let Some(enemy) = opponent
                        {
                            wolves.cat_chase(&mut mob, enemy)
                        } else if let Some(enemy) = opponent {
                            mob.steer(&self.registry, &block, &[enemy], None)
                        } else if matches!(
                            mob.kind,
                            Kind::Evoker
                                | Kind::Illusioner
                                | Kind::Pillager
                                | Kind::Vindicator
                                | Kind::Vex
                                | Kind::Ravager
                                | Kind::Witch
                        ) {
                            illagers.tick(&mut mob, chunks, &village, &decisions)?
                        } else if mob.kind.nether() {
                            let goal = if mob.kind == Kind::Piglin {
                                goal.or_else(|| {
                                    piglin_pickups.wanted(self, &mob, &nearby_items, &block)
                                })
                            } else {
                                goal
                            };
                            illagers.nether_tick(
                                &mut mob,
                                chunks,
                                &decisions,
                                goal,
                                &mut no_ingots,
                                ground,
                                &mut staged_drops,
                            )?
                        } else if mob.kind == Kind::Allay {
                            let (input, jump) = couriers.steer(chunks, &mut mob);
                            (input, jump, None)
                        } else if mob.kind == Kind::Bee {
                            bees.steer(&mut mob, goal, &players, live, &decisions)
                        } else if mob.kind == Kind::Parrot {
                            let input = bees.parrot(&mut mob, pet_goal, &groups)?;
                            (input, false, None)
                        } else if mob.kind == Kind::Bat {
                            let input = self.bat_ai(chunks, &block, &players, &mut mob);
                            (input, false, None)
                        } else if mob.phantom.is_some() {
                            let attack = self.phantom_ai(
                                &mut mob,
                                chunks,
                                &players,
                                &groups,
                                &filter,
                                &block,
                                &mut hissing_cats,
                            )?;
                            ([0.; 2], false, attack)
                        } else if mob.armed_archer() {
                            let combat_players =
                                targeting::combat_players(&mob, &players, &player_visibility);
                            let (steering, shot) = mob.bow_attack(
                                &self.registry,
                                &block,
                                &combat_players,
                                self.difficulty() == Difficulty::Hard,
                                &filter,
                                &resident,
                            );
                            if let Some(target) = shot
                                && self.mob_projectile(chunks, live, &mut mob, target)?
                            {
                                self.play_sound(
                                    "minecraft:entity.skeleton.shoot",
                                    5,
                                    mob.pose.pos,
                                    1.,
                                    mob.bow_pitch(),
                                );
                            }
                            steering
                        } else if mob.kind == Kind::Turtle {
                            fish.turtle(&mut mob, chunks, goal)
                        } else if mob.kind == Kind::Frog {
                            fish.frog(&mut mob, goal)
                        } else if mob.kind == Kind::Goat {
                            wolves.goat(&mut mob, goal, &fish, ground, &mut staged_drops)?
                        } else if let Some(goal) = caravan {
                            mob.steer(&self.registry, &block, &players, Some(goal))
                        } else if mob.kind == Kind::SnowGolem
                            || (mob.kind.llama()
                                && opponent.is_some()
                                && mob.passenger().is_none()
                                && (mob.kind != Kind::TraderLlama || mob.brain.panic <= 0))
                        {
                            wolves.ranged_attack(&mut mob, opponent)?
                        } else if mob.kind.aquatic() {
                            fish.steer(&mut mob, chunks, goal, &decisions)
                        } else if mob.kind.guardian() {
                            // ElderGuardian.customServerAiStep staggers pulses by entity id.
                            if mob.kind == Kind::ElderGuardian
                                && mob.ticks.wrapping_add(mob.id) % 1200 == 0
                            {
                                elders.push(mob.guardian_strike(0));
                            }
                            fish.guardian(&mut mob)
                        } else if mob.kind == Kind::Breeze {
                            let (input, jump) =
                                self.breeze_ai(chunks, live, &mut mob, &block, &players, &groups)?;
                            (input, jump, None)
                        } else if mob.kind == Kind::HappyGhast {
                            let height = self.dimension.build_range();
                            let input = mob.happy_flight(
                                &self.registry,
                                &block,
                                &players,
                                goal.map(|g| g.0),
                                |point| {
                                    let [x, y, z] = point.map(|v| v.floor() as i32);
                                    terrain
                                        .get(&ChunkPos::new(x >> 4, z >> 4))
                                        .and_then(|chunk| {
                                            chunk
                                                .heightmap(
                                                    "MOTION_BLOCKING",
                                                    x,
                                                    z,
                                                    height.len() as u32,
                                                )
                                                .ok()
                                                .flatten()
                                        })
                                        .is_some_and(|top| height.start < top && top < y)
                                },
                            )?;
                            (input, false, None)
                        } else if mob.kind == Kind::Ghast {
                            let combat_players =
                                targeting::combat_players(&mob, &players, &player_visibility);
                            let (warn, shot) =
                                mob.ghast_attack(&self.registry, &block, &combat_players, &filter);
                            if (warn || shot.is_some()) && !mob.silent {
                                let at = mob.pose.pos.map(|v| v.floor() as i32);
                                if let Some(cell) = chunks.get(&mob.pose.chunk()) {
                                    cell.effects.level_event_data(
                                        at,
                                        if warn { 1015 } else { 1016 },
                                        0,
                                    );
                                }
                            }
                            if let Some(volley) = shot {
                                self.launch_fireball(chunks, live, &mob, volley)?;
                            }
                            let height = self.dimension.build_range();
                            mob.ghast_float(&self.registry, &block, |point| {
                                let [x, y, z] = point.map(|v| v.floor() as i32);
                                terrain
                                    .get(&ChunkPos::new(x >> 4, z >> 4))
                                    .and_then(|chunk| {
                                        chunk
                                            .heightmap("MOTION_BLOCKING", x, z, height.len() as u32)
                                            .ok()
                                            .flatten()
                                    })
                                    .is_some_and(|top| height.start < top && top < y)
                            })?;
                            ([0.; 2], false, None)
                        } else if mob.kind == Kind::Blaze {
                            let combat_players =
                                targeting::combat_players(&mob, &players, &player_visibility);
                            let (steering, shot) =
                                self.blaze_attack(&mut mob, &block, &combat_players, &decisions);
                            if let Some(volley) = shot {
                                self.launch_fireball(chunks, live, &mob, volley)?;
                            }
                            steering
                        } else if mob.kind == Kind::Shulker {
                            let combat_players =
                                targeting::combat_players(&mob, &players, &player_visibility);
                            self.shulker_ai(
                                &mut mob,
                                chunks,
                                &block,
                                &combat_players,
                                peaceful,
                                &decisions,
                            )?;
                            ([0.; 2], false, None)
                        } else if mob.sulfur_cube.is_some() {
                            self.sulfur_ai(
                                chunks,
                                live,
                                ground,
                                &mut mob,
                                sulfur_items.as_ref().unwrap(),
                                &block,
                                &players,
                                &mut sulfur_pickups,
                            )?
                        } else if mob.kind == Kind::Enderman {
                            let light = terrain.get(&pos).map_or(0., |chunk| {
                                climate.enderman_daylight(&mob, chunk, &self.registry)
                            });
                            self.enderman_ai(
                                &mut mob, chunks, live, &block, &hunt, light, &decisions,
                            )
                        } else if mob.kind == Kind::Endermite
                            && let Some(enemy) = hunt.retaliation(&mob)
                        {
                            mob.steer(&self.registry, &block, &[enemy], None)
                        } else if mob.kind == Kind::ZombifiedPiglin {
                            let target =
                                self.piglin_ai(&mut mob, chunks, &block, &players, &decisions);
                            mob.steer(&self.registry, &block, target.as_slice(), goal)
                        } else if mob.kind == Kind::Silverfish {
                            infestation.steer(self, &mut mob, &block, &players, &filter)
                        } else if (mob.kind.undead_horse() || mob.kind == Kind::CamelHusk)
                            && let Some(rider) = mob.mob_passenger()
                            && let Some(prey) = group
                                .iter()
                                .find(|m| m.id == rider && m.health > 0.)
                                .and_then(|r| r.brain.prey)
                            && let Some(enemy) =
                                players.iter().find(|p| p.id == prey && p.vulnerable)
                        {
                            // Navigate with the mount's dimensions. The passenger keeps
                            // its own melee cooldown or bow draw and visibility checks.
                            let [x, _, z] = enemy.pos;
                            let pursue = matches!(mob.kind, Kind::ZombieHorse | Kind::CamelHusk)
                                || (mob.pose.pos[0] - x).hypot(mob.pose.pos[2] - z) > 15.;
                            mob.brain.tempted = None;
                            if pursue {
                                mob.steer(
                                    &self.registry,
                                    &block,
                                    &players,
                                    Some((enemy.pos, [x, enemy.eye, z])),
                                )
                            } else {
                                mob.brain.path.clear();
                                ([0.; 2], false, None)
                            }
                        } else if mob.kind.horse_family() {
                            self.equine_ai(&mut mob, chunks, &block, &players, goal)
                        } else if mob.saddle.is_some() && mob.steer_rider() {
                            ([0., 1.], false, None)
                        } else if mob.kind == Kind::Sheep
                            && mob.brain.mate.is_none()
                            && mob.brain.parent.is_none()
                            && mob.brain.tempted.is_none()
                            && grazing.tick(self, chunks, &mut mob, &block)?
                        {
                            ([0., 0.], false, None)
                        } else {
                            let combat_players =
                                targeting::combat_players(&mob, &players, &player_visibility);
                            let unseen_resident = decisions.unseen_resident(&mob);
                            mob.steer_residents(
                                &self.registry,
                                &block,
                                &combat_players,
                                goal,
                                &filter,
                                &resident,
                                unseen_resident,
                            )
                        };
                        let (input, jump) = if sun.restrict(&mut mob) {
                            ([0.; 2], false)
                        } else if mob.kind == Kind::Rabbit {
                            let [water, lava] = mob.immersion(&self.registry, &block);
                            mob.rabbit_jump(
                                input,
                                jump,
                                water > mob.fluid_jump_threshold() || lava > 0.,
                            )
                        } else {
                            (input, jump)
                        };
                        if std::mem::take(&mut mob.brain.drowned.release)
                            && let Some(id) = mob.brain.prey
                            && let Some(target) = opponent
                                .filter(|t| t.id == id)
                                .or_else(|| decisions.resolve(id))
                        {
                            self.mob_projectile(chunks, live, &mut mob, target)?;
                            self.play_sound(
                                "minecraft:entity.drowned.shoot",
                                5,
                                mob.pose.pos,
                                1.,
                                mob.bow_pitch(),
                            );
                        }
                        alerts.observe(source, &mob);
                        if mob.kind == Kind::PolarBear {
                            mob.bear_warning = mob.bear_warning.saturating_sub(1);
                            if !mob.brain.pursuing || mob.brain.prey.is_none() {
                                mob.bear_standing = false;
                            }
                            if mob.bear_standing && mob.bear_warning == 0 {
                                if !mob.silent {
                                    self.play_sound(
                                        "minecraft:entity.polar_bear.warning",
                                        6,
                                        mob.pose.pos,
                                        1.,
                                        1.,
                                    );
                                }
                                mob.bear_warning = 40;
                            }
                        }
                        if let Some(strike) = strike {
                            if mob.panda.as_ref().is_some_and(|p| p.variant() != 6) {
                                // The non-aggressive PandaHurtByTargetGoal
                                // stops at the next selector update after a bite.
                                mob.brain.prey = None;
                                mob.brain.pursuing = false;
                                mob.brain.path.clear();
                            }
                            if strike.kind == Kind::Warden {
                                self.voice(&mut mob, "attack_impact");
                            } else if strike.kind == Kind::IronGolem {
                                self.play_sound(
                                    "minecraft:entity.iron_golem.attack",
                                    6,
                                    mob.pose.pos,
                                    1.,
                                    1.,
                                );
                            }
                            if let Some(goat) = &mob.goat {
                                knockback.insert(mob.id, goat.impulse);
                            } else if let Some(level) = mob.attack_knockback() {
                                knockback.insert(mob.id, level);
                            }
                            strikes.push(strike);
                        }
                        if mob.brain.cart.is_some() || mob.brain.mob_mount.is_some() {
                            // Entity.rideTick leaves positioning to the vehicle.
                            mob.pose.pos = source.pose.pos;
                            mob.pose.motion = [0.; 3];
                            mob.pose.grounded = false;
                            mob.fall_distance = 0.;
                        } else if mob.kind == Kind::Shulker {
                            // Shulker.move handles a block lid by attempting a teleport.
                            if lid_pushes
                                .iter()
                                .any(|(strip, _)| mob.body(mob.pose.pos).intersects_entity(strip))
                            {
                                self.teleport_shulker(&mut mob, chunks, live);
                            }
                            self.shulker_attachment(&mut mob, chunks, live)?;
                            sentries.animate(&mut mob, &mut lid_boxes);
                        } else if mob.kind == Kind::Vex {
                            illagers.fly(&mut mob);
                        } else if sleeping
                            || mob
                                .mannequin
                                .as_deref()
                                .is_some_and(crate::mobs::Mannequin::immovable)
                        {
                            mob.pose.motion = [0.; 3];
                        } else {
                            for &(strip, delta) in &lid_pushes {
                                if mob.body(mob.pose.pos).intersects_entity(&strip) {
                                    mob.push_lid(&self.registry, &block, delta, &lid_boxes)?;
                                }
                            }
                            if !move_guard::reset(guard_velocity, &mut mob.pose, |min, max| {
                                live.owns_area(min, max)
                            }) {
                                bounce = self.travel_resident(
                                    &mut mob,
                                    Some(live),
                                    fluids,
                                    &block,
                                    input,
                                    jump,
                                    &lid_boxes,
                                )?;
                            }
                        }
                        if mob.kind == Kind::Rabbit
                            && mob.rabbit.jumps != source.rabbit.jumps
                            && !mob.silent
                        {
                            use crate::random::RandomSource;
                            let mut rng = mob.brain.rng();
                            let pitch = ((rng.next_float() - rng.next_float()) * 0.2 + 1.) * 0.8;
                            mob.brain.random = rng.state().seed;
                            self.play_sound(
                                "minecraft:entity.rabbit.jump",
                                6,
                                source.pose.pos,
                                1.,
                                pitch,
                            );
                        }
                        mob.pose.validate()?;
                        if !terrain.contains_key(&mob.pose.chunk()) {
                            // No implicit ticket acquisition or cross-owner edit.
                            mob.pose = source.pose;
                            bounce = None;
                        }
                        if self.approve_mob_move(&mut mob, source.pose, live, &terrain) {
                            bounce = None;
                        }
                        if mob.kind.cube_size().is_some() || mob.sulfur_cube.is_some() {
                            if mob.pose.grounded && !mob.brain.was_on_ground {
                                self.voice(&mut mob, "squish");
                            }
                            mob.brain.was_on_ground = mob.pose.grounded;
                        }
                        if mob.kind.zombie() && mob.brain.march.is_some() {
                            zombie_doors.tick(self, &mut mob, chunks, &block);
                        }
                        if mob.kind == Kind::Ravager {
                            ravagers.tick(self, &mut mob);
                        }
                        if !matches!(mob.kind, Kind::Shulker | Kind::Mannequin)
                            && mob.phantom.is_none()
                        {
                            mob.turn_body(source.pose.pos);
                        }
                        if mob.kind == Kind::Breeze
                            && mob.pose.grounded
                            && source.fall_distance > 3.
                        {
                            self.play_sound(
                                "minecraft:entity.breeze.land",
                                5,
                                mob.pose.pos,
                                1.,
                                1.,
                            );
                        }
                        farmland_landing = self.landing(&mut mob, source, &block);
                        if !matches!(mob.kind, Kind::Turtle | Kind::Bat)
                            && mob.pose.grounded
                            && mob.pose.pos != source.pose.pos
                            && let Some(pos) = farming::turtle::support(
                                &self.registry,
                                mob.body(mob.pose.pos),
                                mob.pose.pos,
                                source.pose.pos,
                                &block,
                            )
                            && self.clock.rules().mob_griefing
                        {
                            let fall = (source.fall_distance > 0.
                                || (!source.pose.grounded && source.pose.pos[1] > mob.pose.pos[1]))
                                && !matches!(
                                    mob.kind,
                                    Kind::Zombie
                                        | Kind::Drowned
                                        | Kind::Husk
                                        | Kind::ZombieVillager
                                        | Kind::ZombifiedPiglin
                                );
                            let entity = crate::play::PlateEntity::Mob(
                                mob.id,
                                crate::play::HitMob {
                                    uuid: mob.uuid,
                                    kind: mob.kind.id(),
                                    pose: mob.pose,
                                    health: mob.health,
                                },
                            );
                            stepped_eggs.push((pos, entity, fall));
                        }
                    } else {
                        self.ambient(&mut mob);
                        if mob.kind.camel() {
                            self.camel_before_travel(&mut mob, chunks, &block);
                        }
                        // Bukkit awareness disables goal selection, independently
                        // of NoAI. Continue travel with zero steering input.
                        let ridden = mob.saddle.is_some() && mob.steer_rider();
                        if ridden
                            || !mob.no_ai
                                && mob.brain.cart.is_none()
                                && mob.brain.mob_mount.is_none()
                        {
                            let input = if !ridden {
                                [0.; 2]
                            } else if mob.kind.equine() {
                                mob.ridden_input()
                            } else {
                                [0., 1.]
                            };
                            if !move_guard::reset(guard_velocity, &mut mob.pose, |min, max| {
                                live.owns_area(min, max)
                            }) {
                                bounce = self.travel_resident(
                                    &mut mob,
                                    Some(live),
                                    fluids,
                                    &block,
                                    input,
                                    false,
                                    &lid_boxes,
                                )?;
                            }
                            if !terrain.contains_key(&mob.pose.chunk()) {
                                mob.pose = source.pose;
                                bounce = None;
                            }
                        }
                        if self.approve_mob_move(&mut mob, source.pose, live, &terrain) {
                            bounce = None;
                        }
                    }
                    if let Some(surface) = bounce {
                        bounces.push((surface, mob.pose.pos, mob.contact_entity()));
                    }
                    if living {
                        if mob.kind.camel() && mob.health > 0. {
                            self.camel_after_travel(&mut mob, chunks, &block);
                        }
                        if mob.kind == Kind::Bat {
                            bat::after_travel(&mut mob);
                        }
                        mob.fish.rain = matches!(mob.kind, Kind::Axolotl | Kind::Dolphin)
                            && terrain
                                .get(&mob.pose.chunk())
                                .is_some_and(|chunk| climate.in_rain(&mob, chunk, &self.registry));
                        mob.environment(
                            &self.registry,
                            fluids,
                            &block,
                            source,
                            |mob, pos, kind| match kind {
                                BeforeExtinguish::Column(column) => {
                                    farming::bubble::inside(self, chunks, column, || {
                                        mob.contact_entity()
                                    })
                                }
                                BeforeExtinguish::Powder => {
                                    melting.push((pos, powder::source(mob)));
                                    Ok(false)
                                }
                                BeforeExtinguish::Cauldron => cauldrons.extinguish(
                                    self,
                                    chunks,
                                    mob,
                                    pos,
                                    mob.body(mob.pose.pos),
                                ),
                            },
                        )?;
                        if let Some(pos @ [x, y, z]) = farmland_landing
                            && let Some(state) = terrain
                                .get(&ChunkPos::new(x >> 4, z >> 4))
                                .and_then(|chunk| chunk.block(x, y, z))
                        {
                            landings.push((
                                pos,
                                state.clone(),
                                farming::trample::Actor::Mob(mob.id, mob.contact_actor()),
                            ));
                        }
                        if mob.kind == Kind::Wolf && mob.health > 0. {
                            let wet = mob.immersion(&self.registry, &block)[0] > 0.
                                || terrain.get(&mob.pose.chunk()).is_some_and(|chunk| {
                                    climate.in_rain(&mob, chunk, &self.registry)
                                });
                            self.wolf_shake(&mut mob, wet);
                        }
                        if mob.kind.sensitive_to_water()
                            && mob.health > 0.
                            && let Some(chunk) = terrain.get(&mob.pose.chunk())
                            && climate.in_rain(&mob, chunk, &self.registry)
                        {
                            mob.hurt_water(&self.registry);
                        }
                        if mob.kind == Kind::SnowGolem && mob.health > 0. {
                            let pos = mob.pose.pos.map(|v| v.floor() as i32);
                            if self.dimension == crate::level::BuiltinDimension::Nether
                                || natural::habitat::biome(self, &terrain, pos).is_some_and(
                                    |biome| {
                                        matches!(
                                            biome.to_string_lossy().as_ref(),
                                            "minecraft:desert"
                                                | "minecraft:badlands"
                                                | "minecraft:eroded_badlands"
                                                | "minecraft:wooded_badlands"
                                                | "minecraft:savanna"
                                                | "minecraft:windswept_savanna"
                                                | "minecraft:savanna_plateau"
                                        )
                                    },
                                )
                            {
                                mob.melt_snow(&self.registry);
                            }
                            if self.clock.rules().mob_griefing {
                                snow_trails.push((
                                    mob.id,
                                    events::HitMob {
                                        uuid: mob.uuid,
                                        kind: mob.kind.id(),
                                        pose: mob.pose,
                                        health: mob.health,
                                    },
                                ));
                            }
                        }
                        let y = mob.pose.pos[1];
                        if self.above_ceiling(y) {
                            mob.hurt_void(&self.registry);
                        } else if y < f64::from(self.dimension.build_range().start)
                            + void_offset && void_damage > 0.
                        {
                            mob.hurt_void_with_amount(&self.registry, void_damage);
                        }
                        self.hurt_effects(chunks, &mut mob, sequence, &mut silverfish)?;
                        if mob.health <= 0. {
                            deaths.push(mob.clone());
                        } else if mob.endermite_expired()
                            || mob.trader_expired()
                            || self.trader_llama_expired(&mut mob)
                        {
                            continue;
                        } else if let Some(chunk) = terrain.get(&mob.pose.chunk()) {
                            climate.apply(&mut mob, chunk, &self.registry)?;
                            if mob.kind == Kind::HappyGhast && climate.ghast_healing(&mob, chunk) {
                                self.regain(chunks, &mut mob, 1., "CUSTOM");
                            }
                            if mob.kind == Kind::Villager {
                                mob.villager.decay_gossip(self.clock.game_time());
                            }
                            let turtle_maturing = mob.kind == Kind::Turtle && mob.age == -1;
                            mob.age_tick();
                            if turtle_maturing && mob.age == 0 && self.clock.rules().mob_drops {
                                staged_drops.extend(ground.prepare(
                                    chunks,
                                    ground::Source::Mob(mob.pose.pos),
                                    self.reward(
                                        chunks,
                                        "minecraft:gameplay/turtle_grow",
                                        LiveReward::Gift(&mob),
                                    )?,
                                )?);
                            }
                            if mob.kind == Kind::Tadpole && !mob.age_locked {
                                mob.age += 1;
                                if mob.age >= 24_000 {
                                    if self.convert_mob(&mob, chunks, &mut next)? {
                                        continue;
                                    }
                                    // A vetoed metamorphosis restarts the growth clock.
                                    mob.age = 0;
                                }
                            }
                            self.horse_tick(chunks, &mut mob);
                            self.growth_particles(&mut mob)?;
                            if mob.kind == Kind::Chicken {
                                staged_drops.extend(self.lay_egg(&mut mob, chunks, ground)?);
                            }
                        }
                    }
                }
                // Zombie.tick runs drowningTracker after super.tick.
                if matches!(mob.kind, Kind::Husk | Kind::Zombie)
                    && mob.conversion_due()
                    && self.convert_mob(&mob, chunks, &mut next)?
                {
                    continue;
                }
                if !mob.no_ai
                    && !mob.brain.unaware
                    && mob.kind == Kind::Allay
                    && mob.health > 0.
                    && mob.allay.held.is_some()
                {
                    couriers.reached(&mob);
                }
                if !mob.no_ai
                    && !mob.brain.unaware
                    && mob.kind == Kind::Bee
                    && (mob.bee.request_entry || mob.bee.grow_crops)
                {
                    bee_actions.push((mob.pose.chunk(), mob.id));
                }
                if !mob.no_ai && !mob.brain.unaware {
                    if mob.interacts_with_doors() {
                        village.check_doors(&mut mob, &block, &self.registry);
                    }
                    if mob.kind == Kind::Villager {
                        village.check_bed(&mut mob, &block, &self.registry);
                        village.collect_meal(&mut mob);
                    }
                }
                if mob.kind == Kind::CopperGolem && mob.health > 0. {
                    copper_golems.push((mob.pose.chunk(), mob.id));
                }
                if mob.kind == Kind::Dolphin && mob.health > 0. && !mob.no_ai && !mob.brain.unaware
                {
                    dolphins.push((mob.pose.chunk(), mob.id));
                }
                if let Some(request) = self.portal_contact(&mut mob, source, &terrain, chunks) {
                    departures.push(request);
                }
                if mob.health > 0. && mob.filled_sulfur_cube() {
                    self.sulfur_push_players(&mut mob, live, &players);
                    if sulfur::hot_contact(&mob).is_some() {
                        hot_cubes.push(mob.clone());
                    }
                }
                next.entry(mob.pose.chunk()).or_default().push(mob);
            }
        }
        crate::scheduler::trace::mark("mob_loop");
        sentries.push_mobs(&mut next, &self.registry, &block, &lid_boxes, live)?;
        wolves.cat_contacts(&mut next, &mut strikes, &mut deaths, &mut silverfish)?;
        let released = wolves.resolve(&mut next, &mut strikes, &mut deaths, &mut silverfish)?;
        for (surface, origin, actor) in bounces {
            circuit::bounce(chunks, self, surface, origin, actor);
        }
        alerts::resolve_melee(
            self,
            chunks,
            &mut next,
            &mut strikes,
            &mut deaths,
            &mut silverfish,
        )?;
        hunt.resolve(
            chunks,
            self,
            &mut next,
            &mut strikes,
            &mut deaths,
            &mut silverfish,
        )?;
        self.sonic_impacts(chunks, sonic_hits, &mut next, &mut deaths, &mut silverfish)?;
        ravagers.roar(chunks, self, &mut next, &mut deaths, &mut silverfish)?;
        for (pos, entity, fall) in stepped_eggs {
            let contact = farming::turtle::Contact::Step([fall, true]);
            farming::turtle::touch(self, chunks, ground, flow, pos, entity, contact)?;
        }
        egg_goals.finish(self, &mut next, chunks, ground, flow)?;
        for id in hissing_cats {
            if let Some(cat) = next
                .values_mut()
                .flatten()
                .find(|m| m.id == id && m.health > 0.)
            {
                self.voice(cat, "hiss");
            }
        }
        fish.lay_eggs(&mut next, chunks, ground, flow)?;
        fish.lay_spawn(&mut next, chunks, ground, flow)?;
        fish.resolve(
            chunks,
            &mut next,
            &mut strikes,
            &mut deaths,
            &mut silverfish,
        )?;
        let raid_doors = std::mem::take(&mut illagers.doors);
        illagers.finish(&mut next);
        if residents {
            self.village_gossip(&mut next, live, &block);
        }
        alerts.publish(self, &mut next, &decisions, &block);
        for mob in horsemen {
            riding = true;
            next.entry(mob.pose.chunk()).or_default().push(mob);
        }
        if riding {
            conversion::rebind_passengers(&mut next);
            ravager::position_riders_with_players(&mut next, &players, live);
        }
        let max_cramming = self.clock.rules().max_entity_cramming;
        let contacts =
            if max_cramming > 0 && collision_mode == crate::config::EntityCollisionMode::Vanilla {
                let columns: HashSet<_> = next.keys().copied().flat_map(grid).collect();
                let snapshot = {
                    let state = self.state.lock().unwrap();
                    let moved: HashSet<_> = groups.iter().map(|(key, _)| *key).collect();
                    columns
                        .iter()
                        .filter(|pos| !moved.contains(pos))
                        .filter_map(|pos| state.by_chunk.get(pos).cloned())
                        .collect::<Vec<_>>()
                };
                self.cramming_contacts(&columns, &snapshot, &next, &players, |key| {
                    !next.contains_key(&key) || !ticking(key)
                })
            } else {
                cramming::Contacts::default()
            };
        crate::mobs::push_groups(
            &self.registry,
            &mut next,
            collision_mode,
            no_spawner_collision,
            max_cramming,
            self.player_cramming.collision_limit,
            self.player_cramming.only_players,
            self.player_cramming.ignore_climbing,
            ticking,
            |key, bounds, limit| contacts.overlaps(key, bounds, None, limit),
            |mob, previous| {
                self.hurt_effects(chunks, mob, previous, &mut silverfish)?;
                if mob.health <= 0. {
                    deaths.push(mob.clone());
                }
                Ok(())
            },
        )?;
        self.push_player_contacts(
            live,
            &mut next,
            collision_mode,
            no_spawner_collision,
            ticking,
        );
        village.finish_flower_offers(&mut next, flower_gifts)?;
        village.queue_defense(&mut next, live);
        village.births(self, chunks, &mut next, &terrain, &block, live)?;
        chunks.eye_light = climate.eye_light;
        crate::scheduler::trace::mark("mob_collisions");
        let mut breeding = eggs.finish(self, &mut next, live, chunks, |parent, egg| {
            let mut batch =
                ground.prepare(chunks, ground::Source::Mob(parent.pose.pos), vec![egg])?;
            batch.retain(|drop| self.carrier_event(chunks, parent, drop, true, 0));
            let dropped = !batch.is_empty();
            staged_drops.extend(batch);
            Ok(dropped)
        })?;
        breeding.extend(mates.finish(self, &mut next, &terrain, live)?);
        let publication = if deaths.is_empty()
            && staged_drops.is_empty()
            && breeding.is_empty()
            && departures.is_empty()
        {
            None
        } else {
            let guard = self.rewards.read().unwrap();
            ground.award_breeding(chunks, &breeding)?;
            if !deaths.is_empty() {
                self.loot(chunks, ground, &mut deaths)?;
                for death in &deaths {
                    if let Some(mob) = next
                        .get_mut(&death.pose.chunk())
                        .and_then(|group| group.iter_mut().find(|mob| mob.id == death.id))
                    {
                        mob.health = death.health;
                        mob.leash = death.leash;
                    }
                }
            }
            if !staged_drops.is_empty() {
                ground.publish(staged_drops);
            }
            Some(guard)
        };
        grazing.publish(self, chunks);
        let conversion_checkpoint = publication.is_none()
            && next
                .values()
                .flatten()
                .any(|mob| mob.brain.conversion_source.is_some() && mob.brain.cart.is_some());
        let conversion_checkpoint = conversion_checkpoint.then(|| self.rewards.read().unwrap());
        self.rebind_conversion_vehicles(&mut next);
        for mob in next.values_mut().flatten() {
            self.publish_hurt_criterion(mob);
        }
        let mut state = self.state.lock().unwrap();
        // A synchronous listener can edit the published group while the AI
        // is working on a snapshot. Carry only those edits into its successor.
        for (key, original) in &groups {
            let Some(current) = state
                .by_chunk
                .get(key)
                .filter(|g| !Arc::ptr_eq(g, original))
            else {
                continue;
            };
            for edited in current.iter() {
                if let Some(old) = original.iter().find(|m| m.id == edited.id)
                    && (edited.brain.target_revision != old.brain.target_revision
                        || edited.brain.unaware != old.brain.unaware
                        || edited.brain.aggressive != old.brain.aggressive)
                    && let Some(mob) = next.values_mut().flatten().find(|m| m.id == edited.id)
                {
                    mob.merge_plugin_ai(old, edited);
                }
            }
        }
        for mut mob in removed {
            if let Some(copper) = &mut mob.copper {
                copper.stop();
            }
            if state.removed.len() == 512 {
                state.removed.pop_front();
            }
            state.removed.push_back(mob);
        }
        debug_assert!(next.keys().all(|&pos| live.owns(pos)));
        if let Some(columns) = &mut state.charge_columns {
            for (key, _) in &groups {
                columns.remove(key);
            }
            columns.extend(next.iter().filter_map(|(&key, group)| {
                group.iter().any(natural::charge_candidate).then_some(key)
            }));
        }
        publish_groups(
            &mut state.by_chunk,
            groups.iter().map(|(pos, _)| *pos),
            next,
        );
        let mut portal_drops = Vec::new();
        self.portals.depart(
            &mut state,
            departures,
            |tree| {
                let mut drops = Vec::new();
                for mob in tree.iter().filter(|mob| mob.leash.is_some()) {
                    let lead = crate::player_data::Item::new("minecraft:lead", 1)?;
                    drops.extend(ground.prepare(
                        chunks,
                        ground::Source::Mob(mob.pose.pos),
                        vec![lead],
                    )?);
                }
                Ok(drops)
            },
            &mut portal_drops,
        );
        self.publish_silverfish(state, silverfish);
        if !portal_drops.is_empty() {
            ground.publish(portal_drops);
        }
        drop(conversion_checkpoint);
        drop(publication);
        // Publish movement before trampling so the lift sees every current
        // pose, including other mobs standing on the same block.
        for (pos, state, actor) in landings {
            farming::trample_soil(self, chunks, ground, pos, &state, actor)?;
        }
        cauldrons.publish(self, chunks)?;
        for action in wither_actions {
            self.wither_action(chunks, live, ground, flow, action)?;
        }
        village.defend(self, chunks, live)?;
        village.update_doors(self, chunks, live, ground)?;
        raid_doors.apply(self, chunks, live, ground, flow)?;
        zombie_doors.apply(self, chunks, live, ground, flow)?;
        village.update_beds(self, chunks, live, ground, &released)?;
        infestation.publish(self, chunks, live, ground, flow)?;
        sentries.push_vehicles(self, chunks, live, &lid_boxes);
        sentries.push_players(&self.players, live);
        // The hook can inspect both mob and block state. Finish earlier block
        // edits first and hold no rewards or publication locks over listeners.
        if !animal_events.is_empty()
            && let Some(shared) = self.circuit.upgrade()
            && let Some(circuit) = shared.get()
        {
            for (origin, event, actor) in animal_events {
                circuit.contact_event_at(chunks, self, origin, event, Some(&actor));
            }
        }
        for (key, id) in bee_actions {
            self.bee_action(chunks, key, id)?;
        }
        village.apply_meals(self, chunks, live, ground, flow)?;
        for take in banner_takes {
            self.recover_banner(chunks, ground, take)?;
        }
        pickups.collect(self, chunks, ground)?;
        piglin_pickups.collect(self, chunks, ground)?;
        couriers.deliver(chunks)?;
        for (key, id) in dolphins {
            self.dolphin_items(chunks, ground, live, &nearby_items, key, id)?;
        }
        for (key, id) in copper_golems {
            self.copper_sort(chunks, ground, live, key, id)?;
            self.copper_weather(chunks, ground, flow, live, key, id)?;
        }
        for intent in carry {
            self.enderman_block(chunks, live, ground, flow, intent)?;
        }
        ravagers.publish(self, chunks, live, ground, flow, &players)?;
        for (pos, source) in melting {
            self.melt_powder(chunks, live, ground, flow, source, pos)?;
        }
        if !snow_trails.is_empty() {
            farming::golem::trail(self, chunks, live, ground, flow, snow_trails)?;
        }
        if let Some(rules) = &sulfur_items {
            self.take_sulfur_pickups(ground, rules, sulfur_pickups)?;
        }
        for cube in &hot_cubes {
            self.cube_contacts(chunks, live, ground, cube)?;
        }
        for cube in &sulfur_detonations {
            self.detonate_sulfur_cube(chunks, ground, flow, cube)?;
        }
        for creeper in &detonations {
            if self.detonate_creeper(creeper, chunks, live, ground, flow)? {
                self.creeper_cloud(creeper)?;
                removals.push(creeper);
            }
        }
        for victim in removals {
            // AbstractCubeMob splits before delegating to LivingEntity.remove.
            if let Some(size @ (2 | 4)) = victim.kind.cube_size() {
                self.split_slime(victim, size / 2, chunks, live)?;
            } else if victim.sulfur_split_count() > 0 && victim.health <= 0. {
                self.split_slime(victim, 1, chunks, live)?;
            }
            for effect in victim.effects.iter() {
                use crate::effects::Kind as Effect;
                match effect.kind {
                    Effect::Weaving => self.weave(victim, chunks, live, ground, flow)?,
                    Effect::WindCharged => self.wind_charged(victim, chunks, live, ground, flow)?,
                    Effect::Oozing => self.ooze(victim, chunks, live)?,
                    _ => {}
                }
            }
        }
        for mut elder in elders {
            // MobEffectUtil.addEffectToPlayersAround requires the player to
            // belong to the same ticking region, but does not check sight.
            let teams = self.clock.teams();
            let allied = teams.by_member(&crate::play::operators::format_uuid(elder.uuid));
            for player in &players {
                if !player.vulnerable
                    || (0..3)
                        .map(|i| (elder.pose.pos[i] - player.pos[i]).powi(2))
                        .sum::<f64>()
                        >= 2500.
                    || self.players.shot_player(player.id, live).is_none()
                    || allied.is_some_and(|team| {
                        self.players.mob_target_name(player.id).is_some_and(|name| {
                            teams
                                .by_member(&name)
                                .is_some_and(|other| std::ptr::eq(team, other))
                        })
                    })
                {
                    continue;
                }
                elder.target = player.id;
                self.players
                    .mob_contact(crate::play::roster::MobContact::ElderAppearance, elder);
            }
        }
        for strike in strikes {
            if let Some(&value) = knockback.get(&strike.source) {
                self.players.mob_contact(
                    crate::play::roster::MobContact::AttackKnockback(value),
                    strike,
                );
            } else {
                self.players.mob_strike(strike);
            }
        }
        drop(block);
        chunks.return_terrain(TerrainKind::Residents, terrain);
        Ok(())
    }

    /// The dispatch owns the viewed chunks until publication. Readers of
    /// other regions share only the short snapshot lock.
    fn target(
        &self,
        chunks: &Chunks,
        center: ChunkPos,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
    ) -> Option<(ChunkPos, usize, Mob)> {
        if !(FIRST_ID..END_ID).contains(&entity) || !eye.into_iter().all(f64::is_finite) {
            return None;
        }
        let state = self.state.lock().unwrap();
        grid(center).find_map(|pos| {
            let group = state.by_chunk.get(&pos)?;
            if !chunks.get(&pos).is_some_and(|c| c.editable) {
                return None;
            }
            let (index, mob) = group
                .iter()
                .enumerate()
                .find(|(_, m)| m.id == entity && m.health > 0.)?;
            let bounds = mob.body(mob.pose.pos);
            let distance_squared = (0..3)
                .map(|i| (eye[i] - eye[i].clamp(bounds.min[i], bounds.max[i])).powi(2))
                .sum::<f64>();
            (game::allowed(mob.pose.pos) && distance_squared < reach * reach)
                .then(|| (pos, index, mob.clone()))
        })
    }

    fn approve_strider_temperature(&self, chunks: &Chunks, mob: &Mob, cold: bool) -> bool {
        let Some(callback) = self.strider_temperature_events.get() else {
            return true;
        };
        let key = mob.pose.chunk();
        let Some(owner) = self.owner.upgrade().filter(|owner| owner.owns(key)) else {
            return false;
        };
        let Some(chunk) = chunks
            .get(&key)
            .map(|column| column.chunk.read().unwrap().clone())
        else {
            return false;
        };
        let actor = crate::play::HitMob {
            uuid: mob.uuid,
            kind: mob.kind.id(),
            pose: mob.pose,
            health: mob.health,
        };
        callback(mob.id, actor, cold, chunk, &owner)
    }

    fn melee_target(
        &self,
        chunks: &Chunks,
        center: ChunkPos,
        hit: &Hit,
    ) -> Option<(ChunkPos, usize, Mob)> {
        let target = self.target(chunks, center, hit.entity, hit.eye, hit.reach)?;
        let edges = self.border.at(self.clock.game_time()).edges(self.border.limit);
        melee_target_in_border(target.2.pose.pos, edges).then_some(target)
    }

    // Melee and projectile hits share one reward and publication path.
    // The collector has already released every borrowed group.
    fn commit_impacts(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        uuid: Option<[u8; 16]>,
        mut impacts: Vec<Impact>,
    ) -> io::Result<usize> {
        if impacts.is_empty() {
            return Ok(0);
        }
        for impact in &mut impacts {
            if let Some(uuid) = uuid {
                impact.mob.credit_player_hit(uuid);
            }
            self.attribute_creaking_impact(&mut impact.mob, uuid);
        }
        let silverfish = self.prepare_impacts(chunks, &mut impacts)?;
        let mut deaths = impacts
            .iter_mut()
            .map(|e| &mut e.mob)
            .filter(|mob| mob.health <= 0.)
            .peekable();
        let _death = if deaths.peek().is_some() {
            let guard = self.rewards.read().unwrap();
            self.loot(
                chunks,
                ground.ok_or_else(|| invalid("missing ground store"))?,
                deaths,
            )?;
            Some(guard)
        } else {
            None
        };
        Ok(self.publish_witnessed(chunks, impacts, silverfish))
    }

    // Allocate all triggered spawns before awarding any loot.
    fn prepare_impacts(&self, chunks: &Chunks, impacts: &mut [Impact]) -> io::Result<Vec<Mob>> {
        let mut silverfish = Vec::new();
        for impact in impacts {
            self.check_mob_protection(chunks, &mut impact.mob);
            if impact.mob.brain.infested_hits > 0
                || !impact.mob.brain.reinforcement_targets.is_empty()
            {
                self.hurt_effects(chunks, &mut impact.mob, impact.sequence, &mut silverfish)?;
                // The hurt sound has already consumed its pitch draws.
                impact.sequence = impact.mob.damage_sequence;
            }
        }
        Ok(silverfish)
    }

    // A fatal impact must publish under the same rewards guard as its
    // loot. tick_shots already holds that guard for the entire flight pass.
    fn publish_impacts(&self, mut impacts: Vec<Impact>, silverfish: Vec<Mob>) -> usize {
        for impact in &mut impacts {
            self.attribute_creaking_impact(&mut impact.mob, None);
            self.publish_hurt_criterion(&mut impact.mob);
            if impact.mob.health <= 0. {
                impact.mob.leash = None;
            }
            if impact.sequence != impact.mob.damage_sequence {
                self.hit_sound(&mut impact.mob);
            }
        }
        let mut kills = 0;
        let mut state = self.state.lock().unwrap();
        for impact in impacts {
            kills += usize::from(state.publish_impact(impact));
        }
        self.publish_silverfish(state, silverfish);
        kills
    }

    pub(super) fn criterion_source(
        &self,
        victim: &Mob,
        cause: &'static str,
        attacker: Option<i32>,
        direct_hit: Option<crate::mobs::DamageActor>,
    ) -> CriterionSource {
        let entity = attacker.and_then(|id| {
            if let Some(player) = self
                .players
                .plugin_player_uuid(id)
                .and_then(|uuid| self.players.loot_player(uuid))
            {
                return Some(CriterionEntity::Player(Arc::new(player)));
            }
            self.mob_snapshot(victim.pose.chunk())
                .iter()
                .flat_map(|group| group.iter())
                .find(|mob| mob.id == id)
                .map(CriterionEntity::mob)
        });
        let direct = direct_hit.map_or(true, |hit| Some(hit.id) == attacker);
        CriterionSource {
            cause,
            attacker: entity,
            projectile: direct_hit.map(CriterionEntity::Other),
            direct,
        }
    }

    fn publish_hurt_criterion(&self, mob: &mut Mob) {
        let Some(hit) = mob.criterion_hit.take() else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let Some(uuid) = self.players.shot_player(hit.attacker, &owner) else {
            return;
        };
        self.players.credit_gameplay(uuid, || OwnerEvent::Hurt {
            victim: CriterionEntity::mob(mob),
            source: self.criterion_source(mob, hit.cause, Some(hit.attacker), hit.direct),
            damage: CriterionDamage {
                dealt: hit.dealt,
                taken: hit.taken,
                blocked: false,
            },
        });
    }

    fn death_rewards(
        &self,
        mob: &Mob,
        rng: &mut crate::random::XoroshiroRandomSource,
    ) -> io::Result<(Vec<crate::player_data::Item>, i32)> {
        let player = mob
            .kill_credit
            .filter(|(_, ticks)| *ticks > 0)
            .and_then(|(uuid, _)| self.players.loot_player(uuid));
        let attacker = mob
            .attacker
            .filter(|&id| player.as_ref().is_none_or(|p| p.id != id))
            .and_then(|id| {
                self.mob_snapshot(mob.pose.chunk())
                    .iter()
                    .find_map(|group| {
                        group
                            .iter()
                            .find(|m| m.id == id)
                            .map(|m| crate::mobs::DamageActor {
                                id,
                                kind: m.kind.id(),
                                pos: m.pose.pos,
                            })
                    })
            });
        crate::loot::LootTables::mob_drops(
            self.loot.as_deref(),
            &self.registry,
            mob,
            player.as_ref(),
            attacker,
            rng,
        )
    }

    pub(super) fn reward(
        &self,
        chunks: &Chunks,
        key: &str,
        reward: LiveReward<'_>,
    ) -> io::Result<Vec<crate::player_data::Item>> {
        let [x, y, z] = reward.pos().map(|v| v.floor() as i32);
        let snapshot = |x, z| {
            chunks
                .get(&ChunkPos::new(x >> 4, z >> 4))
                .map(|loaded| loaded.chunk.read().unwrap().clone())
        };
        let chunk = snapshot(x, z);
        let [bx, by, bz] = self.biomes.zoomed_cell([x, y, z]);
        let biome_chunk = if (x >> 4, z >> 4) == (bx >> 4, bz >> 4) {
            chunk.clone()
        } else {
            snapshot(bx, bz)
        };
        let biome = biome_chunk
            .as_ref()
            .and_then(|chunk| chunk.biome(bx, by, bz))
            .map(|name| name.to_string_lossy());
        let Some(loot) = &self.loot else {
            return Ok(Vec::new());
        };
        self.treasure.live_reward(
            loot,
            key,
            &self.registry,
            reward,
            LiveLootLocation {
                dimension: self.dimension.id(),
                chunk: chunk.as_deref(),
                biome: biome.as_deref().unwrap_or_default(),
            },
        )
    }

    fn loot<'a>(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        deaths: impl IntoIterator<Item = &'a mut Mob>,
    ) -> io::Result<()> {
        use crate::experience::OrbOrigin;
        let mob_drops = self.clock.rules().mob_drops;
        let mut drops = Vec::new();
        let mut awards = Vec::new();
        let mut captures = Vec::new();
        let mut credits = Vec::new();
        for mob in deaths {
            // XP provenance and raid participation still distinguish the
            // actual causing player from an earlier player who earned loot.
            let direct = mob.kill_credit.is_some_and(|(uuid, _)| {
                mob.attacker
                    .is_some_and(|id| self.players.plugin_player_uuid(id) == Some(uuid))
            });
            let (mut items, mut xp) = if mob_drops {
                self.death_rewards(mob, &mut reward_random()?)?
            } else {
                let mut items = Vec::new();
                mob.recover_death_inventory(Some(&self.registry), false, &mut items)?;
                (items, 0)
            };
            use crate::play::{MobDeathDecision, MobDeathEvent};
            let decision = self.mob_death_events.as_ref().and_then(|callback| {
                let owner = self.owner.upgrade()?;
                let chunk = chunks.get(&mob.pose.chunk())?.chunk.read().unwrap().clone();
                callback(MobDeathEvent {
                    owner,
                    chunk,
                    entity: mob.id,
                    uuid: mob.uuid,
                    damage_type: mob.damage_type,
                    attacker: mob.attacker,
                    projectile: mob
                        .direct_hit
                        .filter(|actor| Some(actor.id) != mob.attacker)
                        .map(|actor| actor.id),
                    drops: &items,
                    experience: xp,
                })
            });
            let overridden_xp = match decision {
                Some(MobDeathDecision::Revive(health)) => {
                    let max = mob.max_health();
                    let health = health as f32;
                    mob.health = if health.is_nan() {
                        max
                    } else {
                        health.clamp(0., max)
                    };
                    // A positive Bukkit double can round down to zero in Rust health storage.
                    if mob.health == 0. && max > 0. {
                        mob.health = f32::from_bits(1).min(max);
                    }
                    continue;
                }
                Some(MobDeathDecision::Drop {
                    items: replacement,
                    experience,
                }) => {
                    items = replacement;
                    let changed = xp != experience;
                    xp = experience;
                    changed
                }
                None => false,
            };
            if let Some((uuid, _)) = mob.kill_credit {
                credits.push((
                    uuid,
                    mob.kind.id(),
                    mob.brain.raid.filter(|_| direct),
                    direct && mob.brain.raid.is_none() && mob.captain(),
                    OwnerEvent::Killed {
                        victim: CriterionEntity::mob(mob),
                        source: self.criterion_source(
                            mob,
                            mob.damage_type,
                            mob.attacker,
                            mob.direct_hit,
                        ),
                        near_catalyst: false,
                    },
                ));
            }
            if mob.leash.is_some() {
                self.death_lead(chunks, ground, mob, &mut drops)?;
                mob.leash = None;
            }
            let captured = if let Some(bloom) = self.mob_bloom(chunks, mob)? {
                captures.push(bloom);
                true
            } else {
                false
            };
            let mut batch = ground.prepare(chunks, ground::Source::Mob(mob.pose.pos), items)?;
            if mob.kind == Kind::Wither {
                for item in &mut batch {
                    if item
                        .item()
                        .is_some_and(|stack| stack.id == "minecraft:nether_star")
                    {
                        item.set_age(-6000);
                    }
                }
            }
            drops.extend(batch);
            if xp > 0 && (overridden_xp || !captured && mob.kill_credit.is_some()) {
                let origin = match mob.kill_credit {
                    Some((trigger, _)) if direct => OrbOrigin::MobDeath {
                        source: mob.uuid,
                        trigger,
                    },
                    _ => OrbOrigin::EnvironmentalDeath(mob.uuid),
                };
                awards.push((mob.pose.pos, xp, origin));
            }
        }
        if !awards.is_empty() {
            ground.award_many(chunks, &awards)?;
        }
        for bloom in captures {
            bloom.enqueue(self, chunks)?;
        }
        ground.publish(drops);
        for (uuid, kind, member, captain, criterion) in credits {
            self.players.credit_gameplay(uuid, || criterion);
            self.players.credit_mob(uuid, kind);
            if captain {
                self.players.raid_captain(uuid);
            }
            if let Some(raid) = member {
                self.raid_credit(raid, uuid);
            }
        }
        Ok(())
    }
}

impl WorldAccess {
    /// Use the same rest prevention rules as ordinary bed interaction.
    pub fn plugin_bed_threat(&self, head: [i32; 3], player: [u8; 16]) -> Option<bool> {
        let world = self.world.upgrade()?;
        let time = world.time.as_ref()?;
        if time.sleep_settings().sleep_ignores_nearby_mobs {
            return Some(false);
        }
        // A nested callback holding the simulation lock cannot inspect its own snapshot.
        drop(world.mobs.get()?.state.try_lock().ok()?);
        Some(world.monsters_near_bed(head, player))
    }

    /// Install the host's synchronous temperature veto for this dimension.
    pub fn set_strider_temperature_events(
        &self,
        callback: impl Fn(i32, crate::play::HitMob, bool, Arc<ChunkData>, &Arc<TickWorld>) -> bool
            + Send
            + Sync
            + 'static,
    ) -> bool {
        let Some(mobs) = self.mobs.upgrade() else {
            return false;
        };
        mobs.get()
            .is_some_and(|sim| sim.strider_temperature_events.set(Box::new(callback)).is_ok())
    }
}

fn melee_target_in_border([x, _, z]: [f64; 3], edges: [[f64; 2]; 2]) -> bool {
    edges
        .into_iter()
        .zip([x.floor(), z.floor()])
        .all(|([min, max], block)| (min..max).contains(&block))
}

#[derive(Clone)]
pub(in crate::play) struct Hit {
    pub entity: i32,
    pub player: i32,
    pub uuid: [u8; 16],
    pub eye: [f64; 3],
    pub reach: f64,
    pub damage: f32,
    pub knockback: [f64; 2],
    pub sweep: Option<Sweep>,
    pub critical: bool,
    pub cooled: f32,
    pub disable_shield: bool,
}

pub(in crate::play) struct HitOutcome {
    pub hurt: bool,
    pub lost: f32,
    pub center: [f64; 3],
    pub bounds: crate::registry::CollisionBox,
    pub keep_charge: bool,
    pub grounded: bool,
}

impl World {
    // Used only when active player inventories excluded a normal world save.
    pub(in crate::play) fn autosave_pearls(&self) -> io::Result<()> {
        let Some(sim) = self.mobs.get() else {
            return Ok(());
        };
        let store = sim.store.lock().unwrap();
        let Some(store) = store.as_ref() else {
            return Ok(());
        };
        let (owners, flights) = {
            let _rewards = sim.rewards.write().unwrap();
            let owners = sim.players.pearl_owners();
            let flights = sim.checkpoint_flights();
            (owners, flights)
        };
        let pearls = flights
            .iter()
            .flat_map(|group| group.iter())
            .filter(|f| {
                f.shot.kind == crate::thrown::Kind::Pearl
                    && f.shot.hit.is_none()
                    && !owners.contains_key(&f.shooter)
            })
            .map(|f| (&f.shot, f.shooter))
            .collect::<Vec<_>>();
        store.save_pearls(&pearls)
    }

    pub(in crate::play) fn hit_mob(
        &self,
        view: &View,
        hit: Hit,
    ) -> io::Result<Option<(HitOutcome, usize)>> {
        if !(FIRST_ID..END_ID).contains(&hit.entity) || !hit.eye.into_iter().all(f64::is_finite) {
            return Ok(None);
        }
        let center = view.center;
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return Ok(None);
            };
            let Some((pos, index, mut mob)) = sim.melee_target(chunks, center, &hit) else {
                return Ok(None);
            };
            if mob.likes(hit.uuid) {
                return Ok(None);
            }
            let bounds = mob.body(mob.pose.pos);
            let [x, _, z] = mob.pose.pos;
            let (dx, dz) = (x - hit.eye[0], z - hit.eye[2]);
            let norm = dx.hypot(dz);
            let mut kb = hit.knockback;
            if norm > 1e-5 {
                kb[0] += 0.4 * dx / norm;
                kb[1] += 0.4 * dz / norm;
            }
            let before = mob.health;
            let sequence = mob.damage_sequence;
            if hit.damage > 0. && mob.kind.guardian() && !mob.brain.guardian.moving {
                // Reflected damage precedes the guardian's own immunity check.
                sim.players.mob_contact(
                    crate::play::roster::MobContact::Thorns,
                    mob.guardian_strike(hit.player),
                );
            }
            let hurt = hit.damage > 0. && sim.player_damage(&mut mob, hit.damage, kb, hit.player);
            let result = HitOutcome {
                keep_charge: false,
                hurt,
                lost: before - mob.health,
                center: [x, (bounds.min[1] + bounds.max[1]) * 0.5, z],
                bounds,
                grounded: mob.pose.grounded,
            };
            let kills = if hurt {
                let mut impacts = vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }];
                if let Some(sweep) = &hit.sweep {
                    sweep.collect(sim, chunks, center, &hit, bounds, &mut impacts);
                }
                sim.commit_impacts(chunks, ground.get(), Some(hit.uuid), impacts)?
            } else {
                0
            };
            Ok(Some((result, kills)))
        })?
    }

    /// Called only after the receiving player has accepted the primary
    /// hit. Use their actual stance bounds, including on a lethal hit. No
    /// player locks are held while the region resolves nearby mobs.
    pub(in crate::play) fn sweep_mobs(
        &self,
        view: &View,
        hit: &Hit,
        bounds: crate::registry::CollisionBox,
    ) -> io::Result<usize> {
        if hit.sweep.is_none()
            || self.combat_settings().disable_sweeping_edge
            || self.mobs.get().is_none()
        {
            return Ok(0);
        }
        let center = view.center;
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        let hit = hit.clone();
        self.call(center, move |chunks| {
            let sim = simulation.get().unwrap();
            let mut impacts = Vec::new();
            hit.sweep
                .as_ref()
                .unwrap()
                .collect(sim, chunks, center, &hit, bounds, &mut impacts);
            sim.commit_impacts(chunks, ground.get(), Some(hit.uuid), impacts)
        })?
    }

    fn mounted_spawn_chunk_editable(&self, pos: ChunkPos) -> io::Result<bool> {
        if !self.in_place_java() {
            return Ok(true);
        }
        if !self
            .ground
            .get()
            .is_some_and(|ground| ground.writable_entities(pos))
        {
            return Ok(false);
        }
        self.call(pos, move |chunks| {
            chunks.get(&pos).is_some_and(|loaded| loaded.editable)
        })
    }

    pub(in crate::play) fn install_mobs(
        &self,
        directory: &Path,
        registry: Arc<RegistrySnapshot>,
        players: PlayerEntities,
        settings: &PlaySettings,
        dedicated: bool,
    ) -> io::Result<()> {
        let mounted = self.in_place_java();
        if self.copied() && !mounted {
            return Ok(());
        }
        self.install_dragon_phase_events(settings.paper_events.dragon_phase.clone());
        let dimension = self.dimension();
        let mut sim = Simulation {
            in_place_java: mounted,
            treasure: self.treasure.clone(),
            vaults_enabled: self.enchanting.is_some(),
            natural_spawn_pass: Mutex::new(()),
            spawn_limits: self.spawn_limits.clone().unwrap_or_else(|| {
                Arc::new(crate::play::limits::WorldLimits::new(
                    players.limits.clone(),
                ))
            }),
            dimension,
            border: self.border.clone(),
            biomes: exposure::Biomes::load(&registry, self.seed().unwrap_or_default())?,
            seed: self.seed().unwrap_or_default(),
            world_spawn: self.world_spawn.clone(),
            wool: wool::Wool::load(&registry)?,
            painting_variants: paintings::Variants::load(&registry)?,
            paintings: Mutex::default(),
            thunder_chance: settings.thunder_chance,
            skeleton_horse_chance: settings.skeleton_horse_chance,
            baby_zombie_movement_modifier: settings.baby_zombie_movement_modifier,
            wandering_trader: settings.wandering_trader,
            pillager_patrols: settings.pillager_patrols,
            hanging_tick_frequency: settings.hanging_tick_frequency.max(1),
            zombie_villager_infection_chance: settings.zombie_villager_infection_chance,
            zombie_aggressive_towards_villager: settings.zombie_aggressive_towards_villager,
            enable_zombie_pigmen_portal_spawns: settings.enable_zombie_pigmen_portal_spawns,
            nerf_pigmen_from_nether_portals: settings.nerf_pigmen_from_nether_portals,
            mob_spawn_range: settings.mob_spawn_range,
            monster_spawn_max_light_level: settings.monster_spawn_max_light_level.unwrap_or(
                if dimension == crate::level::BuiltinDimension::Nether {
                    15
                } else {
                    0
                },
            ),
            disable_creeper_lingering_effect: settings.disable_creeper_lingering_effect,
            zombies_target_turtle_eggs: settings.zombies_target_turtle_eggs,
            piglins_guard_chests: settings.piglins_guard_chests,
            parrots_are_unaffected_by_player_movement: settings
                .parrots_are_unaffected_by_player_movement,
            animal_foods: settings.consumables.clone(),
            piglin_interests: piglin::Interests::load(&registry)?,
            spawn_enchanting: crate::mobs::SpawnEnchanting::load(&registry)?,
            axes: registry
                .tag_ids("minecraft:item", "minecraft:axes")?
                .unwrap_or_default(),
            puffer_safe: registry
                .tag_ids(
                    "minecraft:entity_type",
                    "minecraft:not_scary_for_pufferfish",
                )?
                .unwrap_or_default(),
            piglin_guarded: registry
                .tag_ids("minecraft:block", "minecraft:guarded_by_piglins")?
                .unwrap_or_default(),
            phantoms: settings.phantoms,
            targeting: settings.targeting.clone(),
            forage: grazing::Forage::load(&registry)?,
            age_lock: settings.paper_events.age_lock.clone(),
            dragon_fireball_hit: settings.paper_events.dragon_fireball_hit.clone(),
            sheep_dye: settings.paper_events.sheep_dye.clone(),
            sheep_regrow: settings.paper_events.sheep_regrow.clone(),
            dirty: self.dirty.clone(),
            circuit: Arc::downgrade(&self.circuit),
            spawner: settings.spawner.clone(),
            farming: settings.farming.clone(),
            combat: settings.combat.clone(),
            projectiles: std::sync::RwLock::new(Arc::new(thrown::Loading::new(
                &settings.projectiles,
            ))),
            default_mode: self.default_mode.clone(),
            shots: Mutex::default(),
            clouds: Mutex::default(),
            boats: Mutex::default(),
            cart_commands: Mutex::default(),
            bullets: Mutex::default(),
            eyes: Mutex::default(),
            fangs: Mutex::default(),
            warden_signals: Mutex::default(),
            raids: Mutex::default(),
            ominous: Mutex::default(),
            dispensing: Mutex::default(),
            falls: Mutex::default(),
            tnt: Mutex::default(),
            spikes: Mutex::default(),
            object_tags: Mutex::default(),
            frames: Mutex::default(),
            cushions: Mutex::default(),
            cushion_events: settings.cushion_events.clone(),
            name_entity_events: settings.name_entity_events.clone(),
            decoration_events: settings.decoration_events.clone(),
            stands: Mutex::default(),
            displays: Mutex::default(),
            maps: self.maps.clone(),
            placed_crystals: Mutex::default(),
            chain_end_crystal_explosions: settings.chain_end_crystal_explosions,
            crystal_chain: Mutex::default(),
            potions: settings.brewing.clone(),
            trees: farming::TreeRules::load(&registry)?,
            aquatic: farming::AquaticRules::load(&registry)?,
            garden: farming::GardenRules::load(&registry)?,
            wither_blocks: farming::WitherBlocks::load(&registry)?,
            lava_barriers: farming::lava_barriers(&registry)?,
            cactus_check_survival_before_growth: settings.cactus_check_survival_before_growth,
            disable_grass_light_checks: settings.disable_grass_light_checks,
            disable_snow_light_checks: settings.disable_snow_light_checks,
            decay_events: settings.decay_events.clone(),
            breed_events: settings.breed_events.clone(),
            fertilize_events: settings.fertilize_events.clone(),
            turtle_events: settings.turtle_events.clone(),
            bat_events: settings.bat_events.clone(),
            strider_temperature_events: OnceLock::new(),
            piglin_barter_events: settings.piglin_barter_events.clone(),
            phantom_events: settings.phantom_events.clone(),
            career_events: settings.career_events.clone(),
            village_defense_events: settings.village_defense_events.clone(),
            villager_item_events: settings.villager_item_events.clone(),
            trade_events: settings.trade_events.clone(),
            villagers: settings.villagers.clone(),
            enter_hive_events: settings.enter_hive_events.clone(),
            regain_events: settings.regain_events.clone(),
            golem_events: settings.golem_events.clone(),
            copper_sort_events: settings.copper_sort_events.clone(),
            shear_entity_events: settings.shear_entity_events.clone(),
            cure_effect_events: settings.cure_effect_events.clone(),
            conversion_events: settings.conversion_events.clone(),
            slime_split_events: settings.slime_split_events.clone(),
            slime_spawn_events: settings.slime_spawn_events.clone(),
            creeper_events: settings.creeper_events.clone(),
            difficulty: self.difficulty.clone(),
            fallback_difficulty: settings.difficulty,
            fire_events: settings.fire_events.clone(),
            form_events: settings.form_events.clone(),
            block_destroy_events: settings.block_destroy_events.clone(),
            block_explode_events: settings.block_explode_events.clone(),
            crystal_hit_events: settings.crystal_hit_events.clone(),
            boat_damage_events: settings.boat_damage_events.clone(),
            vehicle_events: settings.vehicle_events.clone(),
            entity_explode_events: settings.entity_explode_events.clone(),
            entity_change_block_events: settings.entity_change_block_events.clone(),
            enderman_attack_events: settings.enderman_attack_events.clone(),
            pig_zombie_anger_events: settings.pig_zombie_anger_events.clone(),
            warden_anger: settings.warden_anger.clone(),
            witch_events: settings.witch_events.clone(),
            fish_bucket_events: settings.fish_bucket_events.clone(),
            puffer_state_events: settings.puffer_state_events.clone(),
            enderman_escape_events: settings.enderman_escape_events.clone(),
            creeper_prime_events: settings.creeper_prime_events.clone(),
            entity_teleport_events: settings.entity_teleport_events.clone(),
            creature_spawn_events: settings.creature_spawn_events.clone(),
            pre_spawner_spawn_events: settings.pre_spawner_spawn_events.clone(),
            spawner_spawn_events: settings.spawner_spawn_events.clone(),
            mob_move_events: settings.mob_move_events.clone(),
            entity_jump_events: settings.entity_jump_events.clone(),
            entity_damage_item_events: settings.entity_damage_item_events.clone(),
            mob_resurrect_events: settings.mob_resurrect_events.clone(),
            spell_events: settings.spell_events.clone(),
            fang_spawn_events: settings.fang_spawn_events.clone(),
            compost_events: settings.compost_events.clone(),
            shulker_duplicate_events: settings.shulker_duplicate_events.clone(),
            growth_events: settings.growth_events.clone(),
            harvest_events: settings.harvest_events.clone(),
            egg_hatch_events: settings.egg_hatch_events.clone(),
            water_bottle_events: settings.water_bottle_events.clone(),
            potion_splash_events: settings.potion_splash_events.clone(),
            cloud_apply_events: settings.cloud_apply_events.clone(),
            xp_bottle_events: settings.xp_bottle_events.clone(),
            gateway_world: Default::default(),
            portals: portal::Routes::new(settings),
            block_gateways: settings.blacklist_non_player_entities_from_entering_gateway_portals,
            lightning: Mutex::default(),
            hooks: Mutex::default(),
            fishing_events: settings.fishing_events.clone(),
            leash_events: settings.leash_events.clone(),
            knot_events: settings.knot_events.clone(),
            mob_death_events: settings.mob_death_events.clone(),
            armor_stand_events: settings.armor_stand_events.clone(),
            horse_events: settings.horse_events.clone(),
            wolf_events: settings.wolf_events.clone(),
            wolf_sit_events: settings.wolf_sit_events.clone(),
            piston_events: settings.piston_events.clone(),
            piston_break_events: settings.piston_break_events.clone(),
            plate_events: settings.plate_events.clone(),
            game_events: settings.game_events.clone(),
            geyser_events: settings.geyser_events.clone(),
            tnt_events: settings.tnt_events.clone(),
            raid_events: settings.raid_events.clone(),
            trial_spawn_events: settings.trial_spawn_events.clone(),
            vault_events: settings.vault_events.clone(),
            sculk_bloom_events: settings.sculk_bloom_events.clone(),
            sculk: crate::sculk::Rules::load(&registry)?,
            ride_events: settings.ride_events.clone(),
            lightning_events: settings.lightning_events.clone(),
            skeleton_trap_events: settings.skeleton_trap_events.clone(),
            ground_damage_events: settings.ground_damage_events.clone(),
            gateway_events: settings.gateway_events.clone(),
            projectile_hit_events: settings.projectile_hit_events.clone(),
            firework_events: settings.firework_events.clone(),
            arrow_events: settings.arrow_events.clone(),
            wind_launch_events: settings.wind_launch_events.clone(),
            wind_prime_events: settings.wind_prime_events.clone(),
            arrow_pickup_events: settings.arrow_pickup_events.clone(),
            uncertainty: settings.ranged_attack_mob_uncertainty_base_value,
            small_fireball_events: settings.small_fireball_events.clone(),
            fireball_prime_events: settings.fireball_prime_events.clone(),
            bell_events: settings.bell_events.clone(),
            target_hit_events: settings.target_hit_events.clone(),
            dispense_events: settings.dispense_events.clone(),
            inventory_move_events: settings.inventory_move_events.clone(),
            hopper_settings: settings.hopper_settings,
            tnt_settings: settings.tnt_settings,
            inventory_search_events: settings.inventory_search_events.clone(),
            inventory_prepare_events: settings.inventory_prepare_events.clone(),
            inventory_pickup_events: settings.inventory_pickup_events.clone(),
            cauldron_events: self.cauldron_events.clone(),
            owner: Arc::downgrade(&self.live),
            published: self.index.clone(),
            dragon: Arc::downgrade(&self.dragon),
            fluids: self.liquid.get().map(|sim| sim.tables.clone()).or_else(|| {
                settings
                    .fluids
                    .clone()
                    .map(|tables| tables.for_dimension(dimension))
            }),
            loot: Some(settings.loot.clone().unwrap_or_else(|| {
                Arc::new(
                    crate::loot::LootTables::default()
                        .with_datapacks(&Default::default(), &registry),
                )
            })),
            registry,
            players,
            remove_red_death_animation: settings.combat.remove_red_death_animation,
            collision_mode: settings.entity_collision_mode,
            player_cramming: cramming::PlayerSettings::load(settings, directory, dimension)?,
            environment: self.environment,
            vanilla_fixes: settings.vanilla_fixes.clone(),
            reload: self.reload.clone(),
            disable_signals: settings.disable_signals,
            beacon_events: settings.beacon_events.clone(),
            anvil_damage_events: settings.anvil_damage_events.clone(),
            grindstone_events: settings.grindstone_events.clone(),
            note_events: settings.note_events.clone(),
            target_events: settings.target_events.clone(),
            crystal_prime_events: settings.crystal_prime_events.clone(),
            crafter_events: settings.crafter_events.clone(),
            flower_pot_events: settings.flower_pot_events.clone(),
            campfire_events: settings.campfire_events.clone(),
            mc30391: settings.mc30391,
            mc227337: settings.mc227337,
            prevent_excessive_velocity_move_out_of_region: settings
                .prevent_excessive_velocity_move_out_of_region,
            poi_loads: Arc::default(),
            mc245394: settings.mc245394,
            visuals: settings.visuals.clone(),
            sea_level: if self.flat() {
                -63
            } else {
                dimension.sea_level()
            },
            populate: dedicated && !self.staged_copy() && !self.flat(),
            natural_spawning: dedicated && !self.staged_copy(),
            clock: self
                .time
                .clone()
                .ok_or_else(|| invalid("missing mob clock"))?,
            sound_seed: Mutex::new(crate::random::LegacyRandomSource::new(
                getrandom::u64().map_err(io::Error::other)? as i64,
            )),
            rewards: Default::default(),
            next: AtomicI32::new(FIRST_ID),
            state: Mutex::new(State {
                charge_columns: (dimension == crate::level::BuiltinDimension::Nether)
                    .then(HashSet::new),
                ..State::default()
            }),
            store: Mutex::new(if mounted {
                None
            } else {
                Some(store::Store::open(directory)?)
            }),
        };
        if mounted {
            // Read-only donor copies returned above. A writable mount owns
            // its Java save, so resident groups that live in world data
            // rather than the native checkpoint are initialised here too.
            let ground = self
                .ground
                .get()
                .ok_or_else(|| invalid("missing Java entity store"))?;
            let mut adopted = ground.take_java_mobs();
            for mob in &mut adopted {
                mob.id = sim.allocate()?;
                mob.baby_speed = sim.baby_zombie_movement_modifier;
            }
            sim.load_raids(&self.save, &mut adopted)?;
            for mob in adopted {
                sim.state.get_mut().unwrap().insert(mob);
            }
            return self
                .mobs
                .set(sim)
                .map_err(|_| invalid("mob simulation already installed"));
        }
        let (mut mobs, shots, clouds) = sim
            .store
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .load(|| sim.allocate())?;
        sim.load_raids(&self.save, &mut mobs)?;
        sim.load_placed_crystals(directory)?;
        let store::ResidentGroups {
            object_tags,
            riders,
            falls,
            tnt,
            boats,
            frames,
            cushions,
            mut paintings,
            displays,
            stands,
            bullets,
            eyes,
            fangs,
            ominous,
        } = sim
            .store
            .get_mut()
            .unwrap()
            .as_ref()
            .unwrap()
            .take_residents();
        *sim.object_tags.get_mut().unwrap() = object_tags;
        sim.restore_fangs(fangs)?;
        sim.publish_tnt(tnt);
        sim.restore_ominous(ominous)?;
        sim.restore_bullets(bullets, &mobs)?;
        sim.restore_eyes(eyes)?;
        if frames.iter().any(|(&(pos, _), f)| {
            !sim.dimension.build_range().contains(&pos[1])
                || (f.as_ref().is_none_or(|f| f.ship)
                    && sim.dimension != crate::level::BuiltinDimension::End)
        }) {
            return Err(invalid("invalid item frame position"));
        }
        for frame in frames.values().flatten() {
            let Some(item) = &frame.item else { continue };
            crate::menu::metadata(&sim.registry, item)?;
            if let Some(id) = item.map_id()
                && let Some(maps) = &sim.maps
                && maps.get(id)?.is_some()
            {
                maps.tick_frame(id, frame.map_marker(), 0);
            }
        }
        *sim.frames.get_mut().unwrap() = frames;
        for cushion in cushions.values() {
            cushion.validate(&sim.registry, sim.dimension)?;
        }
        for (id, entity) in cushions {
            sim.cushions
                .get_mut()
                .unwrap()
                .insert(id, entity.pose.chunk(), entity);
        }
        for painting in paintings.values_mut() {
            painting.resolve(&sim)?;
        }
        for (id, entity) in paintings {
            sim.paintings
                .get_mut()
                .unwrap()
                .insert(id, entity.pose.chunk(), entity);
        }
        for (id, fields) in displays {
            let display = Display::load(id, fields, &sim.registry)?;
            sim.insert_display(display);
        }
        for stand in stands {
            stand.validate(&sim.registry)?;
            sim.stands
                .get_mut()
                .unwrap()
                .entry(stand.pose.chunk())
                .or_default()
                .push(stand);
        }
        // Only the checkpoint restores vehicles. A stale, missing or edited
        // profile leaves the vehicle and its latest cargo in the world.
        let parked_player = |uuid| {
            let player = *riders.get(&uuid)?;
            let profile = self.players.load(player).ok()??;
            (profile.builtin_dimension().ok() == Some(dimension)
                && profile.native_mount() == Some(uuid))
            .then_some(player)
        };
        let mut boat_riders = HashMap::new();
        for mut boat in boats {
            boat.resolve_display(&sim.registry)?;
            if sim
                .registry
                .id("minecraft:entity_type", boat.kind)
                .is_none()
                || boat.kind != Boat::SPAWNER_CART
                    && sim.registry.id("minecraft:item", boat.kind).is_none()
            {
                return Err(invalid("saved boat absent from active registry"));
            }
            if let Some(chest) = &boat.chest {
                for item in chest.iter().flatten() {
                    crate::drops::stack_limit(item, &sim.registry)?;
                }
            }
            if let Some(player) = parked_player(boat.uuid) {
                if let Some((_, actor)) = boat.occupant.as_deref() {
                    boat_riders.insert(actor.uuid, player);
                }
                sim.state
                    .get_mut()
                    .unwrap()
                    .parked
                    .insert(player, Parked::Boat(Arc::new(boat), None));
                continue;
            }
            sim.boats
                .get_mut()
                .unwrap()
                .entry(boat.pose.chunk())
                .or_default()
                .push(boat);
        }
        if falls
            .iter()
            .flat_map(|g| g.iter())
            .any(|fall| sim.registry.block_id(&fall.state).is_none())
        {
            return Err(invalid("unknown falling block"));
        }
        for group in falls {
            sim.publish_falls(Arc::unwrap_or_clone(group));
        }
        for cloud in clouds {
            sim.add_cloud(cloud)?;
        }
        for (shot, shooter) in shots {
            if sim
                .registry
                .id("minecraft:entity_type", shot.kind.id())
                .is_none()
                || shot
                    .last_state
                    .as_deref()
                    .is_some_and(|state| sim.registry.block_id(state).is_none())
                || shot
                    .bow
                    .as_deref()
                    .is_some_and(|bow| !crate::menu::supported_with_registry(bow, &sim.registry))
                || !shot.kind.supports(&shot.item, sim.potions.as_deref())
                || !crate::menu::supported_with_registry(&shot.item, &sim.registry)
            {
                return Err(invalid("unsupported saved projectile"));
            }
            let flights = sim
                .shots
                .get_mut()
                .unwrap()
                .entry(shot.pose.chunk())
                .or_default();
            Arc::make_mut(flights).push(thrown::Flight::new(shot, shooter));
        }
        for mut mob in mobs {
            mob.baby_speed = sim.baby_zombie_movement_modifier;
            prepare_saved_mob(&mut mob, &sim.registry, sim.dimension)?;
            if let Some(player) = boat_riders.remove(&mob.uuid) {
                let Some(Parked::Boat(boat, rider)) =
                    sim.state.get_mut().unwrap().parked.get_mut(&player)
                else {
                    return Err(invalid("missing parked passenger vehicle"));
                };
                if mob.brain.cart != Some(boat.id) || rider.is_some() {
                    return Err(invalid("invalid parked passenger"));
                }
                *rider = Some(Arc::new(mob));
                continue;
            }
            if let Some(player) = parked_player(mob.uuid) {
                sim.state
                    .get_mut()
                    .unwrap()
                    .parked
                    .insert(player, Parked::Animal(Arc::new(mob)));
                continue;
            }
            // The store spans all regions. Opening a peaceful save must not
            // erase hostiles in chunks that have not been visited.
            sim.state.get_mut().unwrap().insert(mob);
        }
        if !boat_riders.is_empty() {
            return Err(invalid("missing parked boat passenger"));
        }
        self.mobs
            .set(sim)
            .map_err(|_| invalid("mob simulation already installed"))
    }

    pub(in crate::play) fn sitting_cat(&self, pos: [i32; 3]) -> bool {
        !self.disable_chest_cat_detection && self.mobs.get().is_some_and(|sim| sim.sitting_cat(pos))
    }

    pub(in crate::play) fn removed_mob(&self, id: i32) -> Option<Mob> {
        let state = self.mobs.get()?.state.lock().unwrap();
        state.removed.iter().rev().find(|m| m.id == id).cloned()
    }

    /// Collect only groups in already delivered terrain. Foreground AI and
    /// interaction queries keep their original region-local 5x5 snapshot.
    pub(in crate::play) fn tracked_mobs(
        &self,
        center: ChunkPos,
        blocks: i32,
        sent: impl Fn(ChunkPos) -> bool,
    ) -> Vec<Arc<Vec<Mob>>> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let state = sim.state.lock().unwrap();
        let radius = (blocks + 15) / 16;
        let mut groups = Vec::new();
        if state.by_chunk.len() < (2 * radius + 1).pow(2) as usize {
            for (&p, group) in &state.by_chunk {
                if p.x.abs_diff(center.x).max(p.z.abs_diff(center.z)) <= radius as u32 && sent(p) {
                    groups.push(group.clone());
                }
            }
        } else {
            for z in center.z - radius..=center.z + radius {
                for x in center.x - radius..=center.x + radius {
                    let p = ChunkPos::new(x, z);
                    if let Some(group) = state.by_chunk.get(&p)
                        && sent(p)
                    {
                        groups.push(group.clone());
                    }
                }
            }
        }
        groups
    }

    pub(in crate::play) fn player_crammed(
        &self,
        id: i32,
        pos: [f64; 3],
        body: crate::registry::CollisionBox,
        limit: usize,
        climbable: impl Fn([i32; 3]) -> bool,
        random: &mut impl crate::random::RandomSource,
    ) -> bool {
        use crate::config::EntityCollisionMode;
        let Some(sim) = self.mobs.get() else {
            return false;
        };
        let settings = &sim.player_cramming;
        let mode = sim
            .reload
            .get(sim.collision_mode, |s| s.entity_collision_mode);
        let feet = pos.map(|coord| coord.floor() as i32);
        if !settings.damage
            || mode == EntityCollisionMode::NoCollisions
            || (!settings.ignore_climbing && climbable(feet))
        {
            return false;
        }
        let teams = sim.clock.teams();
        let players = sim.players.cramming_players(&teams);
        let Some(source) = players.iter().find(|player| player.id == id) else {
            return false;
        };
        let allows = |name: Option<&str>, rule| {
            crate::mobs::teams_allow(
                source.rule,
                rule,
                name.is_some() && name == source.team.as_deref(),
            )
        };
        let allows_uuid = |uuid| {
            teams.all().is_empty()
                || teams
                    .by_member(&crate::play::operators::format_uuid(uuid))
                    .map_or_else(
                        || allows(None, 0),
                        |team| allows(Some(&team.name), team.collision),
                    )
        };
        let mut count = cramming::Count::default();
        if settings.player_collisions {
            for player in &players {
                if player.id != id
                    && body.intersects_entity(&player.body)
                    && allows(player.team.as_deref(), player.rule)
                    && (settings.ignore_climbing
                        || !climbable(player.pos.map(|v| v.floor() as i32)))
                {
                    count.add(player.vehicle.is_some());
                }
            }
        }
        if mode == EntityCollisionMode::Vanilla {
            let [x, _, z] = feet;
            let key = ChunkPos::new(x >> 4, z >> 4);
            let no_spawner_collision = sim
                .reload
                .get(sim.spawner.spawned_entities_have_no_collision, |s| {
                    s.spawner.spawned_entities_have_no_collision
                });
            for group in sim.mob_snapshot(key) {
                if !group.first().is_some_and(|mob| {
                    self.live
                        .tick_readiness(mob.pose.chunk())
                        .is_some_and(|chunk| chunk.status == FullChunkStatus::EntityTicking)
                }) {
                    continue;
                }
                for mob in group.iter() {
                    if crate::mobs::player_pushable_mob(
                        mob,
                        no_spawner_collision,
                        settings.ignore_climbing,
                    ) && body.intersects_entity(&mob.body(mob.pose.pos))
                        && allows_uuid(mob.uuid)
                    {
                        count.add(mob.brain.cart.is_some() || mob.brain.mob_mount.is_some());
                    }
                }
            }
            let vehicles = sim.boats.lock().unwrap();
            for vehicle in grid(key).filter_map(|key| vehicles.get(&key)).flatten() {
                if body.intersects_entity(&vehicle.body()) && allows_uuid(vehicle.uuid) {
                    count.add(false);
                }
            }
        }
        count.rolls_damage(limit, random)
    }

    pub(in crate::play) fn spin_overlaps_nonliving(
        &self,
        bounds: crate::registry::CollisionBox,
        hidden: &std::collections::HashSet<[u8; 16]>,
    ) -> bool {
        // Include neighboring sections for bodies that straddle a chunk edge.
        let chunk = |v: f64| (v.floor() as i32) >> 4;
        let keys: Vec<_> = (chunk(bounds.min[0] - 2.)..=chunk(bounds.max[0] + 2.))
            .flat_map(|x| {
                (chunk(bounds.min[2] - 2.)..=chunk(bounds.max[2] + 2.))
                    .map(move |z| ChunkPos::new(x, z))
            })
            .collect();
        let overlaps = |uuid, body| !hidden.contains(&uuid) && bounds.intersects_entity(&body);
        let centered_body = |[x, y, z]: [f64; 3], half, height| crate::registry::CollisionBox {
            min: [x - half, y, z - half],
            max: [x + half, y + height, z + half],
        };
        if self
            .ground
            .get()
            .is_some_and(|ground| ground.spin_overlaps(&keys, overlaps))
        {
            return true;
        }
        let Some(sim) = self.mobs.get() else {
            return false;
        };
        // Keep the locks independent of one another and of player callbacks.
        macro_rules! overlaps_groups {
            ($field:ident, $entity:ident, $check:expr) => {{
                let groups = sim.$field.lock().unwrap();
                keys.iter()
                    .filter_map(|key| groups.get(key))
                    .flat_map(|group| group.iter())
                    .any(|$entity| $check)
            }};
        }
        let overlaps_knot = |leash: Option<crate::mobs::Leash>| {
            leash
                .and_then(crate::mobs::Leash::knot)
                .is_some_and(|knot| overlaps(knot.uuid, knot.target().body))
        };
        let center = ChunkPos::new(chunk(bounds.min[0]), chunk(bounds.min[2]));
        overlaps_groups!(
            boats,
            boat,
            overlaps(boat.uuid, boat.body()) || overlaps_knot(boat.leash)
        ) || overlaps_groups!(falls, fall, overlaps(fall.uuid, fall.body()))
            || overlaps_groups!(tnt, tnt, overlaps(tnt.uuid, tnt.body()))
            || overlaps_groups!(
                shots,
                flight,
                !flight.pending_launch && overlaps(flight.shot.uuid, flight.shot.body())
            )
            || overlaps_groups!(clouds, cloud, overlaps(cloud.uuid, cloud.body()))
            || overlaps_groups!(bullets, bullet, overlaps(bullet.uuid, bullet.body()))
            || overlaps_groups!(
                eyes,
                eye,
                overlaps(eye.uuid, centered_body(eye.pose.pos, 0.125, 0.25))
            )
            || {
                let fangs = sim.fangs.lock().unwrap();
                fangs.values().any(|fang| {
                    overlaps(
                        fang.uuid,
                        centered_body(fang.pose.pos, 0.25, f64::from(0.8f32)),
                    )
                })
            }
            || {
                let spawners = sim.ominous.lock().unwrap();
                spawners.values().any(|spawner| {
                    overlaps(spawner.uuid, centered_body(spawner.pose.pos, 0.125, 0.25))
                })
            }
            || self
                .bobbers(center)
                .iter()
                .any(|bobber| overlaps(bobber.uuid, centered_body(bobber.pose.pos, 0.125, 0.25)))
            || {
                let frames = sim.frames.lock().unwrap();
                frames
                    .values()
                    .flatten()
                    .any(|frame| overlaps(frame.uuid, frame.bounds()))
            }
            || {
                let paintings = sim.paintings.lock().unwrap();
                paintings
                    .values()
                    .any(|painting| overlaps(painting.uuid, painting.bounds()))
            }
            || {
                let cushions = sim.cushions.lock().unwrap();
                cushions
                    .values()
                    .any(|cushion| overlaps(cushion.uuid, cushion.body()))
            }
            || {
                let displays = sim.displays.lock().unwrap();
                displays
                    .values()
                    .flatten()
                    .any(|display| overlaps(display.uuid, display.body()))
            }
            || self
                .lightning_snapshot(center)
                .iter()
                .any(|(_, uuid, pose)| overlaps(*uuid, centered_body(pose.pos, 0., 0.)))
            || sim
                .mob_snapshot(center)
                .iter()
                .flat_map(|group| group.iter())
                .any(|mob| overlaps_knot(mob.leash))
            || self
                .crystals()
                .into_iter()
                .any(|crystal| overlaps(crystal.uuid, crystal.bounds()))
    }

    pub(in crate::play) fn mob_snapshot(&self, center: ChunkPos) -> Vec<Arc<Vec<Mob>>> {
        self.mobs
            .get()
            .map_or_else(Vec::new, |sim| sim.mob_snapshot(center))
    }

    pub(in crate::play) fn summon(
        &self,
        view: &View,
        name: &str,
        pos: [f64; 3],
    ) -> io::Result<i32> {
        if matches!(name, "minecraft:lightning_bolt" | "lightning_bolt") {
            return self.summon_lightning(view, pos);
        }
        self.summon_with(view, name, pos, false, None, None)
    }

    pub(in crate::play) fn summon_egg(
        &self,
        view: &View,
        name: &str,
        pos: [f64; 3],
    ) -> io::Result<i32> {
        self.summon_with(view, name, pos, true, None, None)
    }

    pub(in crate::play) fn summon_egg_stack(
        &self,
        view: &View,
        name: &str,
        pos: [f64; 3],
        item: &crate::player_data::Item,
        source: Option<crate::targeting::Hit>,
    ) -> io::Result<i32> {
        match (item.spawn_egg_name()?, source) {
            (None, None) => self.summon_egg(view, name, pos),
            (custom, source) => self.summon_with(view, name, pos, true, custom, source),
        }
    }

    fn summon_with(
        &self,
        view: &View,
        name: &str,
        pos: [f64; 3],
        egg: bool,
        custom: Option<String>,
        source: Option<crate::targeting::Hit>,
    ) -> io::Result<i32> {
        let kind = Kind::from_id(name).ok_or_else(|| invalid("unsupported mob type"))?;
        if !game::allowed(pos)
            || !self
                .dimension()
                .build_range()
                .contains(&(pos[1].floor() as i32))
        {
            return Err(invalid("summon position outside world"));
        }
        let chunk = ChunkPos::new((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
        if !visible(view.center, chunk) {
            return Err(invalid("summon position outside loaded view"));
        }
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        let mounted = self.in_place_java();
        // Resolve edge biomes before dispatch. No terrain generation on
        // the region owner and no neighbor chunk acquisition for a coat.
        let spawn_biome = if kind.wild_group()
            || matches!(
                kind,
                Kind::Wolf
                    | Kind::Frog
                    | Kind::Villager
                    | Kind::ZombieVillager
                    | Kind::ZombieNautilus
            ) {
            let sim = simulation
                .get()
                .ok_or_else(|| invalid("mob simulation unavailable"))?;
            let cell @ [x, y, z] = sim.biomes.zoomed_cell(pos.map(|v| v.floor() as i32));
            Some(
                match view
                    .chunk(ChunkPos::new(x >> 4, z >> 4))
                    .and_then(|c| c.biome(x, y, z).map(|b| b.to_string_lossy().to_string()))
                {
                    Some(name) => name,
                    None => match self.save.generator() {
                        Some(generator) => generator.generated_biome(cell)?.to_owned(),
                        None => "minecraft:plains".to_owned(),
                    },
                },
            )
        } else {
            None
        };
        let wool_color = if kind == Kind::Sheep {
            simulation
                .get()
                .ok_or_else(|| invalid("mob simulation unavailable"))?
                .summoned_color(view, pos, self.save.generator())?
        } else {
            0
        };
        self.call(view.center, move |chunks| {
            let sim = simulation
                .get()
                .ok_or_else(|| invalid("mob simulation unavailable"))?;
            if !sim.allowed(kind) {
                return Err(invalid("hostile mob unavailable on peaceful difficulty"));
            }
            if !chunks
                .get(&chunk)
                .is_some_and(|c| c.editable && (!egg || !c.copied || mounted))
                || ground
                    .get()
                    .is_some_and(|ground| !ground.writable_entities(chunk))
            {
                return Err(invalid("summon position is not loaded"));
            }
            if let Some(hit) = source {
                let [x, y, z] = hit.pos;
                let current = chunks[&chunk].chunk.read().unwrap();
                if current
                    .block(x, y, z)
                    .and_then(|b| sim.registry.block_id(b))
                    != Some(hit.state)
                {
                    return Err(invalid("spawn egg liquid source changed"));
                }
            }
            let mut mob = if kind.cube_size().is_some() {
                let mut slime = sim.summon_cube(kind, pos, egg)?;
                if custom.is_some() {
                    slime.apply_custom_name(custom);
                }
                let reason = if egg {
                    SlimeSpawnReason::SpawnerEgg
                } else {
                    SlimeSpawnReason::Command
                };
                if !sim.approve_slime(&slime, reason, || {
                    chunks[&chunk].chunk.read().unwrap().clone()
                }) {
                    // EntityType.spawn returns null for a vetoed egg. Canvas
                    // SummonCommand ignores the result of its add attempt.
                    return if egg {
                        Err(invalid("slime spawn cancelled"))
                    } else {
                        Ok(slime.id)
                    };
                }
                slime
            } else {
                let mut mob = sim.prepare_summon(kind, pos, spawn_biome, wool_color, custom)?;
                if egg {
                    sim.egg_spawn(&mut mob)?;
                    if !sim.approve_creature(&mob, events::CreatureSpawnReason::SpawnerEgg, || {
                        chunks[&chunk].chunk.read().unwrap().clone()
                    }) {
                        return Err(invalid("spawn egg cancelled"));
                    }
                }
                mob
            };
            if egg {
                mob.spawn_origin = Some(crate::mobs::SpawnOrigin::SpawnerEgg);
                sim.play_ambient(&mut mob);
            }
            let id = mob.id;
            farming::precipitation::with_level_random(|random| {
                sim.insert_spawn(mob, || chunks[&chunk].chunk.read().unwrap().clone(), random)
            })?;
            Ok(id)
        })?
    }
}

#[test]
fn both_mob_melee_paths_require_the_target_block_inside_the_live_border() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let center = crate::play::CENTER;
    let (view, _) = world.watch(center)?;
    world
        .live
        .control(center)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    let residents = world.mobs.clone();
    let pos = [43.75, 71., 40.5];
    let entity = world.call(center, move |_| -> io::Result<i32> {
        let sim = residents.get().unwrap();
        let mob = sim.spawn(Kind::Cow, pos, true)?;
        let id = mob.id;
        sim.state.lock().unwrap().insert(mob);
        Ok(id)
    })??;
    let sim = world.mobs.get().unwrap();
    let resize = |size| {
        world.border.edit(sim.clock.game_time(), |state| {
            state.center_x = 40.5;
            state.center_z = 40.5;
            state.size = size;
            state.lerp_target = size;
            state.lerp_time = 0;
        });
    };
    let hit = Hit {
        entity,
        player: 1,
        uuid: [7; 16],
        eye: [41.5, 72., 40.5],
        reach: 3.,
        damage: 1.,
        knockback: [0.; 2],
        sweep: None,
        critical: false,
        cooled: 1.,
        disable_shield: false,
    };

    // The target's block X equals the exclusive upper edge.
    resize(5.);
    assert!(world.hit_mob(&view, hit.clone())?.is_none());
    assert!(
        world
            .hit_mob_with_weapon(&view, hit.clone(), "minecraft:spear", 0, 0)?
            .is_none()
    );

    // The target's block is inside after the resize, even though its center is outside.
    resize(6.);
    assert!(world.hit_mob(&view, hit.clone())?.is_some());
    assert!(
        world
            .hit_mob_with_weapon(&view, hit, "minecraft:spear", 0, 0)?
            .is_some()
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn health_region_entities_include_simulated_mobs_and_ground() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let center = ChunkPos::new(0, 0);
    let (_view, _) = world.watch(center)?;
    let live = world.live.clone();
    let residents = world.mobs.clone();
    let items = world.ground.clone();
    world.call(center, move |chunks| -> io::Result<()> {
        let owner = live.owner(center).unwrap();
        let count = || {
            live.spark_snapshot()
                .unwrap()
                .world
                .regions
                .into_iter()
                .find(|r| r.id == owner)
                .unwrap()
                .tracked_entities
        };
        let before = count();
        let sim = residents.get().unwrap();
        let pos = [4., 70., 4.];
        let mob = sim.spawn(Kind::Cow, pos, true)?;
        let mut dead = sim.spawn(Kind::Cow, pos, true)?;
        dead.health = 0.;
        sim.state.lock().unwrap().insert(mob);
        sim.state.lock().unwrap().insert(dead);
        let ground = items.get().unwrap();
        ground.publish_trade_orbs(ground.trade_orbs(chunks, pos, &[1, 2], [1; 16], [2; 16])?);
        assert_eq!(count(), before + 3);
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn nonpersistent_mobs_stay_live_but_skip_both_world_saves() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let sim = world.mobs.get().unwrap();
    let pos = [4., 70., 4.];
    let mut temporary = sim.spawn(Kind::Cow, pos, true)?;
    temporary.save_entity = false;
    let moved = Mob::load(sim.allocate()?, &temporary.save())?;
    assert!(!moved.save_entity && moved.persistent);
    let saved = sim.spawn(Kind::Cow, pos, false)?;
    let expected = saved.uuid;
    let chunk = moved.pose.chunk();
    {
        let mut state = sim.state.lock().unwrap();
        state.insert(moved);
        state.insert(saved);
        let mut mount = sim.spawn(Kind::Pig, pos, true)?;
        mount.save_entity = false;
        state
            .parked
            .insert([7; 16], Parked::Animal(Arc::new(mount)));
    }
    let (_, groups) = sim.capture_java_mobs(|| ());
    assert_eq!(
        groups
            .iter()
            .flat_map(|g| g.iter().map(|m| m.uuid))
            .collect::<Vec<_>>(),
        [expected]
    );
    sim.checkpoint(&world.save, PearlSave::All, || ())?;
    let (restored, ..) = store::Store::open(dir.path())?.load(|| sim.allocate())?;
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].uuid, expected);
    assert!(restored[0].save_entity && !restored[0].persistent);
    let state = sim.state.lock().unwrap();
    assert!(
        state.by_chunk[&chunk]
            .iter()
            .any(|m| !m.save_entity && m.health > 0.)
    );
    assert_eq!(state.parked.len(), 1);
    drop(state);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn resident_ground_jump_event_veto_clears_goal_and_powder_snow_requests() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let observed = calls.clone();
    let settings = PlaySettings {
        entity_jump_events: Some(Arc::new(move |actor, uuid| {
            observed.lock().unwrap().push((actor, uuid));
            actor.id == 2
        })),
        ..Default::default()
    };
    let (world, executor, _roster) = live_loot_tests::world(root.path(), &[], settings)?;
    let sim = world.mobs.get().unwrap();
    let stone = sim.registry.default_block_state("minecraft:stone").unwrap();
    let air = sim.registry.default_block_state("minecraft:air").unwrap();
    let block = |_, y, _| Some(if y < 64 { stone } else { air });
    let pose = EntityPose {
        pos: [8.5, 64., 8.5],
        grounded: true,
        ..Default::default()
    };
    let mut vetoed = Mob::new(1, Kind::Rabbit, pose, false)?;
    // A downward collision with the floor keeps the rabbit grounded for the next request.
    vetoed.pose.motion[1] = -0.08;
    vetoed.brain.jump_delay = 1;
    sim.travel_resident(&mut vetoed, None, None, &block, [0.; 2], true, &[])?;
    assert_eq!(vetoed.pose.pos[1], 64.);
    assert!(vetoed.pose.grounded);
    assert_eq!(vetoed.brain.jump_delay, 0);
    assert_eq!(vetoed.rabbit.jumps, 0);

    vetoed.brain.in_powder_snow = true;
    sim.travel_resident(&mut vetoed, None, None, &block, [0.; 2], false, &[])?;
    assert_eq!(vetoed.pose.pos[1], 64.);
    assert_eq!(vetoed.brain.jump_delay, 0);
    assert_eq!(vetoed.rabbit.jumps, 0);
    assert!(!vetoed.no_ai);

    let mut allowed = Mob::new(2, Kind::Rabbit, pose, false)?;
    sim.travel_resident(&mut allowed, None, None, &block, [0.; 2], true, &[])?;
    assert!(allowed.pose.pos[1] > 64.);
    assert_eq!(allowed.brain.jump_delay, 10);
    assert_eq!(allowed.rabbit.jumps, 1);
    sim.travel_resident(&mut allowed, None, None, &block, [0.; 2], true, &[])?;
    assert_eq!(allowed.rabbit.jumps, 1);

    let water = sim.registry.default_block_state("minecraft:water").unwrap();
    let pool = |_, y, _| Some(if y < 64 { stone } else { water });
    let mut swimming = Mob::new(3, Kind::Rabbit, pose, false)?;
    sim.travel_resident(&mut swimming, None, None, &pool, [0.; 2], true, &[])?;
    assert_eq!(swimming.rabbit.jumps, 0);
    assert!(swimming.pose.pos[1] > 64.);

    let observed: Vec<_> = calls
        .lock()
        .unwrap()
        .iter()
        .map(|(actor, uuid)| {
            assert_eq!(actor.world, sim.dimension);
            (actor.id, *uuid)
        })
        .collect();
    assert_eq!(
        observed,
        [(1, vetoed.uuid), (1, vetoed.uuid), (2, allowed.uuid)]
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn wolf_armor_damage_event_edits_processed_wear_on_the_owner() -> io::Result<()> {
    use crate::player_data::Item;

    let root = tempfile::tempdir()?;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let observed = calls.clone();
    let settings = PlaySettings {
        entity_damage_item_events: Some(Arc::new(move |actor, uuid, item, damage| {
            assert!(TickWorld::is_worker());
            assert_eq!(item.id, "minecraft:wolf_armor");
            let mut seen = observed.lock().unwrap();
            seen.push((actor, uuid, item.damage(), damage));
            [None, Some(1), Some(-4), Some(5)][seen.len() - 1]
        })),
        ..Default::default()
    };
    let (world, executor, _roster) = live_loot_tests::world(root.path(), &[], settings)?;
    let key = crate::play::CENTER;
    let (_view, _) = world.watch(key)?;
    let mobs = world.mobs.clone();
    world.call(key, move |_| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let mut wolf = sim.spawn(Kind::Wolf, [40.5, 65., 40.5], true)?;
        let mut armor = Item::new("wolf_armor", 1)?;
        armor.set_damage(62)?;
        wolf.wolf.armor = Some(armor.clone());
        let broken = wolf.wolf.broken_sequence;
        let health = wolf.health;
        for (hit, expected) in [(2.5, Some(62)), (2.5, Some(63)), (0.5, Some(59)), (0.5, None)] {
            wolf.damage_cooldown = 0;
            assert!(wolf.command_damage(&sim.registry, hit, "minecraft:mob_attack", None, None));
            assert_eq!(wolf.wolf.armor.as_ref().map(Item::damage), expected);
            assert_eq!(wolf.health, health);
            assert_eq!(
                wolf.wolf.broken_sequence,
                broken.wrapping_add(u32::from(expected.is_none()))
            );
        }
        armor.set_unbreakable();
        wolf.wolf.armor = Some(armor.clone());
        wolf.damage_cooldown = 0;
        assert!(wolf.command_damage(&sim.registry, 4., "minecraft:mob_attack", None, None));
        assert_eq!(wolf.wolf.armor.as_ref(), Some(&armor));
        let actor = events::GameplayActor {
            world: sim.dimension,
            id: wolf.id,
        };
        assert_eq!(
            *calls.lock().unwrap(),
            [
                (actor, wolf.uuid, 62, 3),
                (actor, wolf.uuid, 62, 3),
                (actor, wolf.uuid, 63, 1),
                (actor, wolf.uuid, 59, 1),
            ],
        );
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn entity_move_veto_and_redirect_apply_before_resident_publication() -> io::Result<()> {
    use crate::play::PlayerLocation;

    let root = tempfile::tempdir()?;
    let center = crate::play::CENTER;
    world::Save::open(root.path())?.write(&crate::storage::flat_chunk(center))?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    let observed = Arc::new(Mutex::new(Vec::new()));
    let events = observed.clone();
    let edited = PlayerLocation {
        pos: [42.5, 73., 41.5],
        rotation: [110., -20.],
    };
    let settings = PlaySettings {
        mob_move_events: Some(Arc::new(move |actor, from, to| {
            events.lock().unwrap().push((actor.id, from, to));
            match from.pos[0] as i32 {
                40 => None,
                42 => Some(edited),
                44 => Some(PlayerLocation {
                    pos: [800_000., 73., 41.5],
                    ..edited
                }),
                _ => panic!("unchanged pose fired a movement event"),
            }
        })),
        ..Default::default()
    };
    let roster = Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let (_view, _) = world.watch(center)?;
    world
        .live
        .control(center)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    let ids = world.call(center, move |chunks| -> io::Result<_> {
        let sim = mobs.get().unwrap();
        let mut ids = Vec::new();
        for x in [40, 42, 44, 46] {
            let mut cow = sim.spawn(Kind::Cow, [f64::from(x) + 0.5, 71.25, 40.5], true)?;
            cow.brain.unaware = true;
            cow.no_gravity = true;
            cow.pose.rotation = [30., 5.];
            if x != 46 {
                cow.pose.motion[1] = -0.5;
            }
            ids.push(cow.id);
            sim.state.lock().unwrap().insert(cow);
        }
        sim.tick_residents(
            chunks,
            &live,
            ground.get().unwrap(),
            None,
            &mut leads::Knots::default(),
        )?;
        let state = sim.state.lock().unwrap();
        for (&id, x) in ids.iter().zip([40, 42, 44, 46]) {
            let cow = state.by_chunk[&center].iter().find(|mob| mob.id == id).unwrap();
            if x == 42 {
                assert_eq!(cow.pose.pos, edited.pos);
                assert_eq!(cow.pose.rotation, edited.rotation);
            } else {
                assert_eq!(cow.pose.pos, [f64::from(x) + 0.5, 71.25, 40.5]);
                assert_eq!(cow.pose.rotation, [30., 5.]);
            }
        }
        Ok(ids)
    })??;
    let events = observed.lock().unwrap();
    assert_eq!(events.len(), 3);
    for (id, from, to) in events.iter() {
        assert!(ids[..3].contains(id));
        assert!(to.pos[1] < from.pos[1]);
        assert_eq!(from.rotation, [30., 5.]);
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mob_landing_preserves_identity_damage_and_listener_block_edits() -> io::Result<()> {
    use crate::play::{EntityChangeSource, PlateEntity};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    let roster = Roster::default();
    let events = Arc::new(Mutex::new(Vec::new()));
    let physical = events.clone();
    let change = events.clone();
    let edited = Arc::new(OnceLock::<super::Published>::new());
    let edit = edited.clone();
    let settings = PlaySettings {
        plate_events: Some(Arc::new(move |event| {
            let PlateEntity::Mob(id, mob) = event.entity else {
                panic!("expected the landing cow");
            };
            assert_eq!(mob.kind, "minecraft:cow");
            assert!(mob.health < 10.);
            physical.lock().unwrap().push((event.pos, id, false));
            event.pos[0] != 40
        })),
        entity_change_block_events: Some(Arc::new(move |event| {
            let EntityChangeSource::Mob(id, mob) = event.source else {
                panic!("expected the landing cow");
            };
            assert_eq!(mob.kind, "minecraft:cow");
            assert!(mob.health < 10.);
            assert!(!event.default_cancelled);
            assert_eq!(*event.new.name(), "minecraft:dirt");
            change.lock().unwrap().push((event.pos, id, true));
            let [x, y, z] = event.pos;
            if x == 44 {
                // Publish a listener's replacement to the same chunk holder.
                let mut current = edit.get().unwrap().write().unwrap();
                let mut next = (**current).clone();
                next.set_block(x, y, z, event.old.with_property("moisture", "6"))
                    .unwrap();
                *current = Arc::new(next);
            }
            x != 42
        })),
        ..Default::default()
    };
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let center = crate::play::CENTER;
    let (view, _) = world.watch(center)?;
    world
        .live
        .control(center)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(center, |_| ())?;
    let soil = BlockState::new("minecraft:farmland").with_property("moisture", "7");
    for x in [40, 42, 44, 46] {
        assert!(world.set_block(&view, [x, 70, 40], soil.clone())?);
    }
    let sim = world.mobs.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    let ids = world.call(center, move |chunks| -> io::Result<Vec<_>> {
        assert!(edited.set(chunks[&center].chunk.clone()).is_ok());
        let sim = sim.get().unwrap();
        let mut ids = Vec::new();
        for x in [40, 42, 44, 46] {
            let mut cow = sim.spawn(Kind::Cow, [f64::from(x) + 0.5, 71.25, 40.5], true)?;
            cow.fall_distance = 6.;
            cow.pose.motion[1] = -0.5;
            ids.push(cow.id);
            sim.state.lock().unwrap().insert(cow);
        }
        sim.tick_residents(
            chunks,
            &live,
            ground.get().unwrap(),
            None,
            &mut leads::Knots::default(),
        )?;
        let state = sim.state.lock().unwrap();
        assert!(state.by_chunk[&center].iter().all(|cow| cow.health < 10.));
        Ok(ids)
    })??;
    let actual = events.lock().unwrap();
    for (x, id) in [40, 42, 44, 46].into_iter().zip(ids) {
        let pos = [x, 70, 40];
        let stages: Vec<_> = actual
            .iter()
            .filter_map(|&(at, actor, stage)| (at == pos && actor == id).then_some(stage))
            .collect();
        assert_eq!(
            stages,
            if x == 40 {
                vec![false]
            } else {
                vec![false, true]
            }
        );
        let expected = match x {
            44 => soil.clone().with_property("moisture", "6"),
            46 => BlockState::new("minecraft:dirt"),
            _ => soil.clone(),
        };
        assert_eq!(view.block(pos), Some(expected));
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn resident_travel_uses_current_border_for_short_and_segmented_moves() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let (world, executor, _) = live_loot_tests::world(root.path(), &[], Default::default())?;
    let sim = world.mobs.get().unwrap();
    let tick = sim.clock.game_time();
    sim.border.edit(tick - 100_000, |border| {
        border.size = 40.4;
        border.lerp_target = 20.4;
        border.lerp_time = 200_000;
    });
    // At the midpoint the east edge is 15.2, rounded outward to 16.
    let air = sim.registry.default_block_state("minecraft:air").unwrap();
    let block = |_, _, _| Some(air);
    for (x, dx, expected_edge) in [(14., 5., true), (-10., 40., true), (17., -4., false)] {
        let pose = EntityPose {
            pos: [x, 64., 0.],
            motion: [dx, 0., 0.],
            ..Default::default()
        };
        let mut mob = Mob::new(1, Kind::Cow, pose, false)?;
        sim.travel_resident(&mut mob, None, None, &block, [0.; 2], false, &[])?;
        if expected_edge {
            assert!((mob.body(mob.pose.pos).max[0] - 16.).abs() < 1e-8);
            assert_eq!(mob.pose.motion[0], 0.);
        } else {
            assert_eq!(mob.pose.pos[0], 13.);
        }
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn disabled_mob_drops_recover_owned_inventory_and_allow_death_veto() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    use crate::player_data::Item;
    let root = tempfile::tempdir()?;
    let calls = Arc::new(Mutex::new(Vec::new()));
    let observed = calls.clone();
    let settings = PlaySettings {
        mob_death_events: Some(Arc::new(move |event| {
            observed.lock().unwrap().push((
                event.entity,
                event
                    .drops
                    .iter()
                    .map(|item| item.id.clone())
                    .collect::<Vec<_>>(),
                event.experience,
            ));
            (event.entity == 1).then_some(events::MobDeathDecision::Revive(2.))
        })),
        ..Default::default()
    };
    let (world, executor, _) = live_loot_tests::world(root.path(), &[], settings)?;
    let key = crate::play::CENTER;
    let (_view, _) = world.watch(key)?;
    world.time.as_ref().unwrap().edit_rules(
        &world,
        -1,
        vec![(Rule::MobDrops, Value::Bool(false))],
        false,
    )?;
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(key, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let ground = ground.get().unwrap();
        let pose = EntityPose {
            pos: [40.5, 64., 40.5],
            ..Default::default()
        };
        let mut allay = Mob::new(1, Kind::Allay, pose, false)?;
        allay.health = 0.;
        allay.allay.held = Some(Box::new(Item::new("minecraft:amethyst_shard", 1)?));
        allay.allay.cargo = Some(Box::new(Item::new("minecraft:apple", 2)?));
        sim.loot(chunks, ground, [&mut allay])?;
        assert_eq!(allay.health, 2.);
        assert_eq!(allay.allay.cargo.as_ref().unwrap().count, 2);
        assert!(ground.village_items(chunks).is_empty());

        let mut donkey = Mob::new(2, Kind::Donkey, pose, false)?;
        donkey.health = 0.;
        donkey.horse.chested = true;
        let mut vanished = Item::new("minecraft:diamond_sword", 1)?;
        vanished.set_enchantment("vanishing_curse", 1, &sim.registry)?;
        donkey.horse.slots = vec![Some(Item::new("minecraft:diamond", 3)?), Some(vanished)];
        donkey.saddle = Some(Item::new("minecraft:saddle", 1)?);
        sim.loot(chunks, ground, [&mut donkey])?;
        let published = ground.village_items(chunks);
        assert_eq!(published[&key].len(), 2);
        assert_eq!(
            *calls.lock().unwrap(),
            [
                (
                    1,
                    vec!["minecraft:amethyst_shard".into(), "minecraft:apple".into()],
                    0
                ),
                (
                    2,
                    vec!["minecraft:diamond".into(), "minecraft:chest".into()],
                    0
                ),
            ],
        );
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
