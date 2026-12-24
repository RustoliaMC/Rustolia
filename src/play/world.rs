//! An active view holds a level-31 ticket. Each visible chunk's authoritative
//! state and subscriptions move together when regions merge or split.
use super::*;
use crate::auxiliary::EntityPose;
use crate::chunk::{BlockState, ChunkData, StorageGrid};
use crate::config::GuardSeverity;
use crate::data::DataKey;
use crate::datapack::{DataPackLoad, DataPackOverlay};
use crate::nbt::Tag;
use crate::scheduler::profiler::TickPhase;
use crate::scheduler::{GuardError, GuardOutcome, Scheduler, TickGuard, TickWorld};
use crate::ticket::{ENTITY_TICKING_LEVEL, FullChunkStatus};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{
    LockResult, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError,
    TryLockResult, Weak, mpsc,
};
use std::time::{Duration, Instant};
pub(super) mod anchor;
mod async_save;
mod barrels;
mod block_data;
mod bookshelf;
pub(super) mod border;
mod operator;
pub(super) use operator::OperatorUpdate;
mod pot;
mod wooden_shelf;
pub(super) use bookshelf::ShelfAction;
mod bed_pair;
pub(super) use barrels::BarrelViewer;
mod beacons;
mod brewing;
mod circuit;
pub(in crate::play) use circuit::PistonSweep;
pub(super) use circuit::SwitchUse;
mod archaeology;
mod campfire;
pub(in crate::play) use campfire::CampfireUse;
mod composter;
mod cooking;
mod copied_storage;
mod dirty;
pub(in crate::play) mod distances;
pub(super) mod farming;
pub(in crate::play) mod flower_pot;
pub(in crate::play) mod gateway;
pub(super) mod hanging;
mod hive;
mod hoppers;
mod interact_block;
mod jukebox;
pub(super) use farming::{FarmResult, Ignition};
mod double_chest;
mod dragon;
pub(in crate::play) use dragon::{Dragon, DragonTicket};
mod evaporation;
mod feedback;
mod fill;
mod reload;
pub(in crate::play) use fill::FillError;
mod forced;
pub(in crate::play) use forced::{Force, MAX_AREA as FORCELOAD_MAX_AREA};
mod pearl_tickets;
pub(super) use pearl_tickets::PearlTickets;
mod end_spawn;
mod point_light;
mod portal_access;
pub(super) use double_chest::DoubleChest;
pub(super) use portal_access::PortalSnapshot;
pub(super) mod lectern;
mod level_ticks;
mod liquid;
mod locate;
pub(in crate::play) use mobs::BulletHit;
pub(in crate::play) use mobs::CommandMetadata;
pub(in crate::play) use mobs::pick;
pub(in crate::play) use mobs::portal::DriverLanding;
pub(in crate::play) use mobs::{ArmorStand, Display, StandAction, StandReply};
pub(in crate::play) use mobs::{Boat, Falling, Frame, FrameAction, FrameResult, Gust, Parked};
pub(in crate::play) use mobs::{Cushion, CushionPlacement};
pub(in crate::play) use mobs::{KnotAction, LeadUse};
mod mobs;
pub(in crate::play) use mobs::ArrowReply;
pub(crate) use mobs::can_summon;
pub use mobs::{ArrowSource, FireballHit};
pub(super) use mobs::{CloudPulse, CloudSnapshot};
pub(super) mod spawner_egg;
pub(super) use mobs::{AnimalAction, AnimalUse, Hit, HitOutcome, PetReply, Sweep};
mod openers;
use dirty::Dirty;
pub(super) use openers::{LidViewer, OpenLid};
pub(super) mod ground;
pub use ground::migrate_ground;
mod persistent_data;
mod save;
mod shulker;
mod signs;
mod simulation;
mod tiles;
pub(super) use signs::{SignAction, SignEditor};
mod plugin_chunks;
mod plugin_world_queries;
mod plugin_settings;
mod sleep;
pub(in crate::play) mod streaming;
pub(in crate::play) use streaming::TrackingView;
mod stations;
mod treasure;
mod watchers;
use save::Save;
pub use save::import_player;
#[cfg(test)]
pub(super) mod tests;

pub(super) const VIEW_RADIUS: u8 = 2;

pub(super) fn grid(center: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    let r = i32::from(VIEW_RADIUS);
    (-r..=r).flat_map(move |dz| (-r..=r).map(move |dx| ChunkPos::new(center.x + dx, center.z + dz)))
}

pub(super) fn visible(center: ChunkPos, pos: ChunkPos) -> bool {
    center.x.abs_diff(pos.x).max(center.z.abs_diff(pos.z)) <= u32::from(VIEW_RADIUS)
}

#[derive(Clone)]
pub(super) struct Change {
    pub revision: u64,
    pub pos: [i32; 3],
    pub state: BlockState,
    pub fizz: bool,
    pub relight: bool,
    pub sign: Option<Arc<crate::chunk::Sign>>,
    pub banner: Option<Arc<crate::chunk::Banner>>,
    pub entity_tag: Option<Arc<(&'static str, crate::nbt::Tag)>>,
}

// One entry per distinct view center, with independent bounded queues for
// each connection. Never hold this lock while loading chunks or doing I/O.
#[derive(Default)]
struct Subscribers(Mutex<Vec<Weak<Watch>>>, Option<Box<streaming::TileChanges>>);

struct Watch {
    updates: mpsc::SyncSender<watchers::Message>,
    overflow: AtomicBool,
}

// A view may clone a published chunk while a world worker builds its successor.
// Hold the per-chunk lock only for the pointer swap or clone.
struct Snapshot {
    terrain: Mutex<Weak<Mutex<level_ticks::TerrainCache>>>,
    data: RwLock<Arc<ChunkData>>,
    // Block entity and saved tick edits can leave block_revision unchanged.
    revision: AtomicU64,
    generated: bool,
    // An accepted entity-ticking ticket keeps its FULL neighborhood
    // resident even if its previous send tile has just been retired.
    simulating: AtomicBool,
    biome_revision: std::sync::atomic::AtomicU64,
    // Only optical changes can affect light in another chunk. Inventory,
    // scheduled tick and other data-only writes leave the fringe alone.
    light: std::sync::atomic::AtomicU64,
    light_data: Mutex<Option<point_light::PublishedLight>>,
}

impl Snapshot {
    fn new(data: Arc<ChunkData>, generated: bool) -> Self {
        Self {
            terrain: Mutex::default(),
            data: RwLock::new(data),
            revision: AtomicU64::new(0),
            generated,
            simulating: AtomicBool::new(false),
            biome_revision: Default::default(),
            light: Default::default(),
            light_data: Default::default(),
        }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn read(&self) -> LockResult<RwLockReadGuard<'_, Arc<ChunkData>>> {
        self.data.read()
    }

    fn try_read(&self) -> TryLockResult<RwLockReadGuard<'_, Arc<ChunkData>>> {
        self.data.try_read()
    }

    fn write(&self) -> LockResult<SnapshotWrite<'_>> {
        self.data
            .write()
            .map(|data| self.write_guard(data))
            .map_err(|error| PoisonError::new(self.write_guard(error.into_inner())))
    }

    fn try_write(&self) -> TryLockResult<SnapshotWrite<'_>> {
        match self.data.try_write() {
            Ok(data) => Ok(self.write_guard(data)),
            Err(TryLockError::Poisoned(error)) => Err(TryLockError::Poisoned(PoisonError::new(
                self.write_guard(error.into_inner()),
            ))),
            Err(TryLockError::WouldBlock) => Err(TryLockError::WouldBlock),
        }
    }

    fn write_guard<'a>(&'a self, data: RwLockWriteGuard<'a, Arc<ChunkData>>) -> SnapshotWrite<'a> {
        SnapshotWrite {
            data,
            terrain: &self.terrain,
            revision: &self.revision,
            changed: false,
        }
    }
}

struct SnapshotWrite<'a> {
    terrain: &'a Mutex<Weak<Mutex<level_ticks::TerrainCache>>>,
    data: RwLockWriteGuard<'a, Arc<ChunkData>>,
    revision: &'a AtomicU64,
    changed: bool,
}

impl std::ops::Deref for SnapshotWrite<'_> {
    type Target = Arc<ChunkData>;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl std::ops::DerefMut for SnapshotWrite<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // Release cached snapshots before Arc::make_mut checks uniqueness.
        if !self.changed {
            if let Some(cache) = self.terrain.lock().unwrap().upgrade() {
                cache.lock().unwrap().invalidate(self.data.pos());
            }
            self.changed = true;
        }
        &mut self.data
    }
}

impl Drop for SnapshotWrite<'_> {
    fn drop(&mut self) {
        if self.changed {
            self.revision.fetch_add(1, Ordering::Release);
        }
    }
}

type Published = Arc<Snapshot>;
type Index = Arc<Mutex<HashMap<ChunkPos, Weak<Snapshot>>>>;

fn loaded_column(live: &TickWorld, index: &Index, pos: ChunkPos) -> bool {
    live.chunk_state(pos)
        .is_some_and(|state| !state.unloading && state.status != FullChunkStatus::Inaccessible)
        && index
            .lock()
            .unwrap()
            .get(&pos)
            .is_some_and(|chunk| chunk.strong_count() > 0)
}

fn shrink_sparse<T>(map: &mut HashMap<ChunkPos, T>) {
    if map.capacity() > 4096 && map.len() * 4 < map.capacity() {
        map.shrink_to(map.len() * 2);
    }
}

#[derive(Default)]
pub(super) struct LiveAntiXray {
    enabled: AtomicBool,
    controller: RwLock<Option<Arc<ChunkPacketBlockControllerAntiXray>>>,
}

impl LiveAntiXray {
    fn get(&self) -> Option<Arc<ChunkPacketBlockControllerAntiXray>> {
        if !self.enabled.load(Ordering::Acquire) {
            return None;
        }
        self.controller.read().unwrap().clone()
    }

    pub(super) fn replace(&self, controller: Option<Arc<ChunkPacketBlockControllerAntiXray>>) {
        let enabled = controller.is_some();
        let mut active = self.controller.write().unwrap();
        *active = controller;
        self.enabled.store(enabled, Ordering::Release);
    }
}

use super::game::command::functions::Library;

pub(crate) struct ActivePackTable<T>(Arc<dyn Fn() -> Option<Arc<T>> + Send + Sync>);

impl<T> Clone for ActivePackTable<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> std::fmt::Debug for ActivePackTable<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ActivePackTable")
    }
}

impl<T> ActivePackTable<T> {
    pub(crate) fn get(&self) -> Option<Arc<T>> {
        (self.0)()
    }
}

#[derive(Clone, Default)]
pub(super) struct RecipeTables {
    pub crafting: Option<Arc<crate::crafting::RecipeBook>>,
    pub cooking: Option<Arc<crate::furnace::Furnaces>>,
    pub smithing: Option<Arc<crate::smithing::Smithing>>,
    pub stonecutting: Option<Arc<crate::stonecutter::Stonecutters>>,
    pub brewing: Option<Arc<crate::brewing::Brewing>>,
    pub registry: Option<Arc<RegistrySnapshot>>,
}

#[derive(Default)]
struct PackTables {
    recipes: Arc<RecipeTables>,
    campfire: Arc<crate::furnace::CampfireRecipes>,
    trading: Option<Arc<crate::trading::Trading>>,
    loot: Option<Arc<crate::loot::LootTables>>,
    advancements: Option<Arc<crate::advancements::Advancements>>,
}

impl PackTables {
    fn build(
        base: &Self,
        overlay: &DataPackOverlay,
        registry: &Arc<RegistrySnapshot>,
        custom: bool,
    ) -> io::Result<Self> {
        let (recipes, campfire) = Self::build_recipes(&base.recipes, overlay, registry, custom, None, None);
        let loot = Arc::new(
            base.loot
                .as_deref()
                .unwrap_or(&crate::loot::LootTables::default())
                .with_datapack_cooking(overlay, registry, recipes.cooking.clone()),
        );
        let trading = Some(Arc::new(crate::trading::Trading::with_datapacks(
            overlay,
            registry,
            loot.clone(),
        )?));
        let advancements = if custom {
            Some(Arc::new(
                base.advancements
                    .as_deref()
                    .unwrap_or(&crate::advancements::Advancements::default())
                    .with_datapacks(overlay, registry),
            ))
        } else {
            base.advancements.clone()
        };
        Ok(Self {
            recipes: Arc::new(recipes),
            campfire,
            trading,
            loot: Some(loot),
            advancements,
        })
    }

    fn build_recipes(
        original: &RecipeTables,
        overlay: &DataPackOverlay,
        registry: &Arc<RegistrySnapshot>,
        custom: bool,
        definitions: Option<&RecipeDefinitions>,
        predicate: Option<&crate::crafting::RecipePredicate>,
    ) -> (RecipeTables, Arc<crate::furnace::CampfireRecipes>) {
        if custom || definitions.is_some() {
            let mut active = match definitions {
                Some(definitions) => crate::crafting::ActiveRecipes::with_definitions(
                    overlay, registry, definitions.iter().map(|(id, recipe)| (id, recipe)), predicate,
                ),
                None => crate::crafting::ActiveRecipes::build(overlay, registry),
            };
            let providers = crate::furnace::FuelProviders::load(overlay);
            let stonecutting = original.stonecutting.as_ref()
                .map(|base| Arc::new(base.with_recipes(&active, registry)));
            let campfire = active.cooking.campfire_table();
            let cooking = original.cooking.as_ref().map(|base| {
                active.cooking.copy_fuels(base, providers.clone());
                Arc::new(active.cooking)
            });
            let recipes = RecipeTables {
                crafting: Some(Arc::new(active.book)),
                cooking,
                brewing: original.brewing.as_ref()
                    .map(|table| Arc::new(table.with_rules(active.brewing, providers, overlay, registry.clone()))),
                smithing: original.smithing.as_ref()
                    .map(|table| Arc::new(table.with_rules(active.smithing))),
                stonecutting,
                registry: Some(registry.clone()),
            };
            (recipes, campfire)
        } else {
            let campfire = Arc::new(crate::furnace::Furnaces::campfire_recipes(overlay, registry));
            let cooking = original.cooking.as_ref()
                .map(|table| Arc::new(table.with_campfire(campfire.clone())));
            let recipes = RecipeTables {
                crafting: original.crafting.clone(),
                cooking,
                brewing: original.brewing.as_ref().map(|table| {
                    let rules = crate::brewing::BrewingRule::load(overlay, registry);
                    Arc::new(table.with_rules(rules, Default::default(), overlay, registry.clone()))
                }),
                smithing: original.smithing.clone(),
                stonecutting: original.stonecutting.clone(),
                registry: Some(registry.clone()),
            };
            (recipes, campfire)
        }
    }
}

type RecipeDefinitions = Vec<(crate::data_core::Identifier, serde_json::Value)>;
static RECIPE_REVISIONS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

pub enum RuntimeRecipeEdit<'a> {
    Add(&'a str, serde_json::Value),
    Remove(&'a str),
    Clear,
    Reset,
    Synchronize,
    SynchronizeResources,
}

struct DataPacks {
    recipe_definitions: Option<RecipeDefinitions>,
    recipe_revision: i32,
    tables: PackTables,
    functions: Arc<Library>,
    function_loads: VecDeque<Arc<Library>>,
    overlay: Arc<DataPackOverlay>,
    summary: String,
    selection: PackSelection,
    save_initial_selection: bool,
    client: Option<Arc<PackConfiguration>>,
}

#[derive(Clone)]
pub(super) struct PackSelection {
    pub enabled: Vec<String>,
    pub available: Vec<String>,
    pub disabled: Vec<String>,
}

pub(super) struct PackConfiguration {
    pub registry: Arc<RegistrySnapshot>,
    pub packets: PreparedConfiguration,
}

struct PackRuntime {
    recipe_predicate: Option<crate::crafting::RecipePredicate>,
    tables: PackTables,
    disabled_advancements: Vec<String>,
    base: Arc<RegistrySnapshot>,
    brand: String,
    threshold: i32,
}

impl PackRuntime {
    fn gameplay(
        &self,
        overlay: &DataPackOverlay,
        registry: &Arc<RegistrySnapshot>,
        custom: bool,
    ) -> io::Result<PackTables> {
        let mut tables = PackTables::build(&self.tables, overlay, registry, custom)?;
        if !self.disabled_advancements.is_empty()
            && let Some(advancements) = &mut tables.advancements
        {
            Arc::make_mut(advancements).disable(&self.disabled_advancements);
        }
        Ok(tables)
    }

    fn configuration(
        &self,
        custom: bool,
        overlay: &DataPackOverlay,
    ) -> io::Result<Arc<PackConfiguration>> {
        let registry = if custom {
            Arc::new(self.base.with_datapacks(overlay)?)
        } else {
            self.base.clone()
        };
        let packets = PreparedConfiguration::new(&registry, &self.brand, self.threshold)?;
        Ok(Arc::new(PackConfiguration { registry, packets }))
    }
}

impl DataPacks {
    fn new(
        load: DataPackLoad,
        disabled: Vec<String>,
        client: Option<Arc<PackConfiguration>>,
    ) -> Self {
        Self {
            recipe_definitions: None,
            recipe_revision: RECIPE_REVISIONS.fetch_add(1, Ordering::Relaxed),
            tables: PackTables::default(),
            function_loads: VecDeque::new(),
            functions: Arc::new(client.as_ref().map_or_else(Library::default, |config| {
                Library::from_datapacks(&load.overlay, config.registry.clone())
            })),
            summary: load.summary(),
            overlay: Arc::new(load.overlay),
            save_initial_selection: false,
            selection: PackSelection {
                enabled: load.enabled,
                available: load.available,
                disabled,
            },
            client,
        }
    }
}

/// A scheduler handle and a non-loading view of published chunks. Holding this
/// handle neither pins chunks nor keeps the save or the executor running.
#[derive(Clone)]
pub struct WorldAccess {
    world: Weak<World>,
    border: Weak<border::Live>,
    spawn: Weak<save::WorldSpawn>,
    compass: Weak<save::Compass>,
    copied: bool,
    barrel_rows: u8,
    seed: Option<i64>,
    uid: Option<[u8; 16]>,
    dimension: crate::level::BuiltinDimension,
    shared_time: bool,
    spawn_limits: Option<Arc<super::limits::WorldLimits>>,
    distances: Option<Arc<distances::Distances>>,
    anti_xray: Arc<LiveAntiXray>,
    datapacks: Arc<RwLock<DataPacks>>,
    live: Arc<TickWorld>,
    guard_severity: Arc<RwLock<GuardSeverity>>,
    index: Index,
    chunk_stores: ChunkStores,
    dirty: Weak<Dirty>,
    mobs: Weak<std::sync::OnceLock<mobs::Simulation>>,
    ground: Weak<std::sync::OnceLock<ground::Ground>>,
    liquid: Weak<std::sync::OnceLock<liquid::Simulation>>,
    circuit: Weak<OnceLock<circuit::Simulation>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginBlockError {
    WrongOwner,
    Unavailable,
}

/// Point-in-time identity and state copied from a resident entity store.
pub struct PluginEntityView {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub pose: EntityPose,
    pub bounds: crate::registry::CollisionBox,
    pub name: Option<String>,
    pub name_component: Option<crate::nbt::Tag>,
    pub flags: u8,
    pub health: Option<f32>,
    pub max_health: Option<(f32, f64)>,
    pub item: Option<crate::player_data::Item>,
}

impl PluginEntityView {
    fn new(id: i32, uuid: [u8; 16], kind: &'static str, pose: EntityPose, size: [f64; 2]) -> Self {
        let [x, y, z] = pose.pos;
        let radius = size[0] * 0.5;
        Self {
            id,
            uuid,
            kind,
            pose,
            bounds: crate::registry::CollisionBox {
                min: [x - radius, y, z - radius],
                max: [x + radius, y + size[1], z + radius],
            },
            name: None,
            name_component: None,
            flags: 0,
            health: None,
            max_health: None,
            item: None,
        }
    }
}

struct PluginContainerEdit {
    slot: Option<usize>,
    update: Option<bool>,
    items: Vec<Option<crate::player_data::Item>>,
    data: Option<crate::nbt::Compound>,
}

impl WorldAccess {
    pub fn anti_xray(&self) -> Option<Arc<ChunkPacketBlockControllerAntiXray>> {
        self.anti_xray.get()
    }

    pub fn datapacks(&self) -> Arc<DataPackOverlay> {
        self.datapacks.read().unwrap().overlay.clone()
    }

    pub(crate) fn plugin_datapacks(&self) -> Option<(Vec<String>, Vec<String>)> {
        let world = self.world.upgrade()?;
        let packs = world.datapacks.read().unwrap();
        Some((
            packs.selection.enabled.clone(),
            packs.selection.available.clone(),
        ))
    }

    pub(crate) fn plugin_reload_data(&self) -> io::Result<()> {
        if TickWorld::is_worker() {
            return Err(invalid("cannot reload data on a tick owner"));
        }
        let world = self
            .world
            .upgrade()
            .ok_or_else(|| invalid("world is unavailable"))?;
        if world.live.is_stopped() {
            return Err(invalid("world is stopped"));
        }
        world
            .reload_datapacks_with_cause(ReloadCause::Plugin, |_| Ok(None))
            .map(drop)
    }

    pub(crate) fn plugin_default_mode(&self) -> Option<GameMode> {
        Some(*self.world.upgrade()?.default_mode.lock().unwrap())
    }

    pub(crate) fn plugin_set_default_mode(
        &self,
        players: &PlayerEntities,
        mode: GameMode,
    ) -> io::Result<()> {
        let world = self
            .world
            .upgrade()
            .ok_or_else(|| invalid("world is unavailable"))?;
        let clock = world
            .time
            .as_ref()
            .ok_or_else(|| invalid("world clock is unavailable"))?;
        let current = world.default_mode.clone();
        let players = players.clone();
        let forced = world.force_mode;
        let apply = move || {
            *current.lock().unwrap() = mode;
            if forced {
                players.enforce_default_mode(mode);
            }
        };
        if world.live.owns_global() {
            apply();
            Ok(())
        } else if TickWorld::is_worker() {
            Err(invalid(
                "cannot wait for a global command on a region owner",
            ))
        } else {
            clock.on_global(&world, move |_| Ok(apply()))
        }
    }

    /// Start a writer for a world directory reserved for asynchronous
    /// checkpoints. The host owns its flush and shutdown lifecycle.
    pub fn async_region_saver(
        directory: impl AsRef<Path>,
        capacity: usize,
        minimum_free_mib: u64,
    ) -> io::Result<async_save::AsyncRegionSaver> {
        async_save::AsyncRegionSaver::new(directory, capacity, minimum_free_mib)
    }

    /// Capture a full column on its current owner and submit it without
    /// waiting for disk I/O. A full queue leaves the publication available
    /// to retry from its owning region.
    pub fn enqueue_owned_checkpoint(
        &self,
        queue: &async_save::AsyncSaveQueue,
        pos: ChunkPos,
    ) -> io::Result<()> {
        let chunk = self.owned_chunk(pos).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                "checkpoint requires an owned full chunk",
            )
        })?;
        queue.try_enqueue(chunk).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => {
                io::Error::new(io::ErrorKind::WouldBlock, "region checkpoint queue is full")
            }
            mpsc::TrySendError::Disconnected(_) => io::Error::new(
                io::ErrorKind::BrokenPipe,
                "region checkpoint queue is closed",
            ),
        })
    }

    pub fn map_store(&self) -> Option<Arc<crate::maps::MapStore>> {
        self.world.upgrade()?.maps.clone()
    }

    pub fn dimension_key(&self) -> Option<String> {
        Some(self.world.upgrade()?.dimension_key().to_owned())
    }

    pub fn runtime_recipe_revision(&self) -> Option<i32> {
        Some(self.world.upgrade()?.current_datapacks().read().ok()?.recipe_revision)
    }

    pub fn runtime_recipe_snapshot(&self) -> io::Result<Vec<u8>> {
        let world = self.world.upgrade().ok_or_else(|| invalid("world is unavailable"))?;
        let packs = world.current_datapacks().read().unwrap();
        let definitions: Vec<_> = match &packs.recipe_definitions {
            Some(definitions) => definitions.iter().map(|(id, value)| (id, value)).collect(),
            None => packs.overlay.active_recipes().into_iter().collect(),
        };
        let mut bytes = packs.recipe_revision.to_be_bytes().to_vec();
        // Keys are serialized explicitly because Identifier's internal fields
        // are not part of the host protocol.
        let entries: Vec<_> = definitions
            .into_iter()
            .map(|(id, value)| (id.to_string(), value))
            .collect();
        serde_json::to_writer(&mut bytes, &entries)?;
        Ok(bytes)
    }

    pub fn edit_runtime_recipes(&self, edit: RuntimeRecipeEdit<'_>) -> io::Result<i32> {
        let world = self.world.upgrade().ok_or_else(|| invalid("world is unavailable"))?;
        let runtime = world.datapack_runtime.get()
            .ok_or_else(|| invalid("world data pack configuration unavailable"))?;
        let mut packs = world.current_datapacks().write().unwrap();
        let current = &packs.tables.recipes;
        let registry = current.registry.as_ref().ok_or_else(|| invalid("missing recipe registry"))?;
        if matches!(edit, RuntimeRecipeEdit::Synchronize | RuntimeRecipeEdit::SynchronizeResources) {
            // The game loops resend the published data on a new table identity.
            packs.tables.recipes = Arc::new((**current).clone());
            if matches!(edit, RuntimeRecipeEdit::SynchronizeResources)
                && let Some(tree) = &mut packs.tables.advancements
            {
                *tree = Arc::new((**tree).clone());
            }
            return Ok(packs.recipe_revision);
        }
        let mut definitions = if matches!(edit, RuntimeRecipeEdit::Clear | RuntimeRecipeEdit::Reset) {
            RecipeDefinitions::new()
        } else {
            packs.recipe_definitions.clone().unwrap_or_else(|| {
                packs.overlay.active_recipes().into_iter()
                    .map(|(id, recipe)| (id.clone(), recipe.clone())).collect()
            })
        };
        let reset = matches!(edit, RuntimeRecipeEdit::Reset);
        match edit {
            RuntimeRecipeEdit::Add(key, mut recipe) => {
                let id = crate::data_core::Identifier::parse(key)?;
                if definitions.iter().any(|(key, _)| *key == id) {
                    return Ok(0);
                }
                let definition = recipe.as_object_mut().ok_or_else(|| invalid("invalid runtime recipe"))?;
                definition.insert("rustolia_runtime".into(), serde_json::Value::Bool(true));
                crate::crafting::ActiveRecipes::validate_runtime(&packs.overlay, registry, &id, &recipe, runtime.recipe_predicate.as_ref(),
                )?;
                definitions.push((id, recipe));
            }
            RuntimeRecipeEdit::Remove(key) => {
                let id = crate::data_core::Identifier::parse(key)?;
                let Some(index) = definitions.iter().position(|(key, _)| *key == id) else {
                    return Ok(0);
                };
                definitions.remove(index);
            }
            RuntimeRecipeEdit::Clear | RuntimeRecipeEdit::Reset => {}
            RuntimeRecipeEdit::Synchronize | RuntimeRecipeEdit::SynchronizeResources => unreachable!(),
        }
        let definitions = (!reset).then_some(definitions);
        let (recipes, campfire) = PackTables::build_recipes(
            &runtime.tables.recipes, &packs.overlay, registry,
            packs.selection.enabled.len() > 1, definitions.as_ref(), runtime.recipe_predicate.as_ref(),
        );
        packs.recipe_definitions = definitions;
        packs.recipe_revision = RECIPE_REVISIONS.fetch_add(1, Ordering::Relaxed);
        packs.tables.recipes = Arc::new(recipes);
        packs.tables.campfire = campfire;
        Ok(packs.recipe_revision)
    }

    pub fn world_spawn(&self) -> Option<PlayerLocation> {
        Some(self.spawn.upgrade()?.get().into())
    }

    pub fn seed(&self) -> Option<i64> {
        self.seed
    }

    pub fn uid(&self) -> Option<[u8; 16]> {
        self.uid
    }

    pub fn dimension(&self) -> crate::level::BuiltinDimension {
        self.dimension
    }

    pub fn shares_clock_manager(&self) -> bool {
        self.shared_time
    }

    pub fn spawn_interval(&self, category: &str) -> Option<i32> {
        self.spawn_limits.as_ref()?.category(category, true, None)
    }

    pub fn set_spawn_interval(&self, category: &str, ticks: i32) -> bool {
        self.spawn_limits
            .as_ref()
            .and_then(|s| s.category(category, true, Some(ticks)))
            .is_some()
    }

    pub fn spawn_limit(&self, category: &str) -> Option<i32> {
        self.spawn_limits.as_ref()?.category(category, false, None)
    }

    pub fn set_spawn_limit(&self, category: &str, count: i32) -> bool {
        self.spawn_limits
            .as_ref()
            .and_then(|s| s.category(category, false, Some(count)))
            .is_some()
    }

    pub fn is_mounted(&self) -> bool {
        self.world
            .upgrade()
            .is_some_and(|world| world.mount.is_mounted())
    }

    pub fn scheduler(&self) -> Arc<TickWorld> {
        self.live.clone()
    }

    /// Check for a published, accessible column without taking a ticket.
    pub fn is_chunk_loaded(&self, cx: i32, cz: i32) -> bool {
        loaded_column(&self.live, &self.index, ChunkPos::new(cx, cz))
    }

    /// Check the caller against this world's current Canvas guard setting.
    pub fn guard_chunk(&self, pos: ChunkPos, reason: &str) -> Result<GuardOutcome, GuardError> {
        let severity = *self.guard_severity.read().unwrap();
        TickGuard::guard_chunk(&self.live, pos, severity, reason)
    }

    /// Return an immutable snapshot on the owning tick thread. Never enqueue
    /// a request or wait for the thread that is currently executing a callback.
    pub fn owned_chunk(&self, pos: ChunkPos) -> Option<Arc<ChunkData>> {
        if !self.live.owns_full_columns(std::iter::once(pos))
            && !(self.live.in_shutdown_region() && self.live.owns(pos))
        {
            return None;
        }
        let published = self.index.lock().unwrap().get(&pos)?.upgrade()?;
        Some(published.read().unwrap().clone())
    }

    /// Read the published inventory from the owning tick thread.
    pub fn plugin_container(
        &self,
        pos @ [x, y, z]: [i32; 3],
        material: &str,
        registry: &RegistrySnapshot,
    ) -> Result<Vec<Option<crate::player_data::Item>>, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let key = ChunkPos::new(x >> 4, z >> 4);
        if !self.live.owns(key) {
            return Err(WrongOwner);
        }
        let chunk = self.owned_chunk(key).ok_or(Unavailable)?;
        let state = chunk.block(x, y, z).ok_or(Unavailable)?;
        let grid = self.plugin_storage_grid(state).or_else(|| {
            crate::chunk::ChestPair::from_half(pos, state).map(|pair| pair.grid(true))
        }).ok_or(Unavailable)?;
        if *state.name() != material {
            return Err(Unavailable);
        }
        grid.read(&chunk, pos, registry).map_err(|_| Unavailable)
    }

    fn plugin_storage_grid(&self, state: &BlockState) -> Option<StorageGrid> {
        let capacity = self.plugin_container_size(&state.name().to_string_lossy())?;
        if *state.name() == crate::chunk::HOPPER {
            return Some(StorageGrid::PLUGIN_HOPPER);
        }
        StorageGrid::for_block(state, self.barrel_rows)
            .filter(|grid| !grid.is_half() && grid.capacity() == capacity)
    }

    pub fn plugin_container_size(&self, material: &str) -> Option<usize> {
        match material {
            "minecraft:chest" | "minecraft:trapped_chest" => Some(crate::chunk::CHEST_SLOTS),
            "minecraft:barrel" if self.barrel_rows == 3 => Some(crate::chunk::CHEST_SLOTS),
            crate::chunk::HOPPER => Some(StorageGrid::PLUGIN_HOPPER.capacity()),
            "minecraft:dispenser" => Some(StorageGrid::DISPENSER.capacity()),
            "minecraft:dropper" => Some(StorageGrid::DROPPER.capacity()),
            _ => None,
        }
    }

    /// Edit a resident column synchronously on its tick owner.
    pub fn plugin_set_block(&self, pos: [i32; 3], state_id: u32) -> Result<bool, PluginBlockError> {
        self.plugin_set_block_with_physics(pos, state_id, false)
    }

    /// Notify resident neighbors synchronously on the editing region when requested.
    pub fn plugin_set_block_with_physics(
        &self,
        pos: [i32; 3],
        state_id: u32,
        physics: bool,
    ) -> Result<bool, PluginBlockError> {
        self.plugin_edit(pos, state_id, None, physics)
    }

    /// A slot edit preserves other slots. A bulk edit publishes all slots together.
    /// A snapshot update also restores its captured block data when allowed.
    pub fn plugin_write_container(
        &self,
        pos: [i32; 3],
        state_id: u32,
        slot: Option<usize>,
        update: Option<bool>,
        items: Vec<Option<crate::player_data::Item>>,
    ) -> Result<bool, PluginBlockError> {
        self.plugin_edit_block(
            pos,
            state_id,
            Some(PluginContainerEdit {
                slot,
                update,
                items,
                data: None,
            }),
        )
    }

    fn plugin_edit_block(
        &self,
        pos: [i32; 3],
        state_id: u32,
        inventory: Option<PluginContainerEdit>,
    ) -> Result<bool, PluginBlockError> {
        self.plugin_edit(pos, state_id, inventory, false)
    }

    fn plugin_edit(
        &self,
        pos @ [x, y, z]: [i32; 3],
        state_id: u32,
        inventory: Option<PluginContainerEdit>,
        physics: bool,
    ) -> Result<bool, PluginBlockError> {
        use crate::chunk_wire::ChunkIds;
        use crate::nbt::Tag;
        use PluginBlockError::{Unavailable, WrongOwner};

        let key = ChunkPos::new(x >> 4, z >> 4);
        if inventory.is_none() {
            self.guard_chunk(key, "Cannot set plugin block async")
                .map_err(|_| WrongOwner)?;
        }
        if !TickWorld::is_worker() || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if !self.world.upgrade().ok_or(Unavailable)?.build_range().contains(&y)
            || !(-30_000_000..30_000_000).contains(&x)
            || !(-30_000_000..30_000_000).contains(&z)
            || !self.live.owns_full_columns(std::iter::once(key))
        {
            return Err(Unavailable);
        }

        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let stores = if physics {
            self.chunk_stores.try_lock().map_err(|_| Unavailable)?
        } else {
            self.chunk_stores.lock().unwrap()
        };
        let store = stores
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)?;
        drop(stores);
        // Callbacks inside a terrain transaction cannot re-enter its store.
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        let loaded = chunks
            .get_mut(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let registry = loaded.registry.as_deref().ok_or(Unavailable)?;
        let state = registry.block_state(state_id).ok_or(Unavailable)?;
        let current = loaded.chunk.read().unwrap().clone();
        let old = current.block(x, y, z).ok_or(Unavailable)?;
        let old_id = registry.block_id(old).ok_or(Unavailable)?;
        let mut new = state.pairs().fold(
            BlockState::new(state.name.as_str()),
            |block, (key, value)| block.with_property(key, value),
        );
        let old_grid = self.plugin_storage_grid(old);
        let new_grid = self.plugin_storage_grid(&new);
        let old_sign = crate::chunk::Sign::entity_id(&old.name().to_string_lossy());
        let new_sign = crate::chunk::Sign::entity_id(&new.name().to_string_lossy());
        let old_ender = *old.name() == "minecraft:ender_chest";
        let new_ender = *new.name() == "minecraft:ender_chest";
        let type_changed = old.name() != new.name();
        if let Some(edit) = &inventory {
            if new_grid.is_none() {
                return Err(Unavailable);
            }
            if type_changed && (edit.update != Some(true) || old_sign.is_some()) {
                return if edit.update.is_some() {
                    Ok(false)
                } else {
                    Err(Unavailable)
                };
            }
            if edit.update.is_none() {
                new = old.clone();
            }
        }
        if (old_grid.is_none()
            && old_sign.is_none()
            && !old_ender
            && (registry
                .block_metadata(old_id)
                .is_none_or(|m| m.has_block_entity)
                || current
                    .block_entities()
                    .map_err(|_| Unavailable)?
                    .iter()
                    .any(|entry| {
                        let Tag::Compound(fields) = entry else {
                            return true;
                        };
                        fields.get("x") == Some(&Tag::Int(x))
                            && fields.get("y") == Some(&Tag::Int(y))
                            && fields.get("z") == Some(&Tag::Int(z))
                    })))
            || (new_grid.is_none()
                && new_sign.is_none()
                && !new_ender
                && registry
                    .block_metadata(state_id)
                    .is_none_or(|m| m.has_block_entity))
        {
            return Err(Unavailable);
        }

        let mut edited = (*current).clone();
        if type_changed && let Some(grid) = old_grid {
            grid.remove_named(&mut edited, pos, registry)
                .map_err(|_| Unavailable)?;
        }
        if type_changed && let Some(kind) = old_sign {
            edited
                .remove_plugin_sign(pos, kind)
                .map_err(|_| Unavailable)?;
        }
        if type_changed && old_ender {
            edited
                .remove_ender_chest(x, y, z)
                .map_err(|_| Unavailable)?;
        }
        let block_changed = old_id != state_id && old != &new;
        if block_changed {
            edited
                .set_block(x, y, z, new.clone())
                .map_err(|_| Unavailable)?;
        }
        if type_changed && let Some(grid) = new_grid {
            grid.place_named(&mut edited, pos, None, registry)
                .map_err(|_| Unavailable)?;
        }
        if type_changed && new_sign.is_some() {
            edited
                .set_sign(x, y, z, &crate::chunk::Sign::default())
                .map_err(|_| Unavailable)?;
        }
        if type_changed && new_ender {
            edited.set_ender_chest(x, y, z).map_err(|_| Unavailable)?;
        }
        let wrote_inventory = inventory.is_some();
        let mut data_changed = false;
        let slots_changed = if let Some(edit) = inventory {
            let grid = new_grid.ok_or(Unavailable)?;
            let items = if let Some(slot) = edit.slot {
                let mut items = grid.read(&edited, pos, registry).map_err(|_| Unavailable)?;
                *items.get_mut(slot).ok_or(Unavailable)? =
                    edit.items.into_iter().next().ok_or(Unavailable)?;
                items
            } else {
                edit.items
            };
            let changed = grid
                .write(&mut edited, pos, &items, registry)
                .map_err(|_| Unavailable)?;
            if let Some(data) = edit.data {
                let material = new.name().to_string_lossy();
                let kind = tiles::entity_kind(&material).ok_or(Unavailable)?;
                data_changed = edited
                    .set_tile_data(pos, kind, data)
                    .map_err(|_| Unavailable)?;
            }
            changed
        } else {
            false
        };
        if block_changed || slots_changed || data_changed {
            let dirty = self.dirty.upgrade().ok_or(Unavailable)?;
            let _publication = dirty.publication();
            loaded.replace(Arc::new(edited));
            dirty.mark(key, loaded);
            if block_changed {
                loaded.publish(pos, old, &new);
            }
            if slots_changed {
                loaded.container_changed(pos);
            }
            if physics && block_changed {
                self.plugin_physics(&mut chunks, pos, old_id, &new)
                    .map_err(|_| Unavailable)?;
            }
        }
        Ok(wrote_inventory || block_changed)
    }

    // Chunks is the current worker's region store. Never acquire a neighbor's
    // store or request missing columns while publishing an edit.
    fn plugin_physics(
        &self,
        chunks: &mut Chunks,
        pos: [i32; 3],
        old: u32,
        state: &BlockState,
    ) -> io::Result<()> {
        let ground = self.ground.upgrade();
        let Some(ground) = ground.as_ref().and_then(|slot| slot.get()) else {
            return Ok(());
        };
        let liquid = self.liquid.upgrade();
        let flow = liquid.as_ref().and_then(|slot| slot.get());
        if let Some(flow) = flow {
            flow.notify(chunks, ground, pos)?;
        }
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.notify(chunks, ground, pos, Some(old))?;
            power.support_loss(chunks, ground, pos, old)?;
            power.placed(chunks, ground, pos, state)?;
            if let Some(mobs) = self.mobs.upgrade()
                && let Some(sim) = mobs.get()
            {
                // Publication queued shapes, including gravity at and above pos.
                farming::flush_scheduled(chunks, power, sim, ground, flow)?;
            } else {
                let [x, y, z] = pos;
                let loaded = chunks.get_mut(&ChunkPos::new(x >> 4, z >> 4)).unwrap();
                for y in [y, y + 1] {
                    let block = loaded.chunk.read().unwrap().block(x, y, z).cloned();
                    if let Some(block) = block.filter(farming::gravity::grain) {
                        loaded.schedule([x, y, z], &block.name().to_string_lossy(), 2, 0, power)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn sulfur_hit_source(attacker: i32) -> Option<crate::mobs::sulfur::SulfurHitSource> {
        RESIDENT_SIMULATION
            .with_borrow(|residents| residents.as_ref()?.get()?.sulfur_hit_source(attacker))
    }

    pub(crate) fn entity_item_damage(
        id: i32,
        uuid: [u8; 16],
        item: &crate::player_data::Item,
        damage: i32,
    ) -> Option<i32> {
        let residents = RESIDENT_SIMULATION.with_borrow(Clone::clone);
        let Some(sim) = residents.as_ref().and_then(|residents| residents.get()) else {
            return Some(damage);
        };
        let Some(handler) = &sim.entity_damage_item_events else {
            return Some(damage);
        };
        handler(
            GameplayActor {
                world: sim.dimension,
                id,
            },
            uuid,
            item,
            damage,
        )
    }

    /// The item snapshots for the current Sulfur Cube interaction callback.
    pub fn sulfur_swallow_items(
        actor: GameplayActor,
        target: i32,
    ) -> Option<(Option<crate::player_data::Item>, crate::player_data::Item)> {
        SULFUR_SWALLOW.with_borrow(|current| {
            let (source, entity, old, held) = current.as_ref()?;
            (*source == actor && *entity == target).then(|| (old.clone(), held.clone()))
        })
    }

    /// Publish an entity synchronously in a resident column on its tick owner.
    /// Each connection's tracker pairs it with viewers of the column.
    pub fn plugin_spawn_entity(
        &self,
        entity_id: &str,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> Result<i32, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if !game::allowed(pos)
            || !yaw.is_finite()
            || !pitch.is_finite()
            || !self.world.upgrade().ok_or(Unavailable)?.build_range()
                .contains(&(pos[1].floor() as i32))
        {
            return Err(Unavailable);
        }
        let pose = EntityPose {
            pos,
            rotation: [yaw, pitch],
            ..EntityPose::default()
        };
        let key = pose.chunk();
        self.guard_chunk(key, "Cannot spawn plugin entity async")
            .map_err(|_| WrongOwner)?;
        if !TickWorld::is_worker() || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if !self.live.owns_full_columns(std::iter::once(key)) {
            return Err(Unavailable);
        }
        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let store = self
            .chunk_stores
            .lock()
            .unwrap()
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let ground = self.ground.upgrade();
        // Preserve the plain resource ID form for direct native callers.
        let (randomize, uuid, entity_id) = if let Some(request) = entity_id.strip_prefix("spawn ") {
            let mut args = request.splitn(3, ' ');
            let randomize = match args.next() {
                Some("true") => true,
                Some("false") => false,
                _ => return Err(Unavailable),
            };
            (
                randomize,
                Some(args.next().ok_or(Unavailable)?),
                args.next().ok_or(Unavailable)?,
            )
        } else {
            (false, None, entity_id)
        };
        let canonical;
        let entity_id = if entity_id.contains(':') {
            entity_id
        } else {
            canonical = format!("minecraft:{entity_id}");
            &canonical
        };
        sim.summon_plugin(
            &chunks,
            ground.as_ref().and_then(|ground| ground.get()),
            entity_id,
            pose,
            randomize,
            uuid,
        )
        .ok()
        .and_then(mobs::SummonOutcome::spawned)
        .filter(|&id| id > 0)
        .ok_or(Unavailable)
    }

    /// Spawn a lightning bolt synchronously on the destination's region owner.
    pub fn plugin_strike_lightning(
        &self,
        pos: [f64; 3],
        effect_only: bool,
    ) -> Result<i32, PluginBlockError> {
        self.strike_plugin_bolt(pos, effect_only)
    }

    pub fn plugin_loot_table_definition(&self, key: &str) -> Option<serde_json::Value> {
        self.datapacks.read().unwrap().overlay.custom_loot_table_json(key).cloned()
    }

    /// Detonate synchronously in an editable column on its region owner.
    pub fn plugin_create_explosion(
        &self,
        pos: [f64; 3],
        power: f32,
        set_fire: bool,
        break_blocks: bool,
        source: Option<PluginExplosionSource>,
    ) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let [x, y, z] = pos.map(|coordinate| coordinate.floor() as i32);
        if !game::allowed(pos)
            || !self.world.upgrade().ok_or(Unavailable)?.build_range().contains(&y)
            || !power.is_finite()
            || power < 0.
        {
            return Err(Unavailable);
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        self.guard_chunk(key, "Cannot create plugin explosion async")
            .map_err(|_| WrongOwner)?;
        if !TickWorld::is_worker() || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if !self.live.owns_full_columns(std::iter::once(key)) {
            return Err(Unavailable);
        }
        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let store = self
            .chunk_stores
            .lock()
            .unwrap()
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)?;
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let ground = self.ground.upgrade().ok_or(Unavailable)?;
        let liquid = self.liquid.upgrade();
        let sim = mobs.get().ok_or(Unavailable)?;
        let actor = |id, uuid| {
            if sim.players.plugin_player_uuid(id) == Some(uuid) {
                sim.players.state(id).map(|player| (id, uuid, "minecraft:player", player.location.pos))
            } else {
                self.plugin_entities(id).into_iter()
                    .find(|view| view.uuid == uuid)
                    .map(|view| (id, uuid, view.kind, view.pose.pos))
            }
        };
        let source = source.map(|mut source| {
            source.actor = actor(source.id, source.uuid);
            source.cause_actor = source.causing.and_then(|(id, uuid)| {
                if id == source.id && uuid == source.uuid { source.actor } else { actor(id, uuid) }
            });
            source
        });
        farming::blast::explode_plugin(
            sim,
            &mut chunks,
            ground.get().ok_or(Unavailable)?,
            liquid.as_ref().and_then(|liquid| liquid.get()),
            pos,
            power,
            set_fire,
            break_blocks,
            source,
        )
        .map_err(|_| Unavailable)
    }

    /// Read the highest non-air block from the resident column snapshot.
    pub fn plugin_highest_block_y(&self, x: i32, z: i32) -> Result<i32, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if !(-30_000_000..30_000_000).contains(&x) || !(-30_000_000..30_000_000).contains(&z) {
            return Err(Unavailable);
        }
        let key = ChunkPos::new(x >> 4, z >> 4);
        self.guard_chunk(key, "Cannot read plugin height async")
            .map_err(|_| WrongOwner)?;
        if !TickWorld::is_worker() || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        let chunk = self.owned_chunk(key).ok_or(Unavailable)?;
        let range = self.world.upgrade().ok_or(Unavailable)?.build_range();
        Ok(range
            .clone()
            .rev()
            .find(|&y| {
                chunk.block(x, y, z).is_some_and(|state| {
                    !["minecraft:air", "minecraft:cave_air", "minecraft:void_air"]
                        .iter()
                        .any(|id| state.name() == id)
                })
            })
            .unwrap_or(range.start - 1))
    }

    /// Publish a ground item on the owner of its requested and actual spawn columns.
    pub fn plugin_drop_item(
        &self,
        pos: [f64; 3],
        item: crate::player_data::Item,
        natural: bool,
    ) -> Result<i32, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let range = self.world.upgrade().ok_or(Unavailable)?.build_range();
        let valid_pos =
            |pos: [f64; 3]| game::allowed(pos) && range.contains(&(pos[1].floor() as i32));
        if !valid_pos(pos) {
            return Err(Unavailable);
        }
        let key = EntityPose {
            pos,
            ..EntityPose::default()
        }
        .chunk();
        let check_owner = |key| {
            self.guard_chunk(key, "Cannot drop plugin item async")
                .map_err(|_| WrongOwner)?;
            if !TickWorld::is_worker() || !self.live.owns(key) {
                return Err(WrongOwner);
            }
            if !self.live.owns_full_columns(std::iter::once(key)) {
                return Err(Unavailable);
            }
            Ok(())
        };
        check_owner(key)?;

        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let store = self
            .chunk_stores
            .lock()
            .unwrap()
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        let editable = |key| {
            chunks
                .get(&key)
                .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
                .ok_or(Unavailable)
        };
        editable(key)?;
        let ground = self.ground.upgrade().ok_or(Unavailable)?;
        let ground = ground.get().ok_or(Unavailable)?;
        if !ground.writable_entities(key) {
            return Err(Unavailable);
        }
        let drop = ground
            .prepare_plugin_drop(pos, item, natural)
            .map_err(|_| Unavailable)?;
        if !valid_pos(drop.pos()) || !ground.writable_entities(drop.chunk()) {
            return Err(Unavailable);
        }
        if drop.chunk() != key {
            check_owner(drop.chunk())?;
            editable(drop.chunk())?;
        }
        std::mem::drop(chunks);
        if !ground.allow_spawn(&drop) {
            return Err(Unavailable);
        }
        check_owner(drop.chunk())?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        chunks
            .get(&drop.chunk())
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        Ok(ground.publish_plugin_drop(drop))
    }

    fn plugin_spawn_store(&self, pose: EntityPose) -> Result<Arc<Mutex<Chunks>>, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};
        if pose.validate().is_err()
            || !game::allowed(pose.pos)
            || !self
                .dimension
                .build_range()
                .contains(&(pose.pos[1].floor() as i32))
        {
            return Err(Unavailable);
        }
        let key = pose.chunk();
        self.guard_chunk(key, "Cannot spawn plugin entity async")
            .map_err(|_| WrongOwner)?;
        if !TickWorld::is_worker() || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if !self.live.owns_full_columns(std::iter::once(key)) {
            return Err(Unavailable);
        }
        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        self.chunk_stores
            .lock()
            .unwrap()
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)
    }

    fn validate_plugin_spawn_column(
        chunks: &Chunks,
        key: ChunkPos,
    ) -> Result<(), PluginBlockError> {
        chunks
            .get(&key)
            .filter(|column| {
                column.editable && !column.copied && column.writing.strong_count() == 0
            })
            .map(|_| ())
            .ok_or(PluginBlockError::Unavailable)
    }

    /// Prepare an item on its destination owner and publish only after the
    /// initializer and spawn event approve the replacement stack.
    pub fn plugin_drop_initialized(
        &self,
        pose: EntityPose,
        item: crate::player_data::Item,
        initialize: impl FnOnce(
            &PluginEntityView,
            &[Option<crate::player_data::Item>],
        ) -> io::Result<Option<crate::nbt::Compound>>,
    ) -> Result<i32, PluginBlockError> {
        self.plugin_drop_initialized_by(pose, item, None, initialize)
    }

    pub fn plugin_drop_initialized_by(
        &self,
        pose: EntityPose,
        item: crate::player_data::Item,
        player: Option<([u8; 16], bool)>,
        initialize: impl FnOnce(
            &PluginEntityView,
            &[Option<crate::player_data::Item>],
        ) -> io::Result<Option<crate::nbt::Compound>>,
    ) -> Result<i32, PluginBlockError> {
        use PluginBlockError::Unavailable;
        let store = self.plugin_spawn_store(pose)?;
        {
            let chunks = store.try_lock().map_err(|_| Unavailable)?;
            Self::validate_plugin_spawn_column(&chunks, pose.chunk())?;
        }
        let ground = self.ground.upgrade().ok_or(Unavailable)?;
        let ground = ground.get().ok_or(Unavailable)?;
        if !ground.writable_entities(pose.chunk()) {
            return Err(Unavailable);
        }
        let mut drop = match player {
            Some((owner, random)) => ground.prepare_plugin_player_drop(pose, item, owner, random),
            None => ground.prepare_plugin_drop(pose.pos, item, false),
        }
        .map_err(|_| Unavailable)?;
        let Some(edits) =
            initialize(&ground::plugin_drop_view(&drop), &[]).map_err(|_| Unavailable)?
        else {
            return Ok(0);
        };
        ground
            .apply_plugin_drop(&mut drop, &edits)
            .map_err(|_| Unavailable)?;
        let store = self.plugin_spawn_store(pose)?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        Self::validate_plugin_spawn_column(&chunks, drop.chunk())?;
        if !ground.writable_entities(drop.chunk()) {
            return Err(Unavailable);
        }
        Ok(ground.publish_plugin_drop(drop))
    }

    /// Read back the spawn coordinates while the calling region still owns the item.
    pub fn plugin_item_position(&self, id: i32) -> Option<[f64; 3]> {
        if !TickWorld::is_worker() {
            return None;
        }
        self.ground
            .upgrade()?
            .get()?
            .plugin_position(id, &self.live)
    }

    fn plugin_ground_candidates(&self, id: i32) -> Vec<crate::commands::data::Candidate> {
        use crate::commands::data::{Candidate, CandidateSink, Selector};

        struct Matches(i32, Vec<Candidate>);
        impl CandidateSink for Matches {
            fn include(&mut self, candidate: Candidate) {
                if self.0 == 0 || self.0 == candidate.id {
                    self.1.push(candidate);
                }
            }
        }
        let mut matches = Matches(id, Vec::new());
        if let Some(ground) = self
            .ground
            .upgrade()
            .as_ref()
            .and_then(|ground| ground.get())
        {
            ground.data_candidates(&Selector::Search(Box::default()), [0.; 3], &mut matches);
        }
        matches.1
    }

    /// Copy published entity state without loading chunks or dispatching to owners.
    /// ID zero enumerates the resident stores. Positive IDs read one entity.
    pub fn plugin_entities(&self, id: i32) -> Vec<PluginEntityView> {
        if id > 0
            && let Some(view) = ground::spawning(self.dimension, id)
        {
            return vec![view];
        }
        let mut views = Vec::new();
        if let Some(sim) = self.mobs.upgrade().as_ref().and_then(|mobs| mobs.get()) {
            sim.plugin_views(id, &mut views);
            if id > 0
                && let [view] = views.as_mut_slice()
                && view.kind == "minecraft:sulfur_cube"
            {
                view.item = sim.plugin_sulfur_body_item(view);
            }
        }
        if (id != 0 && !views.is_empty()) || id < 0 {
            return views;
        }
        for candidate in self.plugin_ground_candidates(id) {
            if id != 0 && candidate.kind == "minecraft:item" {
                if let Some(item) = self.plugin_ground_item(id, candidate.uuid, candidate.pos) {
                    views.push(ground::plugin_drop_view(&item));
                }
                continue;
            }
            let pose = EntityPose {
                pos: candidate.pos,
                ..Default::default()
            };
            let size = if candidate.kind == "minecraft:item" { [0.25; 2] } else { [0.5; 2] };
            views.push(PluginEntityView::new(candidate.id, candidate.uuid, candidate.kind, pose, size));
        }
        views
    }

    fn plugin_ground_item(&self, id: i32, uuid: [u8; 16], pos: [f64; 3]) -> Option<crate::drops::GroundItem> {
        let pose = EntityPose { pos, ..Default::default() };
        let ground = self.ground.upgrade()?;
        ground.get()?.hook_items(pose.chunk()).iter().flat_map(|items| items.iter())
            .find(|item| item.id() == id && item.uuid() == uuid && item.item().is_some()).cloned()
    }

    pub fn plugin_item_pickup_delay(&self, id: i32) -> Option<i16> {
        let candidate = self.plugin_ground_candidates(id).into_iter().find(|c| c.kind == "minecraft:item")?;
        Some(self.plugin_ground_item(id, candidate.uuid, candidate.pos)?.pickup_delay())
    }

    /// Discard a live simulation entity on the worker that owns its column.
    pub fn plugin_remove_entity(&self, entity_id: i32) -> Result<bool, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if entity_id <= 0 {
            return Err(Unavailable);
        }
        if let Some(removed) = ground::discard_spawning(self.dimension, entity_id) {
            return Ok(removed);
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        if let Some((key, group)) = sim.plugin_entity(entity_id) {
            self.check_plugin_entity_owner(key, entity_id)?;
            // Resolve the live handle while it is still present in the store.
            if let Some(world) = self.world.upgrade()
                && let Some(handler) = &world.entity_notice_events
            {
                handler(
                    GameplayActor {
                        world: self.dimension,
                        id: entity_id,
                    },
                    EntityNotice::Remove(RemovalCause::Plugin),
                );
            }
            return Ok(sim.plugin_discard(key, group, entity_id));
        }
        if !TickWorld::is_worker() {
            return Err(WrongOwner);
        }
        if self.plugin_entities(entity_id).is_empty() {
            Ok(false)
        } else {
            Err(Unavailable)
        }
    }

    fn check_plugin_entity_owner(
        &self,
        key: ChunkPos,
        entity_id: i32,
    ) -> Result<(), PluginBlockError> {
        self.with_plugin_entity_column(key, entity_id, |_| Ok(()))
    }

    fn with_plugin_entity_column<T>(
        &self,
        key: ChunkPos,
        entity_id: i32,
        apply: impl FnOnce(&mut Chunks) -> Result<T, PluginBlockError>,
    ) -> Result<T, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let severity = *self.guard_severity.read().unwrap();
        TickGuard::guard_entity(
            &self.live,
            key,
            entity_id,
            severity,
            "Cannot edit plugin entity async",
        )
        .map_err(|_| WrongOwner)?;
        if !TickWorld::is_worker() || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if !self.live.owns_full_columns(std::iter::once(key)) {
            return Err(Unavailable);
        }
        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let store = self
            .chunk_stores
            .lock()
            .unwrap()
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)?;
        let mut chunks = store.try_lock().map_err(|_| Unavailable)?;
        chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let simulation = self.mobs.upgrade();
        let _residents = simulation.as_ref().map(ResidentContext::enter);
        apply(&mut chunks)
    }
}

// Shared by the resident columns so callbacks follow region splits and merges.
struct RegionEvents {
    world: crate::level::BuiltinDimension,
    damage: Option<MobDamageEvents>,
    lifecycle: Option<ChunkLifecycleEvents>,
}

impl RegionEvents {
    fn new(world: crate::level::BuiltinDimension, settings: &PlaySettings) -> Option<Arc<Self>> {
        (settings.mob_damage_events.is_some() || settings.chunk_lifecycle_events.is_some()).then(
            || {
                Arc::new(Self {
                    world,
                    damage: settings.mob_damage_events.clone(),
                    lifecycle: settings.chunk_lifecycle_events.clone(),
                })
            },
        )
    }

    fn chunk(&self, chunk: ChunkPos, loaded: bool, flag: bool) {
        if let Some(handler) = &self.lifecycle {
            handler(ChunkLifecycleEvent {
                world: self.world,
                chunk,
                loaded,
                flag,
            });
        }
    }
}

// Shared discovery for tick paths which otherwise walk persisted NBT.
#[derive(Default)]
struct TickEntities {
    revision: Option<u64>,
    beacons: Vec<[i32; 3]>,
    vaults: Vec<usize>,
    sniffer_egg_ticks: bool,
}

impl TickEntities {
    fn refresh(&mut self, chunk: &Snapshot) {
        if self.revision == Some(chunk.revision()) {
            return;
        }

        let data = chunk.read().unwrap();
        self.beacons.clear();
        self.vaults.clear();
        for (index, entry) in data.block_entities().unwrap_or_default().iter().enumerate() {
            let Tag::Compound(fields) = entry else {
                continue;
            };
            match fields.get("id") {
                Some(Tag::String(id)) if *id == crate::chunk::BEACON => {
                    if let [Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))] =
                        ["x", "y", "z"].map(|key| fields.get(key))
                        && ChunkPos::new(*x >> 4, *z >> 4) == data.pos()
                        && data.beacon([*x, *y, *z]).is_ok()
                    {
                        self.beacons.push([*x, *y, *z]);
                    }
                }
                Some(Tag::String(id)) if *id == crate::chunk::vault::ID => {
                    self.vaults.push(index);
                }
                _ => {}
            }
        }
        self.sniffer_egg_ticks = farming::sniffer::has_saved_ticks(&data);
        // The read guard makes this revision match the discovered records.
        self.revision = Some(chunk.revision());
    }
}

struct Loaded {
    events: Option<Arc<RegionEvents>>,
    registry: Option<Arc<RegistrySnapshot>>,
    editable: bool,
    // Staged-copy gameplay restrictions. The save owns format and write policy.
    copied: bool,
    chunk: Published,
    watchers: Vec<Weak<Subscribers>>,
    writing: Weak<()>,
    circuit: circuit::Queue,
    liquid: Option<liquid::Queue>,
    stands: brewing::Stands,
    hoppers: Option<Vec<[i32; 3]>>,
    jukeboxes: Option<Vec<([i32; 3], i64)>>,
    campfires: Option<Vec<[i32; 3]>>,
    brushing: HashMap<[i32; 3], archaeology::Progress>,
    gateways: gateway::Clocks,
    lightning_tick: Option<i32>,
    spawners: Option<mobs::Spawners>,
    hives: mobs::Hives,
    hearts: mobs::Hearts,
    catalysts: std::sync::OnceLock<farming::Catalysts>,
    spawn_bounds: Vec<Arc<mobs::SpawnBounds>>,
    village_claims: Vec<mobs::Claim>,
    village_sites: mobs::Sites,
    farm: farming::Local,
    barrels: HashMap<[i32; 3], Weak<AtomicBool>>,
    sign_editors: HashMap<[i32; 3], Weak<i32>>,
    vault_failures: HashMap<[i32; 3], i64>,
    tick_entities: TickEntities,
    effects: Arc<openers::Effects>,
    lids: HashMap<[i32; 3], openers::Counter>,
    furnaces: Option<Vec<([i32; 3], crate::furnace::Furnace)>>,
}

impl Loaded {
    // Keep the owner from ticking a block entity while the connection
    // worker commits its containing chunk. Failed I/O drops the token too.
    fn begin_write(&mut self) -> Arc<()> {
        let token = Arc::new(());
        self.writing = Arc::downgrade(&token);
        token
    }

    fn replace(&mut self, value: Arc<ChunkData>) {
        *self.chunk.write().unwrap() = value;
        self.stands.current = false;
        self.hoppers = None;
        self.jukeboxes = None;
        self.campfires = None;
        self.gateways.invalidate();
        self.spawners = None;
        self.hives.invalidate();
        self.hearts.invalidate();
        self.catalysts.take();
        self.furnaces = None;
        self.writing = Weak::new();
    }

    fn publish(&mut self, pos: [i32; 3], old: &BlockState, state: &BlockState) {
        self.broadcast(pos, old, state, false);
        if old != state {
            self.container_shape_changed(pos);
        }
    }

    fn broadcast(&mut self, pos: [i32; 3], old: &BlockState, state: &BlockState, fizz: bool) {
        let revision = self.chunk.read().unwrap().block_revision();
        self.broadcast_at(pos, old, state, fizz, revision);
    }

    fn broadcast_at(
        &mut self,
        pos: [i32; 3],
        old: &BlockState,
        state: &BlockState,
        fizz: bool,
        revision: u64,
    ) {
        watchers::Publication::default().push(self, pos, old, state, fizz, revision);
    }
}

use level_ticks::{ChunkStores, Chunks, RegionChunks, TerrainKind};
type ContainerUpdate = (Arc<ChunkData>, crate::furnace::ResultAwards);

pub(super) const SHRIEKER: &str = "minecraft:sculk_shrieker";

// SimpleWaterloggedBlock changes only the palette. Preserve the exact
// entity, including inventory, deferred loot, sign text and timers.
pub(super) fn waterlogged_entity(state: &BlockState) -> bool {
    *state.name() == SHRIEKER
        || circuit::sensor(state)
        || *state.name() == crate::chunk::CONDUIT
        || crate::chunk::statue::named(&state.name().to_string_lossy())
        || crate::chunk::Campfire::block(state)
        || crate::chunk::ChestPair::material(state).is_some()
        || *state.name() == "minecraft:ender_chest"
        || *state.name() == crate::chunk::pot::ID
        || crate::chunk::WoodenShelf::block(state)
        || crate::chunk::Sign::entity_id(&state.name().to_string_lossy()).is_some()
}

pub(super) enum ContainerEdit {
    CrafterSlot(usize, bool),
    Slots,
    TakeResult,
    PlaceRecipe,
}

/// A checked owner edit. Keep the write token alive until the new snapshots
/// and their side effects have been published, including when I/O fails.
struct PreparedEdit {
    chunk: ChunkData,
    previous: BlockState,
    revision: u64,
    partner: Option<Partner>,
    signs: signs::Detachments,
    infestation: Option<Box<crate::mobs::Mob>>,
    primed: Option<mobs::tnt::Primed>,
    bee_release: Option<hive::Release>,
    removed_beacon: Option<Arc<ChunkData>>,
    shrieker_warning: Option<i32>,
    protector: Option<([u8; 16], bool)>,
    drops: Vec<crate::drops::GroundItem>,
    points: Vec<i32>,
    origin: crate::experience::OrbOrigin,
    reply: BucketReply,
    token: Arc<()>,
}

enum Partner {
    Chest(double_chest::PartnerEdit),
    Bed(bed_pair::PartnerEdit),
    BedHead(circuit::DoorEdit, Option<(Box<ChunkData>, Arc<()>)>),
    Piston(bed_pair::PartnerEdit),
    Door(circuit::DoorEdit),
    Plant(circuit::DoorEdit),
}
impl Partner {
    /// Recheck both replaceable cells on the owner. A head across a seam
    /// needs its own write token and participates in the same save receipt.
    fn place_bed(
        chunks: &mut Chunks,
        edited: &mut ChunkData,
        bed: crate::chunk::Bed,
        registry: &RegistrySnapshot,
    ) -> io::Result<Option<Self>> {
        if bed.occupied {
            return Ok(None);
        }
        for at @ [x, y, z] in [bed.foot, bed.head] {
            let Some(loaded) = chunks.get(&ChunkPos::new(x >> 4, z >> 4)) else {
                return Ok(None);
            };
            let data = loaded.chunk.read().unwrap();
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || !data.bed_space(at)
                || !data
                    .block(x, y, z)
                    .is_some_and(|s| farming::can_replace_block(registry, s, bed.id))
            {
                return Ok(None);
            }
        }
        let [x, _, z] = bed.head;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let mut other = (key != edited.pos()).then(|| {
            let loaded = chunks.get_mut(&key).unwrap();
            let copy = Box::new((**loaded.chunk.read().unwrap()).clone());
            (copy, loaded.begin_write())
        });
        let target = other.as_mut().map_or(edited, |(data, _)| data.as_mut());
        let [_, head] = bed.states();
        let change = circuit::DoorEdit::stage(target, bed.head, head)?;
        Ok(Some(Self::BedHead(change, other)))
    }

    fn extra(&self) -> Option<&ChunkData> {
        match self {
            Self::Chest(edit) => edit.extra(),
            Self::BedHead(_, other) => other.as_ref().map(|(data, _)| data.as_ref()),
            Self::Bed(edit) | Self::Piston(edit) => edit.extra(),
            Self::Door(_) | Self::Plant(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestMode {
    View,
    TickView,
    Commit,
    FullTile,
    FullColumn(crate::queue::Priority),
    Resident,
}

impl RequestMode {
    fn owned(self, live: &TickWorld, center: ChunkPos) -> bool {
        match self {
            Self::Resident => live.owns(center),
            Self::FullColumn(_) => live.owns_full_columns(std::iter::once(center)),
            Self::FullTile => live.owns_full_columns(grid(center)),
            Self::View | Self::TickView | Self::Commit => owns_view(live, center),
        }
    }
}

#[derive(Clone, Copy)]
enum Activation {
    View {
        generate: bool,
    },
    Forced,
    Plugin {
        generate: bool,
        fresh: bool,
        priority: crate::queue::Priority,
        synchronous: bool,
    },
    Tile {
        generate: bool,
    },
}

struct Request {
    id: u64,
    queued_at: Instant,
    mode: RequestMode,
    center: ChunkPos,
    expires: Instant,
    run: Box<dyn FnOnce(&mut Chunks) + Send>,
}

const DISPATCH_CAPACITY: usize = 256;
// Keep the last 64 slots available to foreground requests.
const FULL_TILE_QUEUE_LIMIT: usize = 192;

fn dispatch_has_room(pending: &mut VecDeque<Request>, mode: RequestMode, now: Instant) -> bool {
    pending.retain(|job| now < job.expires);
    let capacity = if mode == RequestMode::FullTile {
        FULL_TILE_QUEUE_LIMIT
    } else {
        DISPATCH_CAPACITY
    };
    pending.len() < capacity
}

#[cfg(test)]
#[test]
fn dispatch_prunes_expired_and_reserves_foreground_headroom() {
    let now = Instant::now();
    let request = |id, mode, expires| Request {
        id,
        queued_at: now,
        mode,
        center: ChunkPos::new(0, 0),
        expires,
        run: Box::new(|_| {}),
    };
    let expires = now + Duration::from_secs(10);
    let mut pending = (0..FULL_TILE_QUEUE_LIMIT as u64)
        .map(|id| request(id, RequestMode::FullTile, expires))
        .collect::<VecDeque<_>>();
    pending[1].expires = now;
    pending[FULL_TILE_QUEUE_LIMIT - 1].expires = now;
    assert!(dispatch_has_room(&mut pending, RequestMode::FullTile, now));
    assert_eq!(pending.len(), FULL_TILE_QUEUE_LIMIT - 2);
    assert!(!pending.iter().any(|job| job.expires == now));
    for id in 256..258 {
        pending.push_back(request(id, RequestMode::FullTile, expires));
    }
    assert!(!dispatch_has_room(&mut pending, RequestMode::FullTile, now));
    let foreground = [
        RequestMode::View,
        RequestMode::TickView,
        RequestMode::Commit,
        RequestMode::Resident,
        RequestMode::FullColumn(crate::queue::Priority::Normal),
    ];
    for (index, mode) in foreground.into_iter().cycle().take(64).enumerate() {
        assert!(dispatch_has_room(&mut pending, mode, now));
        pending.push_back(request(258 + index as u64, mode, expires));
    }
    assert_eq!(pending.len(), DISPATCH_CAPACITY);
    for mode in foreground {
        assert!(!dispatch_has_room(&mut pending, mode, now));
    }
}

fn owns_view(live: &TickWorld, center: ChunkPos) -> bool {
    live.owns_columns(grid(center).map(|pos| {
        let level = if pos == center {
            ENTITY_TICKING_LEVEL
        } else {
            crate::ticket::FULL_CHUNK_LEVEL
        };
        (pos, level)
    }))
}

// Keep the level-31 ticket alive until the last subscriber or pearl releases it.
// A failed load also releases its ticket. Only connection threads own a
// strong reference to the window. Region workers see the subscriber group.
struct Window {
    effects: Arc<openers::Effects>,
    center: ChunkPos,
    ticket: u32,
    live: Arc<TickWorld>,
    subscribers: Arc<Subscribers>,
    visible: HashMap<ChunkPos, Published>,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self
            .live
            .remove_ticket(self.center, self.ticket, ENTITY_TICKING_LEVEL);
    }
}

impl Window {
    fn block_inbox(&self) -> (Arc<Watch>, watchers::Inbox) {
        let (tx, updates) = watchers::channel();
        let watch = Arc::new(Watch {
            updates: tx,
            overflow: AtomicBool::new(false),
        });
        {
            let mut peers = self.subscribers.0.lock().unwrap();
            peers.retain(|peer| peer.strong_count() > 0);
            peers.push(Arc::downgrade(&watch));
        }
        (watch, updates)
    }

    fn subscribe(self: Arc<Self>, biome_revision: u64) -> (View, Vec<Arc<ChunkData>>) {
        let (watch, updates) = self.block_inbox();
        // Subscribe before reading. Any update already reflected in these
        // immutable snapshots is filtered by the per-chunk revision at send.
        let center = self.center;
        let view = View {
            center,
            biome_revision,
            window: self,
            simulation: None,
            expansion: None,
            watch,
            updates,
        };
        let mut chunks = grid(center)
            .map(|pos| view.chunk(pos).unwrap())
            .collect::<Vec<_>>();
        chunks.sort_by_key(|c| {
            let p = c.pos();
            ((p.x - center.x).pow(2) + (p.z - center.z).pow(2), p.z, p.x)
        });
        (view, chunks)
    }
}

pub(super) struct View {
    pub center: ChunkPos,
    pub(super) biome_revision: u64,
    window: Arc<Window>,
    simulation: Option<(u32, u8)>,
    expansion: Option<simulation::Lease>,
    watch: Arc<Watch>,
    updates: watchers::Inbox,
}

// A player may share the same window with other players, dragon work or
// pearl tickets. Only player subscriptions expand its ticking radius.
impl Drop for View {
    fn drop(&mut self) {
        if let Some((id, level)) = self.simulation {
            let _ = self
                .window
                .live
                .remove_ticket(self.window.center, id, level);
        }
    }
}

impl View {
    /// The camera can move inside an existing subscription when the
    /// spectator rule forbids generation at the leading edge. Entity
    /// ownership follows `center`, chunk delivery follows this anchor.
    pub(in crate::play) fn anchor(&self) -> ChunkPos {
        self.window.center
    }

    pub fn chunk(&self, pos: ChunkPos) -> Option<Arc<ChunkData>> {
        Some(self.window.visible.get(&pos)?.read().unwrap().clone())
    }

    pub fn block(&self, [x, y, z]: [i32; 3]) -> Option<BlockState> {
        self.chunk(ChunkPos::new(x >> 4, z >> 4))?
            .block(x, y, z)
            .cloned()
    }

    /// Replace only the block subscription, retaining the view and its tickets.
    /// The new receiver is registered before the caller captures snapshots.
    pub(super) fn resubscribe_blocks(&mut self) -> bool {
        if !self.watch.overflow.load(Ordering::Acquire) {
            return false;
        }
        (self.watch, self.updates) = self.window.block_inbox();
        true
    }

    pub(super) fn block_changes(&self) -> impl Iterator<Item = Change> + '_ {
        self.updates.changes()
    }

    #[cfg(test)]
    pub fn changes(&self) -> io::Result<impl Iterator<Item = Change> + '_> {
        if self.watch.overflow.load(Ordering::Acquire) {
            return Err(io::Error::other("block subscription overflowed"));
        }
        Ok(self.block_changes())
    }
}

/// Use the same Overworld rules for block edits and bucket events at an
/// entity's live position. Operator membership may change during play.
#[derive(Clone)]
pub(super) struct SpawnProtection {
    center: Arc<save::WorldSpawn>,
    radius: i32,
    operators: Arc<Operators>,
}

impl SpawnProtection {
    pub(super) fn applies(&self, [x, _, z]: [i32; 3], player: [u8; 16]) -> bool {
        let [cx, _, cz] = self.center.get().pos.map(|v| v.floor() as i32);
        self.radius > 0
            && x.abs_diff(cx).max(z.abs_diff(cz)) <= self.radius as u32
            && self.operators.spawn_protection_applies(player)
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::play) struct WorldDiagnostics {
    pub dimension: &'static str,
    /// Depth of a stalled dispatch backlog, excluding normal bursts.
    pub dispatch_queue: usize,
    /// Age of the oldest live request, even during a normal burst.
    pub dispatch_oldest_ms: u64,
    pub stream_queue: usize,
    pub stream_workers: usize,
    pub gen_workers: usize,
    pub gen_fg_waiters: usize,
    pub gen_bg_waiters: usize,
    pub dirty_chunks: usize,
    pub autosave_active_ms: Option<u64>,
    pub indexed_chunks: usize,
    pub active_windows: usize,
    pub active_tiles: usize,
}

fn dispatch_stalled(depth: usize, oldest_ms: u64) -> bool {
    oldest_ms >= 2_000 || (depth >= 32 && oldest_ms >= 500)
}

#[test]
fn dispatch_backlog_ignores_bursts_and_reports_stalls() {
    for (depth, age) in [(17, 15), (64, 28), (32, 499), (31, 1_999)] {
        assert!(!dispatch_stalled(depth, age));
    }
    for (depth, age) in [(32, 500), (1, 2_000), (17, 3_569)] {
        assert!(dispatch_stalled(depth, age));
    }
}

type SulfurSwallow = (
    GameplayActor,
    i32,
    Option<crate::player_data::Item>,
    crate::player_data::Item,
);

thread_local! {
    static RESIDENT_SIMULATION: std::cell::RefCell<Option<Arc<OnceLock<mobs::Simulation>>>> =
        const { std::cell::RefCell::new(None) };
}

struct ResidentContext(Option<Arc<OnceLock<mobs::Simulation>>>);

impl ResidentContext {
    fn enter(residents: &Arc<OnceLock<mobs::Simulation>>) -> Self {
        Self(RESIDENT_SIMULATION.replace(Some(residents.clone())))
    }
}

impl Drop for ResidentContext {
    fn drop(&mut self) {
        RESIDENT_SIMULATION.set(self.0.take());
    }
}

#[derive(Clone)]
struct ResidentTick {
    simulation: Arc<OnceLock<mobs::Simulation>>,
    columns: Index,
    pathfind: Option<events::PathfindEvents>,
    slime_goal: Option<super::SlimeGoalEvents>,
}

thread_local! {
    static RESIDENT_TICK: std::cell::RefCell<Option<ResidentTick>> =
        const { std::cell::RefCell::new(None) };
}

struct ResidentTickScope(Option<ResidentTick>);

impl Drop for ResidentTickScope {
    fn drop(&mut self) {
        RESIDENT_TICK.set(self.0.take());
    }
}

impl ResidentTick {
    fn chunk(&self, pos: ChunkPos) -> Option<Arc<ChunkData>> {
        let column = self.columns.lock().unwrap().get(&pos)?.upgrade()?;
        let chunk = column.read().unwrap().clone();
        Some(chunk)
    }
}

impl WorldAccess {
    pub(crate) fn slime_goal(
        mob: &crate::mobs::Mob,
        goal: super::SlimeGoal,
    ) -> super::SlimeGoalDecision {
        use super::{SlimeGoalDecision, SlimeGoalEvent};
        let Some(tick) = RESIDENT_TICK.with_borrow(Clone::clone) else {
            return SlimeGoalDecision::Allow;
        };
        let Some(handler) = &tick.slime_goal else {
            return SlimeGoalDecision::Allow;
        };
        let (Some(owner), Some(chunk), Some(size)) = (
            tick.simulation.get().and_then(|sim| sim.owner.upgrade()),
            tick.chunk(mob.pose.chunk()),
            mob.kind.cube_size(),
        ) else {
            return SlimeGoalDecision::Cancel;
        };
        handler(SlimeGoalEvent {
            goal,
            id: mob.id,
            mob: events::HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            size,
            target: mob.brain.prey,
            chunk,
            owner,
        })
    }

    pub(crate) fn wither_rose_contact(mob: &mut crate::mobs::Mob) -> io::Result<()> {
        let Some(tick) = RESIDENT_TICK.with_borrow(Clone::clone) else {
            return Ok(());
        };
        let Some(sim) = tick.simulation.get() else {
            return Ok(());
        };
        mob.apply_wither_rose(sim.difficulty(), |mob, effect| {
            sim.mob_effect_override(mob, crate::effects::Kind::Wither, Some(effect), || {
                tick.chunk(mob.pose.chunk())
            })
        })
    }

    pub(crate) fn pathfind_allowed(
        entity: i32,
        source: &events::HitMob,
        pos @ [x, _, z]: [i32; 3],
        target: Option<i32>,
    ) -> bool {
        let Some(tick) = RESIDENT_TICK.with_borrow(Clone::clone) else {
            return true;
        };
        let Some(sim) = tick.simulation.get() else {
            return false;
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        let origin = source.pose.chunk();
        let goal = ChunkPos::new(x >> 4, z >> 4);
        let edges = sim.border.at(sim.clock.game_time()).edges(sim.border.limit);
        if !owner.owns(origin)
            || !owner.owns(goal)
            || f64::from(x) + 1. <= edges[0][0]
            || f64::from(x) >= edges[0][1]
            || f64::from(z) + 1. <= edges[1][0]
            || f64::from(z) >= edges[1][1]
        {
            return false;
        }
        let Some(handler) = &tick.pathfind else {
            return true;
        };
        let Some(chunk) = tick.chunk(origin) else {
            return false;
        };
        let mut chunks = HashMap::from([(origin, chunk)]);
        if goal != origin {
            let Some(chunk) = tick.chunk(goal) else {
                return false;
            };
            chunks.insert(goal, chunk);
        }
        handler(events::PathfindEvent {
            entity,
            source: source.clone(),
            pos,
            target,
            owner,
            chunks,
        })
    }
}

thread_local! {
    static SULFUR_SWALLOW: std::cell::RefCell<Option<SulfurSwallow>> = const { std::cell::RefCell::new(None) };
}

fn with_sulfur_swallow<T>(
    actor: GameplayActor,
    target: i32,
    old: Option<&crate::player_data::Item>,
    held: &crate::player_data::Item,
    callback: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<SulfurSwallow>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SULFUR_SWALLOW.set(self.0.take());
        }
    }
    let _restore =
        Restore(SULFUR_SWALLOW.replace(Some((actor, target, old.cloned(), held.clone()))));
    callback()
}

pub(super) struct World {
    pub function_permission_level: u8,
    pub environment: crate::config::EnvironmentSettings,
    pub command_block_permissions: crate::config::CommandBlockPermissions,
    pub send_full_position_for_hard_colliders: bool,
    pub lights: super::game::ViewLights,
    pub anti_xray: Option<Arc<super::ChunkPacketBlockControllerAntiXray>>,
    pub(super) live_anti_xray: Arc<LiveAntiXray>,
    datapacks: Arc<RwLock<DataPacks>>,
    redstone_experiments: bool,
    primary_datapacks: OnceLock<Arc<RwLock<DataPacks>>>,
    datapack_runtime: OnceLock<PackRuntime>,
    datapack_reload: Mutex<()>,
    function_wake: OnceLock<mpsc::SyncSender<()>>,
    schedule_runtime: OnceLock<Arc<super::game::command::vanilla::Runtime>>,
    biome_updates: Arc<fill::BiomeUpdates>,
    stream_worker: Mutex<Option<streaming::Worker>>,
    streaming_closed: AtomicBool,
    simulation_loader: simulation::Loader,
    pub effects: Arc<openers::Effects>,
    pub spawn_protection: Option<SpawnProtection>,
    pub border: Arc<border::Live>,
    world_spawn: Arc<save::WorldSpawn>,
    persistent_data: save::WorldPersistentData,
    uid: Option<[u8; 16]>,
    pub default_mode: Arc<Mutex<GameMode>>,
    pub force_mode: bool,
    forced: forced::Forced,
    pub(super) mount: super::dimensions::Mount,
    pub(super) weak: std::sync::OnceLock<Weak<World>>,
    compass: Arc<save::Compass>,
    pub barrel_rows: u8,
    pub disable_chest_cat_detection: bool,
    pub trading: Option<Arc<crate::trading::Trading>>,
    pub chests_can_open_with_full_block_above: bool,
    pub combat: crate::config::Combat,
    pub visuals: crate::config::Visuals,
    pub tracking: crate::config::TrackingRanges,
    pub time: Option<super::time::Time>,
    pub shared_time: bool,
    pub difficulty: Option<Arc<crate::difficulty::SavedDifficulty>>,
    pub difficulty_events: Option<super::DifficultyEvents>,
    pub events: Option<BlockEvents>,
    region_events: Option<Arc<RegionEvents>>,
    world_save_events: Option<WorldSaveEvents>,
    pub(super) container_events: Option<ContainerEvents>,
    pub(super) paper_events: super::PaperEvents,
    block_from_to_events: Option<BlockFromToEvents>,
    pub fluid_level_change_events: Option<BlockLevelEvents>,
    pub moisture_change_events: Option<BlockLevelEvents>,
    pub sponge_absorb_events: Option<SpongeAbsorbEvents>,
    pub block_damage_events: Option<BlockDamageEvents>,
    pub block_damage_abort_events: Option<BlockDamageAbortEvents>,
    pub item_lifecycle_events: Option<ItemLifecycleEvents>,
    pub player_action_events: Option<PlayerActionEvents>,
    pub entity_notice_events: Option<EntityNoticeEvents>,
    pub air_change_events: Option<AirChangeEvents>,
    pub toggle_swim_events: Option<ToggleSwimEvents>,
    pub knockback_events: Option<KnockbackEvents>,
    pub resources_reloaded_events: Option<ResourcesReloadedEvents>,

    pub break_events: Option<BreakEvents>,
    pub block_drop_events: Option<BlockDropEvents>,
    pub block_multi_place_events: Option<BlockMultiPlaceEvents>,
    pub crystal_place_events: Option<CrystalPlaceEvents>,
    pub boat_place_events: Option<BoatPlaceEvents>,
    pub item_frame_events: Option<ItemFrameEvents>,
    pub bucket_events: Option<events::BucketEvents>,
    pub sign_change_events: Option<events::SignChangeEvents>,
    pub portal_create_events: Option<events::PortalCreateEvents>,
    pub structures_locate_events: Option<StructuresLocateEvents>,
    pub dragon_egg_form_events: Option<events::DragonEggFormEvents>,
    dragon_fight: Mutex<Option<dragon::Fight>>,
    gateway_searches: Mutex<gateway::Searches>,
    nether_portal_load: Mutex<()>,
    dragon: Arc<dragon::Runtime>,
    pub lectern_events: Option<events::LecternEvents>,
    pub lectern_insert_events: Option<events::LecternInsertEvents>,
    pub block_interact_events: Option<events::BlockInteractEvents>,
    pub pick_events: Option<events::PickEvents>,
    pub shear_block_events: Option<events::ShearBlockEvents>,
    pub love_events: Option<events::LoveEvents>,
    pub ride_events: Option<events::RideEvents>,
    pub map_filled_events: Option<events::MapFilledEvents>,
    pub cauldron_events: Option<events::CauldronEvents>,
    pub registry: Option<Arc<RegistrySnapshot>>,
    pub loot: Option<Arc<crate::loot::LootTables>>,
    pub recipes: Option<Arc<crate::crafting::RecipeBook>>,
    pub maps: Option<Arc<crate::maps::MapStore>>,
    pub map_settings: crate::config::MapSettings,
    pub portal_settings: crate::config::PortalSettings,
    pub dev_commands: bool,
    pub(in crate::play) datapack_management: bool,
    pub carriers: Arc<super::game::Carriers>,
    pub map_colors: Option<Arc<crate::maps::colors::Colors>>,
    pub grindstones: Option<Arc<crate::grindstone::Grindstones>>,
    pub smithing: Option<Arc<crate::smithing::Smithing>>,
    pub stonecutters: Option<Arc<crate::stonecutter::Stonecutters>>,
    pub loom: Option<Arc<crate::loom::Patterns>>,
    pub enchant_command: crate::config::EnchantCommand,
    pub anvils: Option<Arc<crate::anvil::Anvils>>,
    pub enchanting: Option<Arc<crate::enchanting::Enchanting>>,
    pub full_chiseled_bookshelves: bool,
    requests: Arc<Mutex<VecDeque<Request>>>,
    next_request: AtomicU64,
    last_slow_dispatch: Mutex<Option<Instant>>,
    data_key: DataKey<RegionChunks>,
    chunk_stores: ChunkStores,
    pub live: Arc<TickWorld>,
    index: Index,
    ground: Arc<std::sync::OnceLock<ground::Ground>>,
    mobs: Arc<std::sync::OnceLock<mobs::Simulation>>,
    cooking: Arc<std::sync::OnceLock<cooking::Cooking>>,
    brewing: Arc<std::sync::OnceLock<brewing::Brewers>>,
    dirty: Arc<Dirty>,
    plugin_loads: Mutex<HashMap<ChunkPos, plugin_chunks::ChunkTicket>>,
    runtime_settings: std::sync::RwLock<plugin_settings::RuntimeSettings>,
    autosave_running: AtomicBool,
    sign_seams: Arc<signs::Seams>,
    next_tick_order: Arc<std::sync::atomic::AtomicI64>,
    circuit: Arc<std::sync::OnceLock<circuit::Simulation>>,
    liquid: Arc<std::sync::OnceLock<liquid::Simulation>>,
    // PortalForcer needs immutable material facts even in copies where
    // automatic fluid ticks and block physics remain disabled.
    copied_materials: Option<Arc<crate::fluids::Fluids>>,
    copied_fire_events: Option<FireEvents>,
    optimize_treasure_map_locating: bool,
    fluid_post_processing: Option<crate::config::FluidPostProcessingMode>,
    pub drop_window: Duration,
    save: dirty::Terrain,
    treasure: Arc<treasure::Treasure>,
    pub players: Arc<crate::player_data::PlayerStore>,
    pub(super) levels: Arc<[crate::level::BuiltinDimension]>,
    pub(super) disable_end_credits: bool,
    guard_severity: Arc<RwLock<GuardSeverity>>,
    pub(super) reload: Arc<reload::LiveConfig>,
    pub(super) spawn_limits: Option<Arc<super::limits::WorldLimits>>,
    distances: Option<Arc<distances::Distances>>,
    // Acquire stripes in order when crossing a file boundary. No tick
    // worker takes these locks.
    files: [FileStripe; 32],
    windows: Mutex<HashMap<ChunkPos, Weak<Window>>>,
    active_tiles: Arc<AtomicUsize>,
    next: AtomicU32,
}

#[cfg(test)]
#[test]
fn background_autosave_persists_dirty_chunks_and_deduplicates() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let world = Arc::new(world);
    world.weak.set(Arc::downgrade(&world)).unwrap();
    world.trigger_background_autosave();
    assert!(!world.autosave_running.load(Ordering::Acquire));

    let pos = ChunkPos::new(0, 0);
    let (view, _) = world.watch(pos)?;
    let dirty = world.dirty.clone();
    let expected = BlockState::new("minecraft:gold_block");
    let state = expected.clone();
    world.call(pos, move |chunks| {
        let mut chunk = crate::storage::flat_chunk(pos);
        chunk.set_block(0, 100, 0, state).unwrap();
        let loaded = chunks.get_mut(&pos).unwrap();
        loaded.replace(Arc::new(chunk));
        dirty.mark(pos, loaded);
    })?;
    assert_eq!(world.dirty.pending_count(), 1);

    let stripe_guard = world.files[stripe(pos)].lock().unwrap();
    let references = Arc::strong_count(&world);
    world.trigger_background_autosave();
    assert!(world.autosave_running.load(Ordering::Acquire));
    world.trigger_background_autosave();
    assert_eq!(Arc::strong_count(&world), references + 1);
    drop(stripe_guard);

    let deadline = Instant::now() + Duration::from_secs(10);
    while world.autosave_running.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "background save did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(world.dirty.pending_count(), 0);
    assert!(world.dirty.active_save_ms().is_none());
    let (saved, missing) = world.save.read_columns(std::iter::once(pos), None)?;
    assert!(missing.is_empty());
    assert_eq!(saved[0].data.block(0, 100, 0), Some(&expected));
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(test)]
#[test]
fn indexed_chunks_excludes_dead_entries_and_activation_prunes_them() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (view, _) = world.watch(ChunkPos::new(0, 0))?;
    let live = world.diagnostics().indexed_chunks;
    assert!(live > 0);
    {
        let mut index = world.index.lock().unwrap();
        index.reserve(5000);
        index.insert(ChunkPos::new(100, 0), Weak::new());
        assert!(index.len() < 1024);
    }
    assert_eq!(world.diagnostics().indexed_chunks, live);

    let (other, _) = world.watch(ChunkPos::new(8, 0))?;
    {
        let index = world.index.lock().unwrap();
        assert!(index.values().all(|chunk| chunk.strong_count() != 0));
        assert!(index.len() > live);
        assert!(index.capacity() <= 4096);
    }
    drop((view, other));
    executor.shutdown().unwrap();
    Ok(())
}

#[derive(Default)]
struct FileStripe(RwLock<()>);

impl FileStripe {
    fn read(&self) -> std::sync::LockResult<std::sync::RwLockReadGuard<'_, ()>> {
        self.0.read()
    }

    fn try_read(&self) -> std::sync::TryLockResult<std::sync::RwLockReadGuard<'_, ()>> {
        self.0.try_read()
    }

    // Existing edit and checkpoint transactions need exclusive access.
    fn lock(&self) -> std::sync::LockResult<std::sync::RwLockWriteGuard<'_, ()>> {
        self.0.write()
    }
}

fn reward_random() -> io::Result<crate::random::XoroshiroRandomSource> {
    let seed = getrandom::u64().map_err(|_| io::Error::other("reward randomness unavailable"))?;
    Ok(crate::random::XoroshiroRandomSource::new(seed as i64))
}

fn stripe(pos: ChunkPos) -> usize {
    ((pos.x >> 5).wrapping_mul(17).wrapping_add(pos.z >> 5) as usize) & 31
}

impl World {
    /// Count each chunk in active player or pearl windows once, excluding snapshots
    /// retained only for a pending save. Never pin a window or its ticket.
    pub(super) fn loaded_view_chunks(&self) -> Option<usize> {
        let windows = self.windows.try_lock().ok()?;
        let centers: Vec<_> = windows
            .iter()
            .filter_map(|(&center, window)| (window.strong_count() > 0).then_some(center))
            .collect();
        drop(windows);
        let chunks: std::collections::HashSet<_> = centers.into_iter().flat_map(grid).collect();
        Some(chunks.len())
    }

    pub(super) fn save_maps(&self) -> io::Result<()> {
        self.maps.as_ref().map_or(Ok(()), |maps| maps.save())
    }

    pub(super) fn copied(&self) -> bool {
        self.save.is_copy()
    }

    pub(in crate::play) fn staged_copy(&self) -> bool {
        self.copied() && !self.in_place_java()
    }

    #[cfg(test)]
    pub(super) fn open(directory: &Path, rate: TickRate) -> io::Result<(Self, Executor)> {
        Self::configured(
            directory,
            &PlaySettings {
                rate,
                ..PlaySettings::default()
            },
        )
    }

    pub(super) fn configured(
        directory: &Path,
        settings: &PlaySettings,
    ) -> io::Result<(Self, Executor)> {
        Self::start(directory, settings, Save::open(directory)?)
    }

    pub(super) fn terrain(
        directory: &Path,
        settings: &PlaySettings,
        generator: crate::generation::Generator,
    ) -> io::Result<(Self, Executor)> {
        Self::start(
            directory,
            settings,
            Save::terrain(directory, generator, None)?,
        )
    }

    pub(super) fn dedicated_terrain(
        directory: &Path,
        settings: &PlaySettings,
        generator: crate::generation::Generator,
        registry: &RegistrySnapshot,
        generate_structures: bool,
    ) -> io::Result<(Self, Executor)> {
        let save = Save::terrain(directory, generator, Some((registry, generate_structures)))?;
        Self::start(directory, settings, save)
    }

    fn start(
        directory: &Path,
        settings: &PlaySettings,
        mut save: Save,
    ) -> io::Result<(Self, Executor)> {
        let pack_root = Self::datapack_root(&save);
        let copied_root = save.root().join("world");
        let metadata_root = if save.is_copy() && save.java.is_none() {
            copied_root.as_path()
        } else {
            pack_root
        };
        let summary = if save.java.is_some() {
            crate::level::saved::LevelSummary::read(metadata_root)?
        } else {
            crate::level::saved::LevelSummary::read_datapacks(save.root(), metadata_root)?
        };
        let initial = (!save.is_copy() && save.java.is_none()
            && save.dimension_key() == crate::level::BuiltinDimension::Overworld.id())
            .then_some(settings.initial_datapacks.as_ref())
            .flatten();
        let (enabled, disabled, first_selection) = summary.initial_datapacks(initial);
        let datapacks = DataPackOverlay::discover(pack_root, enabled, disabled)?;
        let redstone_experiments =
            circuit::features::redstone_experiments(metadata_root, pack_root, &datapacks.enabled);
        let border = Arc::new(border::Live::open(&save, settings.max_world_size)?);
        let world_spawn = Arc::new(save::WorldSpawn::open(&save)?);
        let persistent_data = save::WorldPersistentData::open(&save)?;
        let forced = forced::Forced::open(&save)?;
        let compass = Arc::new(save::Compass::new(&save, &world_spawn));
        let players = if let Some(mount) = &save.java {
            crate::player_data::PlayerStore::open_java(mount.clone())?
        } else {
            crate::player_data::PlayerStore::open_disposable(directory)?
        };
        let gameplay = crate::config::GameplaySettings::load(
            settings.paper.as_deref(),
            save.root(),
            save.dimension(),
        )?;
        if let Some(generator) = save.generator() {
            generator.set_flat_bedrock(gameplay.environment.flat_bedrock);
        }
        let treasure = Arc::new(treasure::Treasure::open(save.root(), &save)?);
        treasure.configure(gameplay.lootables);
        let effects = Arc::new(openers::Effects::new()?);
        let mut scheduler = Scheduler::default();
        let rate = settings.rate;
        scheduler.set_rate(rate);
        scheduler.set_overloaded_log_millis(settings.overloaded_log_millis)?;
        let chunk_stores = ChunkStores::default();
        let key = Chunks::key(chunk_stores.clone());
        let data_key = key.clone();
        // Folia keeps the fast random stream on RegionizedWorldData. A new
        // child receives its own stream and the merge destination keeps its own.
        let farm_key = DataKey::new(|_| None, |_, _, _| {}, |_, _| {});
        // RegionizedWorldData.redstoneTime starts at one. A split copies
        // the clock to all children and a merge keeps the destination time.
        let redstone_key = DataKey::new(
            |_| 1i64,
            |_, _, _| {},
            |time, children| {
                for (_, clock) in children.iter_mut() {
                    *clock = time;
                }
            },
        );
        let tick_key = level_ticks::TickIndex::key();
        let fluid_key = level_ticks::TickIndex::key();
        let requests = Arc::new(Mutex::new(VecDeque::<Request>::new()));
        let queue = requests.clone();
        let ground = Arc::new(std::sync::OnceLock::<ground::Ground>::new());
        let items = ground.clone();
        let mobs = Arc::new(std::sync::OnceLock::<mobs::Simulation>::new());
        let residents = mobs.clone();
        let dragon = Arc::new(dragon::Runtime::default());
        let battle = dragon.clone();
        let cooking = Arc::new(std::sync::OnceLock::<cooking::Cooking>::new());
        let ovens = cooking.clone();
        let brewing = Arc::new(std::sync::OnceLock::<brewing::Brewers>::new());
        let stands = brewing.clone();
        let liquid = Arc::new(std::sync::OnceLock::<liquid::Simulation>::new());
        let flows = liquid.clone();
        let circuit = Arc::new(std::sync::OnceLock::<circuit::Simulation>::new());
        let circuits = circuit.clone();
        let dirty = Arc::new(Dirty::default());
        let pending_chunks = dirty.clone();
        let retired = level_ticks::Retired::default();
        let sign_seams = Arc::new(signs::Seams::open(&save)?);
        let deferred_signs = sign_seams.clone();
        let index = Index::default();
        let published = index.clone();
        let resident_tick = ResidentTick {
            simulation: residents.clone(),
            columns: index.clone(),
            pathfind: settings.pathfind_events.clone(),
            slime_goal: settings.paper_events.slime_goal.clone(),
        };
        let executor = Executor::start_with_tuning(
            scheduler,
            NonZeroUsize::new(3).unwrap(),
            NonZeroUsize::new(1024).unwrap(),
            settings.scheduler_policy,
            settings.affinity_tuning.clone(),
            move |tick, live, mut data| {
                let _residents = ResidentContext::enter(&residents);
                let phases = live.tick_phase_tracker();
                let mut phase_start = Instant::now();
                let clock = data.get_or_create(&redstone_key);
                if tick.runs_game_elements {
                    *clock = clock.wrapping_add(1);
                }
                let redstone_time = *clock;
                let mut farm_random = data.get_or_create(&farm_key).take();
                let mut tick_index = std::mem::take(data.get_or_create(&tick_key));
                let mut fluid_index = std::mem::take(data.get_or_create(&fluid_key));
                let mut storage = data.get_or_create(&key).lock();
                let chunks = &mut *storage;
                let _publication = pending_chunks.publication();
                let readiness = if tick.runs_game_elements {
                    let lists = &mut chunks.tick_lists;
                    lists.clear();
                    let visible = &chunks.visible;
                    let circuits_enabled = circuits.get().is_some();
                    let fluids_enabled = flows.get().is_some();
                    let scope = live.tick_columns(
                        tick.region,
                        visible.iter().map(|(&pos, value)| (pos, value)),
                        |key, loaded, status, activation| {
                            let clock = loaded.writing.strong_count() != 0
                                || loaded.editable
                                    && (circuits_enabled && loaded.circuit.needs_clock(activation)
                                        || fluids_enabled
                                            && loaded
                                                .liquid
                                                .as_ref()
                                                .is_none_or(liquid::Queue::needs_clock));
                            lists.record(key, status, clock);
                        },
                    );
                    lists.ready = scope.is_some();
                    scope
                } else {
                    None
                };
                crate::scheduler::trace::mark("tick_columns");
                let mut unloaded = Vec::new();
                if tick.runs_game_elements {
                    for &key in chunks.ticking_keys().iter() {
                        let value = chunks.visible.get_mut(&key).unwrap();
                        if value.gateways.needs_tick() {
                            value.tick_gateways(key, live, &pending_chunks);
                        }
                    }
                }
                chunks.retain_views(live, &published, &retired, |&key, value| {
                    if tick.runs_game_elements && !value.lids.is_empty() {
                        value.recheck_lids(key, live);
                    }
                    if !value.barrels.is_empty()
                        && let Err(error) = value.recheck_barrels(key, &pending_chunks)
                    {
                        eprintln!("Barrel recheck failed with {error}");
                        live.request_stop();
                    }
                    value.watchers.retain(|watch| watch.strong_count() > 0);
                    let retained = !value.watchers.is_empty()
                        || value.chunk.simulating.load(Ordering::Acquire);
                    if !retained {
                        // Dormant holders retain tick queues only. A lid's
                        // transient shape cannot outlive the loaded instance.
                        value.lids.clear();
                        if let Some(events) = &value.events
                            && events.lifecycle.is_some()
                        {
                            unloaded.push((key, events.clone(), value.editable));
                        }
                    }
                    retained
                });
                for (key, events, save) in unloaded {
                    events.chunk(key, false, save);
                }
                crate::scheduler::trace::mark("retain_views");
                if tick.runs_game_elements
                    && let Some(ground) = items.get()
                {
                    // Both queues share this tick's clock. Newly scheduled
                    // water must keep its full delay even when a block
                    // callback requests it just before fluid dispatch.
                    let mut scheduled = || -> io::Result<()> {
                        let flow = flows.get();
                        if let Some(flow) = flow {
                            flow.tick_posts(live, chunks, ground)?;
                        }
                        crate::scheduler::trace::mark("flow_posts");
                        let fluids = flow.map(|f| f.begin_tick(chunks, live)).transpose()?;
                        crate::scheduler::trace::mark("flow_begin");
                        if let Some(power) = circuits.get() {
                            power.tick(
                                chunks,
                                live,
                                ground,
                                &mut tick_index,
                                residents.get().map(|sim| farming::Scheduled { sim, flow }),
                            )?;
                        }
                        crate::scheduler::trace::mark("power");
                        if let Some((flow, ready)) = flow.zip(fluids) {
                            flow.tick(chunks, ground, ready, &mut fluid_index)?;
                        }
                        crate::scheduler::trace::mark("flow");
                        deferred_signs.tick(
                            chunks,
                            live,
                            ground,
                            &pending_chunks,
                            flow,
                            circuits.get(),
                        )
                    };
                    if let Err(error) = scheduled() {
                        eprintln!("Scheduled block or fluid tick failed with {error}");
                        live.request_stop();
                        return;
                    }
                }
                crate::scheduler::trace::mark("signs");
                if tick.runs_game_elements
                    && let (Some(sim), Some(ground)) = (residents.get(), items.get())
                    && let Err(error) = sim
                        .tick_raids(chunks, live, redstone_time)
                        .and_then(|()| {
                            crate::scheduler::trace::mark("raids");
                            sim.tick_natural_spawns(chunks, live, redstone_time, &mut farm_random)
                        })
                        .and_then(|()| {
                            crate::scheduler::trace::mark("natural");
                            if live.has_players(tick.region) {
                                sim.tick_phantom_spawner(chunks, live)?;
                                sim.tick_patrol_spawner(chunks, live)?;
                                sim.tick_cat_spawner(chunks, live)?;
                                sim.tick_siege(chunks, live)?;
                                sim.tick_trader_spawner(chunks, live)?;
                            }
                            crate::scheduler::trace::mark("spawners_misc");
                            farming::tick(sim, chunks, live, ground, flows.get(), &mut farm_random)
                        })
                        .inspect(|_| crate::scheduler::trace::mark("farming_tick"))
                        .and_then(|()| match circuits.get() {
                            Some(power) => power.piston_events(chunks, live, sim, ground),
                            None => Ok(()),
                        })
                {
                    eprintln!("Natural spawning or random block ticking failed with {error}");
                    live.request_stop();
                    return;
                }
                crate::scheduler::trace::mark("piston_events");
                phases.finish_phase(TickPhase::Chunks, &mut phase_start);
                if tick.runs_game_elements
                    && let Some(ground) = items.get()
                    && let Err(error) = ground.tick(
                        chunks,
                        live,
                        flows.get().map(|s| s.tables.as_ref()),
                        residents.get(),
                    )
                {
                    eprintln!("Item simulation stopped after an error: {error}");
                    live.request_stop();
                    return;
                }
                crate::scheduler::trace::mark("ground_tick");
                if tick.runs_game_elements
                    && let (Some(mobs), Some(ground)) = (residents.get(), items.get())
                    && let Err(error) = mobs
                        .tick_bullets(chunks, live, ground)
                        .and_then(|()| mobs.tick_eyes(chunks, live, ground))
                        .and_then(|()| mobs.tick_fangs(chunks, live, ground))
                        .inspect(|_| crate::scheduler::trace::mark("projectiles"))
                        .and_then(|()| {
                            let _scope =
                                ResidentTickScope(RESIDENT_TICK.replace(Some(resident_tick.clone())));
                            mobs.tick(chunks, live, ground, flows.get())
                        })
                        .inspect(|_| crate::scheduler::trace::mark("boats"))
                        .and_then(|()| mobs.tick_frames(chunks, live, ground))
                        .and_then(|()| mobs.tick_cushions(chunks, live, ground))
                        .and_then(|()| mobs.tick_paintings(chunks, live, ground))
                        .and_then(|()| mobs.tick_falling(chunks, live, ground, flows.get()))
                        .and_then(|()| mobs.tick_tnt(chunks, live, ground, flows.get()))
                        .and_then(|()| mobs.tick_lightning(chunks, live, ground, flows.get()))
                        .and_then(|()| mobs.tick_crystals(chunks, live, ground, flows.get()))
                        .and_then(|()| mobs.tick_clouds(chunks, live, ground))
                        .and_then(|()| mobs.tick_shots(chunks, live, ground, flows.get()))
                        .and_then(|()| mobs.tick_ominous(chunks, live))
                        .inspect(|_| crate::scheduler::trace::mark("frames_to_ominous"))
                        .and_then(|()| mobs.tick_hives(chunks, live))
                        .inspect(|_| crate::scheduler::trace::mark("hives"))
                        .and_then(|()| mobs.tick_hearts(chunks, live, ground, flows.get()))
                        .and_then(|()| {
                            farming::tick_catalysts(
                                mobs,
                                chunks,
                                live,
                                ground,
                                flows.get(),
                                circuits.get(),
                            )
                        })
                        .inspect(|_| crate::scheduler::trace::mark("hearts_catalysts"))
                        .and_then(|()| mobs.tick_vaults(chunks, live, ground))
                        .inspect(|_| crate::scheduler::trace::mark("vaults"))
                        .and_then(|()| mobs.tick_spawners(chunks, live, ground))
                        .inspect(|_| crate::scheduler::trace::mark("spawners"))
                        .and_then(|()| match circuits.get() {
                            Some(power) => power
                                .pressure_plates(chunks, live, mobs, ground)
                                .inspect(|_| crate::scheduler::trace::mark("pressure_plates"))
                                .and_then(|()| power.tick_sensors(chunks, live, mobs, ground))
                                .and_then(|()| {
                                    beacons::tick(power, chunks, live, mobs, ground, redstone_time)
                                }),
                            None => Ok(()),
                        })
                        .inspect(|_| crate::scheduler::trace::mark("sensors_beacons"))
                        .and_then(|()| battle.tick(chunks, live, mobs, ground, flows.get()))
                        .and_then(|()| match circuits.get() {
                            Some(power) => {
                                power.piston_motion(chunks, live, mobs, ground, redstone_time)
                            }
                            None => Ok(()),
                        })
                {
                    eprintln!("Mob simulation stopped after an error: {error}");
                    live.request_stop();
                    return;
                }
                crate::scheduler::trace::mark("dragon_piston");
                phases.finish_phase(TickPhase::Entities, &mut phase_start);
                if tick.runs_game_elements
                    && let (Some(furnaces), Some(ground)) = (ovens.get(), items.get())
                    && let Err(error) = furnaces.tick(chunks, live, ground)
                {
                    eprintln!("Furnace simulation failed with {error}");
                    live.request_stop();
                    return;
                }
                if tick.runs_game_elements
                    && let (Some(brewers), Some(ground)) = (stands.get(), items.get())
                    && let Err(error) = brewers.tick(chunks, live, ground)
                {
                    eprintln!("Brewing simulation failed with {error}");
                    live.request_stop();
                    return;
                }
                if tick.runs_game_elements
                    && let Some(ground) = items.get()
                    && let Some(mobs) = residents.get()
                    && let Err(error) = campfire::tick(mobs, chunks, live, ground, circuits.get())
                {
                    eprintln!("Campfire simulation failed with {error}");
                    live.request_stop();
                    return;
                }
                if tick.runs_game_elements
                    && let Some(ground) = items.get()
                    && let Some(mobs) = residents.get()
                    && let Err(error) = jukebox::tick(mobs, chunks, live, ground, circuits.get())
                {
                    eprintln!("Jukebox simulation failed with {error}");
                    live.request_stop();
                    return;
                }
                if tick.runs_game_elements
                    && let Some(ground) = items.get()
                    && let Err(error) = (hoppers::Context {
                        registry: &ground.registry,
                        barrel_rows: ground.barrel_rows,
                        furnaces: ovens.get().map(|c| c.tables.as_ref()),
                        brewing: stands.get().map(|b| b.tables.as_ref()),
                        events: residents.get().and_then(|sim| {
                            Some((sim.inventory_move_events.as_ref()?, &sim.owner))
                        }),
                        pickup_events: residents.get().and_then(|sim| {
                            Some((sim.inventory_pickup_events.as_ref()?, &sim.owner))
                        }),
                    })
                    .tick(
                        chunks,
                        live,
                        ground,
                        &pending_chunks,
                        residents.get(),
                    )
                {
                    eprintln!("Hopper simulation failed with {error}");
                    live.request_stop();
                    return;
                }
                if tick.runs_game_elements
                    && let (Some(power), Some(ground)) = (circuits.get(), items.get())
                    && let Err(error) = power.flush_container_changes(chunks, ground)
                {
                    eprintln!("Container signal update failed with {error}");
                    live.request_stop();
                    return;
                }
                crate::scheduler::trace::mark("block_entities");
                phases.finish_phase(TickPhase::BlockEntities, &mut phase_start);
                chunks.tick_lists.ready = false;
                drop(readiness);
                let mut due = Vec::new();
                let mut pending = queue.lock().unwrap();
                for _ in 0..pending.len() {
                    let job = pending.pop_front().unwrap();
                    if Instant::now() >= job.expires {
                        continue;
                    }
                    if job.mode.owned(live, job.center) {
                        due.push(job);
                    } else {
                        pending.push_back(job);
                    }
                }
                // An event may enter Java. Keep the queue available for other
                // regions while this owner services its detached requests.
                drop(pending);
                // An edit can retain a chunk snapshot across disk I/O. Put
                // simulation requests in that snapshot before it leaves the
                // owner, or a later commit could overwrite a pending tick.
                if !due.is_empty()
                    && let (Some(power), Some(sim), Some(ground)) =
                        (circuits.get(), residents.get(), items.get())
                    && let Err(error) =
                        farming::flush_scheduled(chunks, power, sim, ground, flows.get())
                {
                    eprintln!("Block scheduling failed with {error}");
                    live.request_stop();
                    return;
                }
                crate::scheduler::trace::mark("pending_select");
                for job in due {
                    if Instant::now() < job.expires {
                        (job.run)(chunks);
                    }
                }
                crate::scheduler::trace::mark("pending_jobs");
                if let (Some(power), Some(sim), Some(ground)) =
                    (circuits.get(), residents.get(), items.get())
                    && let Err(error) =
                        farming::flush_scheduled(chunks, power, sim, ground, flows.get())
                {
                    eprintln!("Block scheduling failed with {error}");
                    live.request_stop();
                }
                crate::scheduler::trace::mark("flush_scheduled");
                drop(storage);
                *data.get_or_create(&tick_key) = tick_index;
                *data.get_or_create(&fluid_key) = fluid_index;
                *data.get_or_create(&farm_key) = farm_random;
                phases.finish_phase(TickPhase::Tasks, &mut phase_start);
            },
            |_, _| {},
        )?;
        let live = executor.handle();
        let mut packs = DataPacks::new(
            datapacks,
            disabled.iter().map(|id| crate::datapack::pack_id(id)).collect(),
            None,
        );
        packs.save_initial_selection = first_selection;
        let datapacks = Arc::new(RwLock::new(packs));
        if let Some(events) = &settings.paper_events.loot_generate {
            treasure.install_loot_event(&live, &datapacks, events.clone());
        }
        live.enable_region_reports();
        let residents = Arc::downgrade(&mobs);
        let items = Arc::downgrade(&ground);
        let visible = Arc::downgrade(&index);
        let _ = live.entity_counts.set(Box::new(move || {
            let mut counts = HashMap::new();
            if let Some(mobs) = residents.upgrade()
                && let Some(sim) = mobs.get()
            {
                sim.entity_counts(&mut counts);
            }
            if let Some(items) = items.upgrade()
                && let Some(ground) = items.get()
            {
                ground.entity_counts(&mut counts);
            }
            // Saved groups can outlive their last active publication.
            if let Some(index) = visible.upgrade() {
                let index = index.lock().unwrap();
                counts.retain(|pos, count| {
                    *count != 0 && index.get(pos).is_some_and(|weak| weak.strong_count() > 0)
                });
            }
            counts
        }));
        save.track_phases(live.phases.clone());
        Ok((
            Self {
                index,
                lights: Default::default(),
                anti_xray: None,
                live_anti_xray: Default::default(),
                datapacks,
                redstone_experiments,
                primary_datapacks: OnceLock::new(),
                datapack_runtime: OnceLock::new(),
                datapack_reload: Mutex::new(()),
                function_wake: OnceLock::new(),
                schedule_runtime: OnceLock::new(),
                function_permission_level: settings.function_permission_level,
                environment: gameplay.environment,
                command_block_permissions: gameplay.command_blocks,
                send_full_position_for_hard_colliders: settings
                    .paper
                    .as_ref()
                    .and_then(|paper| {
                        paper
                            .global
                            .loaded
                            .document
                            .get(&["collisions", "send-full-pos-for-hard-colliding-entities"])
                    })
                    .and_then(|value| value.as_bool())
                    .unwrap_or(true),
                biome_updates: Default::default(),
                stream_worker: Default::default(),
                streaming_closed: AtomicBool::new(false),
                simulation_loader: Default::default(),
                effects,
                spawn_protection: None,
                compass,
                world_spawn,
                persistent_data,
                uid: None,
                default_mode: Arc::new(Mutex::new(settings.default_mode)),
                force_mode: settings.force_mode,
                border,
                forced,
                mount: Default::default(),
                weak: Default::default(),
                ground: ground.clone(),
                mobs,
                cooking,
                brewing,
                dirty: dirty.clone(),
                plugin_loads: Mutex::default(),
                runtime_settings: std::sync::RwLock::new(plugin_settings::RuntimeSettings::new(gameplay.environment)),
                autosave_running: AtomicBool::new(false),
                sign_seams,
                next_tick_order: Default::default(),
                circuit,
                liquid,
                copied_materials: settings.fluids.as_ref().filter(|_| save.is_copy()).cloned(),
                copied_fire_events: settings
                    .fire_events
                    .as_ref()
                    .filter(|_| save.is_copy())
                    .cloned(),
                optimize_treasure_map_locating: settings.optimize_treasure_map_locating,
                fluid_post_processing: save
                    .generator()
                    .is_some_and(|_| !save.is_copy() || save.in_place_java())
                    .then_some(settings.fluid_post_processing_algorithm),
                drop_window: Duration::from_nanos(rate.interval_ns() as u64),
                time: None,
                shared_time: false,
                difficulty: None,
                difficulty_events: None,
                events: None,
                region_events: RegionEvents::new(save.dimension(), settings),
                world_save_events: settings.world_save_events.clone(),
                container_events: settings.container_events.clone(),
                paper_events: settings.paper_events.clone(),
                block_from_to_events: settings.block_from_to_events.clone(),
                fluid_level_change_events: settings.fluid_level_change_events.clone(),
                moisture_change_events: settings.moisture_change_events.clone(),
                sponge_absorb_events: settings.sponge_absorb_events.clone(),
                block_damage_events: settings.block_damage_events.clone(),
                block_damage_abort_events: settings.block_damage_abort_events.clone(),
                item_lifecycle_events: settings.item_lifecycle_events.clone(),
                player_action_events: settings.player_action_events.clone(),
                entity_notice_events: settings.entity_notice_events.clone(),
                air_change_events: settings.air_change_events.clone(),
                toggle_swim_events: settings.toggle_swim_events.clone(),
                knockback_events: settings.knockback_events.clone(),
                resources_reloaded_events: settings.resources_reloaded_events.clone(),

                break_events: None,
                block_drop_events: None,
                block_multi_place_events: None,
                crystal_place_events: None,
                boat_place_events: None,
                item_frame_events: None,
                bucket_events: None,
                sign_change_events: None,
                portal_create_events: None,
                structures_locate_events: None,
                dragon_egg_form_events: None,
                dragon_fight: Mutex::default(),
                gateway_searches: Mutex::default(),
                nether_portal_load: Mutex::default(),
                dragon,
                lectern_events: None,
                lectern_insert_events: None,
                block_interact_events: None,
                pick_events: None,
                shear_block_events: None,
                love_events: None,
                ride_events: None,
                map_filled_events: None,
                cauldron_events: None,
                registry: None,
                loot: None,
                recipes: None,
                maps: None,
                carriers: Default::default(),
                map_colors: None,
                map_settings: Default::default(),
                portal_settings: Default::default(),
                dev_commands: settings.dev_commands,
                datapack_management: settings.datapack_management,
                grindstones: None,
                smithing: None,
                stonecutters: None,
                loom: None,
                enchant_command: Default::default(),
                anvils: None,
                enchanting: None,
                full_chiseled_bookshelves: false,
                requests,
                next_request: AtomicU64::new(0),
                last_slow_dispatch: Mutex::new(None),
                data_key,
                chunk_stores,
                players: Arc::new(players),
                treasure,
                levels: Arc::from([save.dimension()]),
                disable_end_credits: false,
                guard_severity: Arc::new(RwLock::new(settings.guard_severity)),
                reload: Arc::default(),
                distances: None,
                spawn_limits: None,
                save: dirty::Terrain::new(save, ground, dirty),
                live,
                files: Default::default(),
                barrel_rows: 3,
                disable_chest_cat_detection: false,
                trading: None,
                chests_can_open_with_full_block_above: false,
                combat: Default::default(),
                visuals: Default::default(),
                tracking: settings
                    .tracking
                    .scaled(settings.entity_broadcast_range_percentage),
                windows: Default::default(),
                active_tiles: Default::default(),
                next: AtomicU32::new(1),
            },
            executor,
        ))
    }

    pub(super) fn configure_gameplay(&mut self, settings: crate::config::GameplaySettings) {
        if let Some(generator) = self.save.generator() {
            generator.set_flat_bedrock(settings.environment.flat_bedrock);
        }
        self.environment = settings.environment;
        self.command_block_permissions = settings.command_blocks;
        self.treasure.configure(settings.lootables);
    }

    pub(super) fn install_engine_events(&mut self, settings: &PlaySettings) {
        self.region_events = RegionEvents::new(self.dimension(), settings);
        self.world_save_events = settings.world_save_events.clone();
        self.container_events = settings.container_events.clone();
        self.block_from_to_events = settings.block_from_to_events.clone();
        self.fluid_level_change_events = settings.fluid_level_change_events.clone();
        self.moisture_change_events = settings.moisture_change_events.clone();
        self.sponge_absorb_events = settings.sponge_absorb_events.clone();
        self.block_damage_events = settings.block_damage_events.clone();
        self.block_damage_abort_events = settings.block_damage_abort_events.clone();
        self.item_lifecycle_events = settings.item_lifecycle_events.clone();
        self.player_action_events = settings.player_action_events.clone();
        self.entity_notice_events = settings.entity_notice_events.clone();
        self.air_change_events = settings.air_change_events.clone();
        self.toggle_swim_events = settings.toggle_swim_events.clone();
        self.knockback_events = settings.knockback_events.clone();
        self.resources_reloaded_events = settings.resources_reloaded_events.clone();
    }

    pub fn access(&self) -> WorldAccess {
        WorldAccess {
            world: self.weak.get().cloned().unwrap_or_default(),
            border: Arc::downgrade(&self.border),
            spawn: Arc::downgrade(&self.world_spawn),
            compass: Arc::downgrade(&self.compass),
            copied: self.save.is_copy(),
            barrel_rows: self.barrel_rows,
            seed: self.seed(),
            uid: self.uid.or_else(|| self.save.uid()),
            dimension: self.dimension(),
            shared_time: self.shared_time,
            spawn_limits: self.spawn_limits.clone(),
            distances: self.distances.clone(),
            anti_xray: self.live_anti_xray.clone(),
            datapacks: self
                .primary_datapacks
                .get()
                .unwrap_or(&self.datapacks)
                .clone(),
            live: self.live.clone(),
            guard_severity: self.guard_severity.clone(),
            index: self.index.clone(),
            chunk_stores: self.chunk_stores.clone(),
            dirty: Arc::downgrade(&self.dirty),
            mobs: Arc::downgrade(&self.mobs),
            ground: Arc::downgrade(&self.ground),
            liquid: Arc::downgrade(&self.liquid),
            circuit: Arc::downgrade(&self.circuit),
        }
    }

    pub(super) fn current_anti_xray(&self) -> Option<Arc<ChunkPacketBlockControllerAntiXray>> {
        self.live_anti_xray.get()
    }

    pub(super) fn terrain_snapshots(&self, center: ChunkPos) -> io::Result<Vec<Arc<ChunkData>>> {
        let index = self.index.lock().unwrap();
        grid(center)
            .map(|pos| {
                let snapshot = index
                    .get(&pos)
                    .and_then(Weak::upgrade)
                    .ok_or_else(|| invalid("leased terrain snapshot is unavailable"))?;
                let chunk = snapshot.read().unwrap().clone();
                Ok(chunk)
            })
            .collect()
    }

    fn current_datapacks(&self) -> &Arc<RwLock<DataPacks>> {
        self.primary_datapacks.get().unwrap_or(&self.datapacks)
    }

    fn live_pack_table<T: Send + Sync + 'static>(
        &self,
        select: impl Fn(&PackTables) -> Option<Arc<T>> + Send + Sync + 'static,
    ) -> ActivePackTable<T> {
        let packs = Arc::downgrade(self.current_datapacks());
        ActivePackTable(Arc::new(move || {
            select(&packs.upgrade()?.read().unwrap().tables)
        }))
    }

    pub(super) fn active_recipes(&self) -> Arc<RecipeTables> {
        let packs = self.current_datapacks().read().unwrap();
        if packs.client.is_some() {
            return packs.tables.recipes.clone();
        }
        Arc::new(RecipeTables {
            crafting: self.recipes.clone(),
            cooking: self.furnaces().cloned(),
            brewing: self.brewing().cloned(),
            stonecutting: self.stonecutters.clone(),
            smithing: self.smithing.clone(),
            registry: self.registry.clone(),
        })
    }

    pub(super) fn live_recipes(&self) -> ActivePackTable<RecipeTables> {
        self.live_pack_table(|tables| tables.recipes.registry.as_ref().map(|_| tables.recipes.clone()))
    }

    fn active_trading(&self) -> Option<Arc<crate::trading::Trading>> {
        self.current_datapacks()
            .read()
            .unwrap()
            .tables
            .trading
            .clone()
            .or_else(|| self.trading.clone())
    }

    pub(super) fn active_advancements(&self) -> Option<Arc<crate::advancements::Advancements>> {
        self.current_datapacks()
            .read()
            .unwrap()
            .tables
            .advancements
            .clone()
    }

    pub(super) fn roll_datapack_loot(
        &self,
        id: &str,
    ) -> Option<io::Result<Vec<crate::player_data::Item>>> {
        let tables = self
            .current_datapacks()
            .read()
            .unwrap()
            .tables
            .loot
            .clone()?;
        let registry = self.registry.as_deref()?;
        if !tables.contains_datapack_table(id) {
            return None;
        }
        let mut random = match reward_random() {
            Ok(random) => random,
            Err(error) => return Some(Err(error)),
        };
        tables.roll_datapack(id, registry, &mut random)
    }

    /// Share the function worker's `/schedule` queue with console and command blocks.
    pub(super) fn bind_schedule_runtime(
        &self,
        runtime: &Arc<super::game::command::vanilla::Runtime>,
    ) {
        let _ = self.schedule_runtime.set(runtime.clone());
    }

    pub(super) fn schedule_runtime(&self) -> Option<&Arc<super::game::command::vanilla::Runtime>> {
        self.schedule_runtime.get()
    }

    pub(super) fn attach_function_worker(&self, wake: mpsc::SyncSender<()>) {
        let _ = self.function_wake.set(wake);
    }

    pub(super) fn function_work(&self) -> (Arc<Library>, VecDeque<Arc<Library>>) {
        let mut packs = self.current_datapacks().write().unwrap();
        (
            packs.functions.clone(),
            std::mem::take(&mut packs.function_loads),
        )
    }

    /// A loaded `item_modifier` definition in the form the item command decodes.
    pub(super) fn item_modifier(&self, id: &str) -> Option<crate::nbt::Tag> {
        let packs = self.current_datapacks().read().unwrap();
        crate::commands::item::modifier_tag(
            packs.overlay.resource_json("minecraft:item_modifier", id)?,
        )
    }

    pub(super) fn function_library(&self) -> Arc<Library> {
        self.current_datapacks().read().unwrap().functions.clone()
    }

    pub(super) fn datapack_list(&self) -> String {
        self.datapacks.read().unwrap().summary.clone()
    }

    pub(super) fn enabled_datapacks(&self) -> Vec<String> {
        self.datapacks.read().unwrap().selection.enabled.clone()
    }

    pub(super) fn pack_selection(&self) -> io::Result<PackSelection> {
        let mut selection = self.datapacks.read().unwrap().selection.clone();
        selection.available =
            crate::datapack::available_packs(Self::datapack_root(&self.save), &selection.enabled)?;
        Ok(selection)
    }

    fn datapack_root(save: &Save) -> &Path {
        save.java
            .as_ref()
            .map_or_else(|| save.root(), |mount| mount.primary_path())
    }

    pub(super) fn inherit_datapacks(&self, primary: &World) {
        let _ = self.primary_datapacks.set(primary.datapacks.clone());
        if primary.redstone_experiments
            && let Some(sim) = self.circuit.get()
        {
            sim.enable_redstone_experiments();
        }
    }

    pub(super) fn configure_datapacks(
        &self,
        base: Arc<RegistrySnapshot>,
        settings: &mut PlaySettings,
    ) -> io::Result<Arc<RegistrySnapshot>> {
        let runtime = PackRuntime {
            recipe_predicate: settings.paper_events.recipe_predicate.clone(),
            tables: PackTables {
                recipes: Arc::new(RecipeTables {
                    crafting: settings.recipes.clone(),
                    cooking: settings.furnaces.clone(),
                    brewing: settings.brewing.clone(),
                    smithing: settings.smithing.clone(),
                    stonecutting: settings.stonecutters.clone(),
                    registry: None,
                }),
                loot: settings.loot.clone(),
                advancements: settings.advancements.clone(),
                ..PackTables::default()
            },
            disabled_advancements: settings.statistics.disabled_advancements.clone(),
            base,
            brand: settings.brand.clone(),
            threshold: settings.threshold,
        };
        let mut packs = self.datapacks.write().unwrap();
        let configuration =
            runtime.configuration(packs.selection.enabled.len() > 1, &packs.overlay)?;
        let registry = configuration.registry.clone();
        packs.tables =
            runtime.gameplay(&packs.overlay, &registry, packs.selection.enabled.len() > 1)?;
        settings.recipes = packs.tables.recipes.crafting.clone().map(|mut book| {
            Arc::make_mut(&mut book)
                .attach_datapacks(self.live_pack_table(|tables| tables.recipes.crafting.clone()));
            book
        });
        settings.furnaces = packs.tables.recipes.cooking.clone().map(|mut book| {
            Arc::make_mut(&mut book)
                .attach_datapacks(self.live_pack_table(|tables| tables.recipes.cooking.clone()));
            book
        });
        settings.brewing = packs.tables.recipes.brewing.clone().map(|mut table| {
            Arc::make_mut(&mut table).attach_datapacks(self.live_pack_table(|tables| tables.recipes.brewing.clone()));
            table
        });
        settings.loot = packs.tables.loot.clone().map(|mut table| {
            Arc::make_mut(&mut table)
                .attach_datapacks(self.live_pack_table(|tables| tables.loot.clone()));
            table
        });
        settings.smithing = packs.tables.recipes.smithing.clone();
        settings.stonecutters = packs.tables.recipes.stonecutting.clone();
        settings.advancements = packs.tables.advancements.clone();
        packs.functions = Arc::new(Library::from_datapacks(&packs.overlay, registry.clone()));
        if packs.save_initial_selection {
            crate::level::saved::LevelSummary::write_datapacks(
                self.save.root(), &packs.selection.enabled, &packs.selection.disabled, || {},
            )?;
            packs.save_initial_selection = false;
        }
        packs.client = Some(configuration);
        let _ = self.datapack_runtime.set(runtime);
        Ok(registry)
    }

    pub(super) fn datapack_configuration(&self) -> io::Result<Arc<PackConfiguration>> {
        self.datapacks
            .read()
            .unwrap()
            .client
            .clone()
            .ok_or_else(|| invalid("world data pack configuration unavailable"))
    }

    pub(super) fn reload_datapacks(
        &self,
        edit: impl FnOnce(&mut PackSelection) -> io::Result<Option<String>>,
    ) -> io::Result<String> {
        self.reload_datapacks_with_cause(ReloadCause::Command, edit)
    }

    fn reload_datapacks_with_cause(
        &self,
        cause: ReloadCause,
        edit: impl FnOnce(&mut PackSelection) -> io::Result<Option<String>>,
    ) -> io::Result<String> {
        let _reload = self.datapack_reload.lock().unwrap();
        let mut selection = self.pack_selection()?;
        let required = edit(&mut selection)?;
        let load = DataPackOverlay::discover(
            Self::datapack_root(&self.save),
            &selection.enabled,
            &selection.disabled,
        )?;
        load.ensure_atomic()?;
        if let Some(id) = required
            && !load.enabled.contains(&id)
        {
            return Err(io::Error::other(format!(
                "Could not enable {id:?}\n{}",
                load.summary()
            )));
        }
        let summary = self.replace_datapacks(load, selection.disabled)?;
        drop(_reload);
        if let Some(handler) = &self.resources_reloaded_events {
            handler(cause);
        }
        Ok(summary)
    }

    fn replace_datapacks(&self, load: DataPackLoad, disabled: Vec<String>) -> io::Result<String> {
        let runtime = self
            .datapack_runtime
            .get()
            .ok_or_else(|| invalid("world data pack configuration unavailable"))?;
        let configuration = runtime.configuration(load.enabled.len() > 1, &load.overlay)?;
        let tables = runtime.gameplay(
            &load.overlay,
            &configuration.registry,
            load.enabled.len() > 1,
        )?;
        let mut packs = DataPacks::new(load, disabled, Some(configuration));
        packs.tables = tables;
        let summary = packs.summary.clone();
        let mut current = self.datapacks.write().unwrap();
        let enabled = packs.selection.enabled.clone();
        let mut disabled = packs.selection.disabled.clone();
        disabled.sort_unstable();
        disabled.dedup();
        packs.selection.disabled.clone_from(&disabled);
        let mut published = false;
        let commit = || {
            packs.function_loads = std::mem::take(&mut current.function_loads);
            packs.function_loads.push_back(packs.functions.clone());
            *current = packs;
            published = true;
        };
        // Resource preparation succeeded. Publish the live generation at
        // the same commit point as the durable lists.
        let result = if let Some(mount) = &self.save.java {
            mount.save_datapacks(&enabled, &disabled, commit)
        } else {
            crate::level::saved::LevelSummary::write_datapacks(
                self.save.root(), &enabled, &disabled, commit,
            )
        };
        if let Err(error) = result {
            if !published {
                return Err(error);
            }
            // Rename already committed the change. A directory sync
            // error must leave the live selection matching the file.
            eprintln!("Could not sync datapack selection directory: {error}");
        }
        drop(current);
        if let Some(wake) = self.function_wake.get() {
            let _ = wake.try_send(());
        }
        Ok(summary)
    }

    pub fn spawn(&self) -> super::roster::Pose {
        self.world_spawn.get()
    }

    pub(super) fn protect_spawn(&mut self, radius: i32, operators: Arc<Operators>) {
        self.spawn_protection = Some(SpawnProtection {
            center: self.world_spawn.clone(),
            radius,
            operators,
        });
    }

    pub fn initial_weather(&self) -> &crate::weather::SavedWeather {
        &self.save.weather
    }

    /// Short lived FULL ticket and the same immutable owner, dirty or
    /// disk snapshot used by portal searches. No destination view yet.
    pub(in crate::play) fn spread_chunk(
        &self,
        key: ChunkPos,
    ) -> io::Result<Option<Arc<ChunkData>>> {
        let mut snapshot =
            self.portal_columns(key, vec![(key, crate::ticket::FULL_CHUNK_LEVEL)])?;
        Ok(snapshot.data.remove(&key))
    }

    pub fn border_at(&self, game_time: i64) -> crate::level::BorderState {
        self.border.at(game_time)
    }
    pub fn difficulty(
        &self,
        default: crate::properties::Difficulty,
    ) -> (crate::properties::Difficulty, bool) {
        self.difficulty.as_ref().map_or_else(
            || self.save.difficulty.unwrap_or((default, false)),
            |level| level.get(),
        )
    }

    pub(super) fn dimension_key(&self) -> &str {
        self.save.dimension_key()
    }

    pub(super) fn builtin_dimension(&self) -> Option<crate::level::BuiltinDimension> {
        self.save.custom_dimension().is_none().then(|| self.dimension())
    }

    pub(super) fn dimension_type_key(&self) -> &str {
        self.save.custom_dimension().map_or(self.dimension().id(), |custom| {
            custom.dimension_type_key.as_str()
        })
    }

    pub(super) fn build_range(&self) -> std::ops::Range<i32> {
        let sections = self.section_range();
        sections.start * 16..sections.end * 16
    }

    pub(super) fn section_range(&self) -> std::ops::Range<i32> {
        self.save.section_range()
    }

    pub(super) fn sections(&self) -> u16 {
        self.save.sections()
    }

    pub(super) fn skylight(&self) -> bool {
        self.save.skylight()
    }

    pub(super) fn coordinate_scale(&self) -> f64 {
        self.save.custom_dimension().map_or(self.dimension().coordinate_scale(), |custom| {
            custom.dimension_type.coordinate_scale
        })
    }

    pub(super) fn sea_level(&self) -> i32 {
        self.save.custom_dimension().map_or(self.dimension().sea_level(), crate::generation::CustomGenerator::sea_level)
    }

    pub(super) fn matches_dimension_key(&self, key: &str) -> bool {
        let own = self.dimension_key();
        own == key || own.strip_prefix("minecraft:") == Some(key)
    }

    pub(super) fn login_dimensions(&self) -> &[crate::level::BuiltinDimension] {
        &self.levels
    }

    pub fn dimension(&self) -> crate::level::BuiltinDimension {
        self.save.dimension()
    }

    pub(super) fn health_queues(&self) -> (usize, usize, usize, usize) {
        let (stream_fg, stream_bg) = self
            .stream_worker
            .lock()
            .unwrap()
            .as_ref()
            .map_or((0, 0), streaming::Worker::queue_depths);
        let (_, gen_fg, gen_bg) = self.save.generation_snapshot();
        (stream_fg, stream_bg, gen_fg, gen_bg)
    }

    pub(in crate::play) fn diagnostics(&self) -> WorldDiagnostics {
        let (depth, dispatch_oldest_ms) = {
            let pending = self.requests.lock().unwrap();
            let now = Instant::now();
            let mut live = pending.iter().filter(|job| now < job.expires);
            let oldest = live.next();
            (
                live.count() + usize::from(oldest.is_some()),
                oldest.map_or(0, |job| {
                    now.duration_since(job.queued_at).as_millis() as u64
                }),
            )
        };
        let (stream_queue, stream_workers) = self
            .stream_worker
            .lock()
            .unwrap()
            .as_ref()
            .map_or((0, 0), streaming::Worker::snapshot);
        let (gen_workers, gen_fg_waiters, gen_bg_waiters) = self.save.generation_snapshot();
        let indexed_chunks = self
            .index
            .lock()
            .unwrap()
            .values()
            .filter(|chunk| chunk.strong_count() != 0)
            .count();
        let active_windows = self
            .windows
            .lock()
            .unwrap()
            .values()
            .filter(|window| window.strong_count() != 0)
            .count();
        WorldDiagnostics {
            dimension: self.dimension().id(),
            dispatch_queue: if dispatch_stalled(depth, dispatch_oldest_ms) {
                depth
            } else {
                0
            },
            dispatch_oldest_ms,
            stream_queue,
            stream_workers,
            gen_workers,
            gen_fg_waiters,
            gen_bg_waiters,
            dirty_chunks: self.dirty.pending_count(),
            autosave_active_ms: self.dirty.active_save_ms(),
            indexed_chunks,
            active_windows,
            active_tiles: self.active_tiles.load(Ordering::Relaxed),
        }
    }

    pub(super) fn trigger_background_autosave(&self) {
        if !self.runtime_autosave() || !self.dirty.has_pending()
            || self
                .autosave_running
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return;
        }
        let Some(world) = self.weak.get().and_then(Weak::upgrade) else {
            self.autosave_running.store(false, Ordering::Release);
            return;
        };
        struct Running(Arc<World>);
        impl Drop for Running {
            fn drop(&mut self) {
                self.0.autosave_running.store(false, Ordering::Release);
            }
        }
        let running = Running(world);
        let dimension = self.dimension().id();
        let log_failure = move |error: io::Error| {
            crate::util_runtime::eventlog::log_error(&format!(
                "[WARN] Periodic chunk autosave failed in {dimension}: {error}"
            ));
        };
        let spawned = std::thread::Builder::new()
            .name("rustolia-autosave".into())
            .spawn(move || {
                let running = running;
                let start = Instant::now();
                let result = running.0.save_chunks_incremental();
                running
                    .0
                    .live
                    .tick_phase_tracker()
                    .record_phase(TickPhase::Autosave, start.elapsed().as_nanos() as u64);
                if let Err(error) = result {
                    log_failure(error);
                }
            });
        if let Err(error) = spawned {
            log_failure(error);
        }
    }

    pub(in crate::play) fn locate_structure(
        &self,
        targets: &[&'static str],
        origin: [i32; 3],
    ) -> io::Result<Option<(&'static str, [i32; 3])>> {
        let time = self.time.as_ref().map_or(0, |clock| clock.game_time());
        self.find_structure(targets, origin, time)
    }

    pub fn seed(&self) -> Option<i64> {
        self.save.seed
    }
    pub(in crate::play) fn biome_source(&self) -> Option<crate::generation::locate::BiomeSource> {
        self.save
            .generator()
            .map(|generator| generator.biome_source())
    }

    pub fn flat(&self) -> bool {
        self.save.is_flat()
    }

    fn call<T: Send + 'static>(
        &self,
        center: ChunkPos,
        action: impl FnOnce(&mut Chunks) -> T + Send + 'static,
    ) -> io::Result<T> {
        // These callers observe the owner after the tick has retired old views
        // and processed scheduled state. View activation can run between ticks.
        self.dispatch(center, RequestMode::TickView, action)
    }

    /// The owner has validated the transaction, and the caller still holds
    /// all file stripes and write tokens. A completed disk write can publish
    /// between simulation ticks, as soon as the owner is available.
    fn commit<T: Send + 'static>(
        &self,
        center: ChunkPos,
        action: impl FnOnce(&mut Chunks) -> T + Send + 'static,
    ) -> io::Result<T> {
        let circuits = self.circuit.clone();
        let items = self.ground.clone();
        let residents = self.mobs.clone();
        let flows = self.liquid.clone();
        self.dispatch(center, RequestMode::Commit, move |chunks| {
            let result = action(chunks);
            // Both chest halves must be visible before the comparator reads
            // them. The caller can release the last view as soon as we reply.
            if let (Some(power), Some(ground)) = (circuits.get(), items.get()) {
                power.flush_container_changes(chunks, ground)?;
                if let Some(sim) = residents.get() {
                    farming::flush_scheduled(chunks, power, sim, ground, flows.get())?;
                }
            }
            Ok(result)
        })?
    }

    fn dispatch<T: Send + 'static>(
        &self,
        center: ChunkPos,
        mode: RequestMode,
        action: impl FnOnce(&mut Chunks) -> T + Send + 'static,
    ) -> io::Result<T> {
        self.dispatch_while(center, mode, None, action)
    }

    fn dispatch_while<T: Send + 'static>(
        &self,
        center: ChunkPos,
        mode: RequestMode,
        running: Option<&AtomicBool>,
        action: impl FnOnce(&mut Chunks) -> T + Send + 'static,
    ) -> io::Result<T> {
        // Tickets register holders before promotion. A new view may still
        // be promoting, but an untracked center has no tick to wait for.
        if matches!(mode, RequestMode::Resident | RequestMode::TickView)
            && (self.live.chunk_state(center).is_none() || self.live.owner(center).is_none())
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "chunk is not loaded",
            ));
        }
        let (out, result) = mpsc::channel();
        let timeout = Duration::from_secs(10);
        let mut pending = self.requests.lock().unwrap();
        let queued_at = Instant::now();
        if !dispatch_has_room(&mut pending, mode, queued_at) || self.live.is_stopped() {
            return Err(io::Error::other("owner unavailable"));
        }
        let request_id = self.next_request.fetch_add(1, Ordering::Relaxed);
        let simulation = self.mobs.clone();
        pending.push_back(Request {
            id: request_id,
            queued_at,
            mode,
            center,
            expires: queued_at + timeout,
            run: Box::new(move |chunks| {
                let _residents = ResidentContext::enter(&simulation);
                let _ = out.send(action(chunks));
            }),
        });
        drop(pending);
        if mode != RequestMode::TickView {
            let live = Arc::downgrade(&self.live);
            let queue = self.requests.clone();
            let key = self.data_key.clone();
            let dirty = self.dirty.clone();
            // The ordinary tick path still services this request if the
            // scheduler is saturated or the owner is being split. Both
            // paths must remove the job under the same lock before running.
            let priority = match mode {
                RequestMode::View => crate::queue::Priority::Higher,
                RequestMode::FullColumn(priority) => priority,
                _ => crate::queue::Priority::Normal,
            };
            let _ = self.live.queue_task_with_data(
                center,
                crate::queue::QueueKind::Chunk,
                priority,
                move |mut data| {
                    if !live.upgrade().is_some_and(|live| mode.owned(&live, center)) {
                        return;
                    }
                    let job = {
                        let mut pending = queue.lock().unwrap();
                        let Some(i) = pending.iter().position(|job| job.id == request_id) else {
                            return;
                        };
                        pending.remove(i).unwrap()
                    };
                    if Instant::now() < job.expires {
                        let _publication = dirty.publication();
                        (job.run)(&mut data.get_or_create(&key).lock());
                    }
                },
            );
        }
        let remaining = timeout.saturating_sub(queued_at.elapsed());
        let result = match running {
            Some(active) => dimensions::transfer::receive(&result, remaining, active),
            None => result.recv_timeout(remaining),
        };
        let elapsed = queued_at.elapsed();
        let warning = match result {
            Err(error) => {
                let mut pending = self.requests.lock().unwrap();
                pending.retain(|job| job.id != request_id);
                let message = match error {
                    mpsc::RecvTimeoutError::Disconnected if elapsed < timeout => {
                        "World dispatch interrupted"
                    }
                    _ => "World dispatch timed out",
                };
                Some((message, pending.len()))
            }
            Ok(_) if elapsed >= Duration::from_secs(1) => {
                let mut last = self.last_slow_dispatch.lock().unwrap();
                if last.is_none_or(|time| time.elapsed() >= Duration::from_secs(5)) {
                    *last = Some(Instant::now());
                    drop(last);
                    Some(("Slow world dispatch", self.requests.lock().unwrap().len()))
                } else {
                    None
                }
            }
            Ok(_) => None,
        };
        if let Some((message, queue)) = warning {
            crate::util_runtime::eventlog::log_error(&format!(
                "[WARN] {message}: dim={} mode={mode:?} center=({},{}) elapsed={}ms queue={queue}",
                self.dimension().id(),
                center.x,
                center.z,
                elapsed.as_millis()
            ));
        }
        result.map_err(io::Error::other)
    }

    pub(super) fn watch(&self, center: ChunkPos) -> io::Result<(View, Vec<Arc<ChunkData>>)> {
        self.watch_from(center, None)
    }

    pub(super) fn watch_from(
        &self,
        center: ChunkPos,
        old: Option<&View>,
    ) -> io::Result<(View, Vec<Arc<ChunkData>>)> {
        let window = self.window(center, old.map(|v| v.window.as_ref()))?;
        Ok(window.subscribe(self.biome_revision()))
    }

    // Connections load a window off the region threads. Pearl tickets can
    // hold the same window without subscribing to block or light updates.
    fn window(&self, center: ChunkPos, old: Option<&Window>) -> io::Result<Arc<Window>> {
        self.open_window(center, old, None)
    }

    fn open_window(
        &self,
        center: ChunkPos,
        old: Option<&Window>,
        portal: Option<&PortalSnapshot>,
    ) -> io::Result<Arc<Window>> {
        self.try_window(center, old, portal, true)?
            .ok_or_else(|| invalid("terrain loader stopped"))
    }

    fn try_window(
        &self,
        center: ChunkPos,
        old: Option<&Window>,
        portal: Option<&PortalSnapshot>,
        generate: bool,
    ) -> io::Result<Option<Arc<Window>>> {
        if self.live.is_stopped() {
            return Err(invalid("cannot subscribe to a stopped world"));
        }
        let existing = || {
            self.windows
                .lock()
                .unwrap()
                .get(&center)
                .and_then(Weak::upgrade)
        };
        if let Some(window) = existing() {
            return Ok(Some(window));
        }
        // The old ticket keeps all overlapping columns live. Generate
        // only the new fringe, without holding save locks during terrain work.
        let Some(reserved) = self.reserve_columns(
            center,
            grid(center).filter(|&p| old.is_none_or(|view| !visible(view.center, p))),
            portal,
            Activation::View { generate },
            None,
            || false,
        )?
        else {
            return Ok(None);
        };
        // Reuse a window published while this reservation was being prepared.
        if let Some(window) = existing() {
            return Ok(Some(window));
        }
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        self.live
            .add_ticket(center, ticket, ENTITY_TICKING_LEVEL, 0)
            .map_err(io::Error::other)?;
        let subscribers = Arc::new(Subscribers::default());
        let mut window = Window {
            effects: self.effects.clone(),
            visible: HashMap::new(),
            center,
            ticket,
            live: self.live.clone(),
            subscribers: subscribers.clone(),
        };
        window.visible = self.activate_columns(
            center,
            reserved.prepared,
            subscribers,
            Activation::View { generate },
        )?;
        let window = Arc::new(window);
        {
            let mut windows = self.windows.lock().unwrap();
            if let Some(active) = windows.get(&center).and_then(Weak::upgrade) {
                return Ok(Some(active));
            }
            windows.retain(|_, active| active.strong_count() > 0);
            windows.insert(center, Arc::downgrade(&window));
        }
        Ok(Some(window))
    }

    // Forced holders need the same block queues, resident activation and
    // post-processing on the owning region. They do not need the snapshot
    // map used by a network client.
    fn activate_columns(
        &self,
        center: ChunkPos,
        mut prepared: Vec<save::Prepared>,
        subscribers: Arc<Subscribers>,
        activation: Activation,
    ) -> io::Result<HashMap<ChunkPos, Published>> {
        // Reject corrupt saved queues before a generated view publishes
        // anything. A post-processing tick may immediately schedule in a
        // neighboring column, before its first ordinary fluid tick.
        if self.fluid_post_processing.is_some() && self.liquid.get().is_some() {
            for entry in prepared.iter().filter(|c| !c.generated || c.resumed) {
                if !entry
                    .data
                    .fluid_ticks()
                    .map_err(io::Error::other)?
                    .is_empty()
                {
                    crate::fluids::FluidTicks::default().register_chunk(&entry.data)?;
                }
            }
        }
        let index = self.index.clone();
        let dirty = self.dirty.clone();
        let registry = self.registry.clone();
        let copied = self.staged_copy();
        self.save.track_new_java_columns(&mut prepared);
        if let Some(registry) = registry.as_ref() {
            self.save.light_resumed(&mut prepared, registry)?;
            let dimension = self.dimension();
            for entry in prepared.iter_mut().filter(|entry| entry.editable) {
                let data = Arc::make_mut(&mut entry.data);
                data.bind_live_blocks(dimension, registry.clone());
                if !copied && !entry.generated {
                    data.reload_lectern_pages(registry);
                }
            }
        }
        let effects = self.effects.clone();
        let residents = self.mobs.clone();
        let schedule_blocks = residents.get().is_some() && self.circuit.get().is_some();
        let population = match residents.get() {
            Some(sim) => sim.plan(&prepared, &self.save)?,
            None => Vec::new(),
        };
        self.save.track_loaded_poi(&prepared)?;
        // A village can acquire tickets without a single block changing.
        // Save each fresh POI column once, when it actually becomes live.
        let first_poi: std::collections::HashSet<_> = prepared
            .iter()
            .filter(|p| p.generated && p.editable && self.save.has_poi(&p.data))
            .map(|p| p.data.pos())
            .collect();
        let mut village_claims = if !copied
            && self.dimension() == crate::level::BuiltinDimension::Overworld
            && residents.get().is_some()
        {
            mobs::claims(&prepared, &self.save)?
        } else {
            HashMap::new()
        };
        let mut spawn_bounds = if !copied && residents.get().is_some() {
            let columns = prepared
                .iter()
                .filter(|entry| entry.editable)
                .map(|entry| (entry.data.pos(), entry.data.clone()))
                .collect();
            mobs::spawn_bounds(columns, self.dimension(), self.seed(), |starts, needed| {
                let mut missing = Vec::new();
                for &pos in needed {
                    let published = self.index.lock().unwrap().get(&pos).and_then(Weak::upgrade);
                    if let Some(published) = published.or_else(|| self.dirty.pending(pos)) {
                        starts.insert(pos, published.read().unwrap().clone());
                    } else {
                        missing.push(pos);
                    }
                }
                if !missing.is_empty() {
                    let (stored, _) = self.save.read_columns(missing.into_iter(), None)?;
                    for entry in stored {
                        starts.insert(entry.data.pos(), entry.data);
                    }
                }
                Ok(())
            })?
        } else {
            HashMap::new()
        };
        let frames = match residents.get().filter(|_| !copied) {
            Some(sim) => sim.frame_plan(&prepared)?,
            None => Vec::new(),
        };
        let promotion = self
            .fluid_post_processing
            .map(|_| (self.liquid.clone(), self.ground.clone(), self.live.clone()));
        let mode = match activation {
            Activation::View { .. } | Activation::Forced => RequestMode::View,
            Activation::Tile { .. } => RequestMode::FullTile,
            Activation::Plugin { priority, .. } => RequestMode::FullColumn(priority),
        };
        let active_tiles = self.active_tiles.clone();
        let events = self.region_events.clone();
        let owner = matches!(activation, Activation::Plugin { synchronous: true, .. })
            .then(|| self.live.clone());
        let synchronous = owner.is_some();
        let install = move |chunks: &mut Chunks| {
            if let Some(sim) = residents.get() {
                sim.activate(chunks, population, &prepared)?;
                sim.activate_frames(frames, chunks);
            }
            let mut index = index.lock().unwrap();
            index.retain(|_, handle| handle.strong_count() != 0);
            shrink_sparse(&mut index);
            let mut activated = Vec::new();
            for prepared in prepared {
                let pos = prepared.data.pos();
                let (circuit, liquid, gateways, lightning_tick) = chunks.resume(pos);
                let entry = chunks.entry(pos);
                let fresh = matches!(&entry, std::collections::hash_map::Entry::Vacant(_));
                let resumed = prepared.resumed && prepared.editable;
                if fresh && events.as_ref().is_some_and(|e| e.lifecycle.is_some()) {
                    activated.push((pos, prepared.generated && dirty.pending(pos).is_none()));
                }
                let loaded = entry.or_insert_with(|| Loaded {
                    events: events.clone(),
                    registry: registry.clone(),
                    editable: prepared.editable,
                    copied,
                    chunk: prepared.publish(&dirty),
                    stands: Default::default(),
                    hoppers: None,
                    jukeboxes: None,
                    campfires: None,
                    brushing: HashMap::new(),
                    gateways,
                    lightning_tick,
                    spawners: None,
                    hives: mobs::Hives::default(),
                    hearts: mobs::Hearts::default(),
                    catalysts: std::sync::OnceLock::new(),
                    spawn_bounds: spawn_bounds.remove(&pos).unwrap_or_default(),
                    village_claims: village_claims.remove(&pos).unwrap_or_default(),
                    village_sites: mobs::Sites::default(),
                    farm: farming::Local::new(schedule_blocks),
                    barrels: HashMap::new(),
                    sign_editors: HashMap::new(),
                    vault_failures: HashMap::new(),
                    tick_entities: TickEntities::default(),
                    effects: effects.clone(),
                    lids: HashMap::new(),
                    furnaces: None,
                    writing: Weak::new(),
                    circuit,
                    liquid,
                    watchers: Vec::new(),
                });
                if (fresh && (resumed || first_poi.contains(&pos)))
                    || matches!(activation, Activation::Plugin { fresh: true, .. })
                {
                    dirty.mark(pos, loaded);
                }
                if fresh {
                    chunks.attach_terrain(pos);
                }
            }
            let mut visible = HashMap::new();
            let columns = grid(center)
                .filter(|&pos| !matches!(activation, Activation::Plugin { .. }) || pos == center);
            for pos in columns {
                let value = chunks
                    .get_mut(&pos)
                    .ok_or_else(|| invalid("missing activated column"))?;
                index.insert(pos, Arc::downgrade(&value.chunk));
                value.watchers.push(Arc::downgrade(&subscribers));
                if matches!(
                    activation,
                    Activation::View { .. } | Activation::Tile { .. }
                ) {
                    visible.insert(pos, value.chunk.clone());
                }
            }
            drop(index);
            if let Some(owner) = owner && !owner.install_full(center) {
                return Err(invalid("synchronous chunk promotion failed"));
            }
            if let Some(events) = &events {
                for (pos, generated) in activated {
                    events.chunk(pos, true, generated);
                }
            }
            if !matches!(activation, Activation::Plugin { .. })
                && let Some((liquid, ground, live)) = promotion
                && let (Some(flow), Some(ground)) = (liquid.get(), ground.get())
            {
                flow.promote(&live, chunks, ground, center, activation)?;
            }
            if let Some(tile) = &subscribers.1 {
                tile.track_active(active_tiles);
            }
            Ok::<_, io::Error>(visible)
        };
        if synchronous {
            let owner = self.live.local_data_owner().ok_or_else(|| invalid("chunk owner is unavailable"))?;
            let store = self.chunk_stores.lock().unwrap().get(&owner).and_then(Weak::upgrade)
                .ok_or_else(|| invalid("chunk store is unavailable"))?;
            let mut chunks = store.try_lock().map_err(|_| io::ErrorKind::WouldBlock)?;
            let _residents = ResidentContext::enter(&self.mobs);
            install(&mut chunks)
        } else {
            self.dispatch(center, mode, install)?
        }
    }

    /// The file lock serializes read/modify/save across overlapping players.
    /// A committed edit enters each subscribed client's queue in owner order.
    #[cfg(test)]
    pub(super) fn edit(
        &self,
        view: &View,
        pos: [i32; 3],
        change: Option<BlockState>,
    ) -> io::Result<Option<BlockState>> {
        Ok(self.modify(view, pos, change, false, None, None)?.0)
    }

    pub(super) fn set_block(
        &self,
        view: &View,
        pos: [i32; 3],
        state: BlockState,
    ) -> io::Result<bool> {
        Ok(self
            .modify(view, pos, Some(state), true, None, None)?
            .1
            .is_some())
    }

    /// An action spanning several ticks cannot overwrite a different block
    /// that another player placed while the action was pending.
    pub(super) fn compare_and_set(
        &self,
        view: &View,
        pos: [i32; 3],
        expected: BlockState,
        state: BlockState,
        slot: &roster::Slot,
        action: events::Action,
    ) -> io::Result<bool> {
        let edit = events::PlayerEdit {
            expected,
            player: slot.name.clone(),
            uuid: slot.profile_id,
            action,
        };
        Ok(self
            .modify(view, pos, Some(state), true, Some(edit), None)?
            .1
            .is_some())
    }

    pub(super) fn supports_container(&self, state: &BlockState) -> bool {
        // A copied machine can be used without granting permission to
        // destroy its block entity or place a replacement.
        if !self.supports_chests() {
            return false;
        }
        StorageGrid::for_block(state, self.barrel_rows).is_some()
            || *state.name() == crate::chunk::HOPPER
            || (*state.name() == SHRIEKER && self.mobs.get().is_some())
            || *state.name() == crate::chunk::LECTERN
            || *state.name() == crate::chunk::CONDUIT
            || *state.name() == crate::chunk::BEACON
            || crate::chunk::statue::named(&state.name().to_string_lossy())
            || *state.name() == crate::chunk::CRAFTER
            || *state.name() == crate::chunk::JUKEBOX
            || crate::chunk::Campfire::block(state)
            || *state.name() == crate::chunk::SHELF
            || crate::chunk::WoodenShelf::block(state)
            || *state.name() == crate::chunk::pot::ID
            || crate::chunk::skull(state)
            || *state.name() == crate::chunk::DAYLIGHT
            || *state.name() == crate::redstone::sulfur::ID
            || (crate::chunk::Hive::is_hive(&state.name().to_string_lossy())
                && self.mobs.get().is_some())
            || circuit::sensor(state)
            || crate::chunk::Sign::entity_id(&state.name().to_string_lossy()).is_some()
            || crate::chunk::Banner::dye(state).is_some()
            || *state.name() == "minecraft:bell"
            || *state.name() == crate::chunk::catalyst::ID
            || *state.name() == crate::chunk::heart::ID
            || crate::chunk::brush::is_brushable(state)
            || *state.name() == "minecraft:end_portal"
            || *state.name() == "minecraft:ender_chest"
            || (*state.name() == "minecraft:spawner" && self.mobs.get().is_some())
            || (*state.name() == "minecraft:enchanting_table" && self.enchanting.is_some())
            || (*state.name() == crate::brewing::STAND && self.brewing().is_some())
            || (self.furnaces().is_some()
                && crate::furnace::FurnaceKind::from_block(&state.name().to_string_lossy())
                    .is_some())
    }

    pub(super) fn supports_chests(&self) -> bool {
        self.registry.is_some() && !self.staged_copy()
    }

    /// Use the current timers even if another block tick has passed since
    /// this viewer last read the slots. Never replay a stale set of slots.
    pub(super) fn write_container(
        &self,
        view: &View,
        [x, y, z]: [i32; 3],
        expected: Arc<ChunkData>,
        contents: Vec<Option<crate::player_data::Item>>,
        result_taken: bool,
    ) -> io::Result<Option<ContainerUpdate>> {
        let edit = if result_taken {
            ContainerEdit::TakeResult
        } else {
            ContainerEdit::Slots
        };
        self.write_menu_slots(view, [x, y, z], expected, contents, edit)
    }

    pub(super) fn write_menu_slots(
        &self,
        view: &View,
        [x, y, z]: [i32; 3],
        expected: Arc<ChunkData>,
        contents: Vec<Option<crate::player_data::Item>>,
        edit: ContainerEdit,
    ) -> io::Result<Option<ContainerUpdate>> {
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let Some(registry) = self.registry.clone() else {
            return Ok(None);
        };
        if !visible(view.center, pos) || expected.pos() != pos {
            return Ok(None);
        }
        let _guard = self.files[stripe(pos)].lock().unwrap();
        let tables = self.furnaces().cloned();
        let brewing = self.brewing().cloned();
        let barrel_rows = self.barrel_rows;
        let candidate = self.call(view.center, move |chunks| -> io::Result<_> {
            let Some(loaded) = chunks.get_mut(&pos) else {
                return Ok(None);
            };
            let current = loaded.chunk.read().unwrap().clone();
            if !loaded.editable {
                return Ok(None);
            }
            let mut edited = (*current).clone();
            let mut awards = crate::furnace::ResultAwards::default();
            if contents.len() == 9
                && expected
                    .block(x, y, z)
                    .is_some_and(|s| *s.name() == crate::chunk::CRAFTER)
            {
                if loaded.copied
                    || !circuit::edit_crafter(
                        &mut edited,
                        &expected,
                        [x, y, z],
                        contents,
                        edit,
                        &registry,
                    )?
                {
                    return Ok(None);
                }
            } else if contents.len() == 5
                && expected
                    .block(x, y, z)
                    .is_some_and(|s| *s.name() == crate::chunk::HOPPER)
            {
                let Ok(mut hopper) = current.hopper(x, y, z, &registry) else {
                    return Ok(None);
                };
                if loaded.copied
                    && (!current.accepts_copied_hopper([x, y, z], &registry)
                        || !expected.accepts_copied_hopper([x, y, z], &registry))
                    || hopper.slots != expected.hopper(x, y, z, &registry)?.slots
                {
                    return Ok(None);
                }
                hopper.slots = contents
                    .try_into()
                    .map_err(|_| invalid("invalid hopper slots"))?;
                edited.update_hopper([x, y, z], &hopper, &registry)?;
            } else if contents.len() == 5 {
                let Some(tables) = brewing else {
                    return Ok(None);
                };
                if loaded.copied
                    && !current.accepts_copied_brewing_stand(x, y, z, &registry, &tables)
                {
                    return Ok(None);
                }
                let Ok(mut stand) = current.brewing_stand(x, y, z, &registry) else {
                    return Ok(None);
                };
                let previous = expected.brewing_stand(x, y, z, &registry)?;
                if stand.slots() != previous.slots()
                    || !stand.set_slots(&contents, &tables, &registry)?
                {
                    return Ok(None);
                }
                edited.set_brewing_stand(x, y, z, &stand, &registry)?;
            } else if contents.len() == 3 {
                let Some(tables) = tables else {
                    return Ok(None);
                };
                if loaded.copied && !current.accepts_copied_furnace(x, y, z, &registry, &tables) {
                    return Ok(None);
                }
                let Ok(mut furnace) = current.furnace(x, y, z, &registry) else {
                    return Ok(None);
                };
                let previous = expected.furnace(x, y, z, &registry)?;
                if previous.kind() != furnace.kind() || furnace.slots() != previous.slots() {
                    return Ok(None);
                }
                let changed = match edit {
                    ContainerEdit::PlaceRecipe => {
                        furnace.set_recipe_slots(&contents, &tables, &registry)?
                    }
                    _ => furnace.set_slots(&contents, &tables, &registry)?,
                };
                if !changed {
                    return Ok(None);
                }
                if matches!(edit, ContainerEdit::TakeResult) {
                    awards = furnace.take_result_awards(&tables, &mut reward_random()?);
                }
                edited.set_furnace(x, y, z, &furnace, &registry)?;
            } else {
                let Some(grid) = expected
                    .block(x, y, z)
                    .and_then(|state| StorageGrid::for_block(state, barrel_rows))
                else {
                    return Ok(None);
                };
                if grid.is_half()
                    || (grid == StorageGrid::SINGLE_CHEST
                        && current.block(x, y, z).map(BlockState::name)
                            != expected.block(x, y, z).map(BlockState::name))
                {
                    return Ok(None); // a paired edit must validate both halves
                }
                let at = [x, y, z];
                if loaded.copied && !grid.accepts_copy(&current, at, &registry)
                    || !Arc::ptr_eq(&current, &expected)
                        && (grid.read(&current, at, &registry).ok()
                            != Some(grid.read(&expected, at, &registry)?)
                            || grid.menu_name(&current, at).ok()
                                != Some(grid.menu_name(&expected, at)?))
                {
                    return Ok(None);
                }
                if !grid.write(&mut edited, [x, y, z], &contents, &registry)? {
                    return Ok(None);
                }
            }
            Ok(Some((Arc::new(edited), awards, loaded.begin_write())))
        })??;
        let Some((data, awards, _token)) = candidate else {
            return Ok(None);
        };
        let Some(receipt) = self.save.stage(&[&data], &[])? else {
            return Ok(None);
        };
        let published = data.clone();
        receipt.commit(self, view.center, move |chunks, installed| {
            let loaded = chunks.get_mut(&pos).expect("view pins container");
            loaded.replace(published);
            installed.done();
            loaded.container_changed([x, y, z]);
        })?;
        Ok(Some((data, awards)))
    }

    pub(super) fn use_bucket(
        &self,
        view: &View,
        pos: [i32; 3],
        expected: BlockState,
        state: BlockState,
        slot: &roster::Slot,
        bucket: events::BucketEdit,
    ) -> io::Result<BucketReply> {
        let fish = bucket.item.fish_kind().is_some();
        if fish
            && (self.staged_copy()
                || self.mobs.get().is_none()
                || bucket.cauldron.is_some()
                || self
                    .registry
                    .as_ref()
                    .is_none_or(|r| crate::drops::stack_limit(&bucket.item, r).is_err()))
        {
            return Ok(BucketReply::Cancel);
        }
        let evaporates = self.water_evaporates()
            && bucket.cauldron.is_none()
            && (fish || bucket.item.id == "minecraft:water_bucket");
        let edit = events::PlayerEdit {
            expected,
            player: slot.name.clone(),
            uuid: slot.profile_id,
            action: events::Action::Bucket(Box::new(bucket)),
        };
        if evaporates {
            return self.evaporate_bucket(view, pos, slot, edit);
        }
        Ok(self
            .modify(view, pos, Some(state), true, Some(edit), None)?
            .1
            .unwrap_or(BucketReply::Cancel))
    }

    fn modify(
        &self,
        view: &View,
        [x, y, z]: [i32; 3],
        change: Option<BlockState>,
        replace: bool,
        edit: Option<events::PlayerEdit>,
        expected: Option<BlockState>,
    ) -> io::Result<(Option<BlockState>, Option<BucketReply>)> {
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let build_range = self.build_range();
        if !visible(view.center, pos) || !build_range.contains(&y) {
            return Ok((None, None));
        }
        // Neighbour notifications may harden lava across a file boundary.
        // Serialize against any staged transaction in the adjacent chunks.
        let mut stripes = vec![stripe(pos)];
        // A chain of attached signs can reach any pinned view chunk.
        if self.circuit.get().is_some() || self.liquid.get().is_some() || self.supports_chests() {
            stripes.extend(grid(pos).map(stripe));
            if self.supports_chests() {
                stripes.extend(grid(view.center).map(stripe));
            }
            stripes.sort_unstable();
            stripes.dedup();
        }
        let _guards = stripes
            .into_iter()
            .map(|i| self.files[i].lock().unwrap())
            .collect::<Vec<_>>();
        let registry = self.registry.clone().filter(|_| self.supports_chests());
        let ovens = self.furnaces().filter(|_| registry.is_some()).cloned();
        let cooking = ovens.is_some();
        let barrel_rows = self.barrel_rows;
        let brewing = registry.is_some() && self.brewing().is_some();
        let enchanting = self.enchanting.is_some() && self.supports_chests();
        let ground = self.ground.clone();
        let time = self.time.clone();
        let loot = self.loot.clone();
        let treasure = self.treasure.clone();
        let datapacks = self.current_datapacks().clone();
        let mobs = self.mobs.clone();
        let events = self.events.clone();
        let break_events = self.break_events.clone();
        let block_drop_events = self.block_drop_events.clone();
        let bucket_events = self.bucket_events.clone();
        let cauldron_events = self.cauldron_events.clone();
        let owner = self.live.clone();
        let center = view.center;
        let circuit = self.circuit.clone();
        let protection = self.spawn_protection.clone();
        let flow = self.liquid.clone();
        let disarm = edit.as_ref().is_some_and(|edit| {
            *edit.expected.name() == crate::redstone::tripwire::WIRE
                && match &edit.action {
                    events::Action::Disarm => true,
                    events::Action::Harvest(Some(stack)) => stack.id == "minecraft:shears",
                    _ => false,
                }
        });
        let vibration = edit.as_ref().map(|edit| {
            let name = match &edit.action {
                events::Action::Place(_) => "minecraft:block_place",
                events::Action::Bucket(b) if b.item.id != "minecraft:bucket" => {
                    "minecraft:fluid_place"
                }
                events::Action::Bucket(_) | events::Action::Bottle(_) => "minecraft:fluid_pickup",
                _ => "minecraft:block_destroy",
            };
            (edit.uuid, name)
        });
        let placing = matches!(
            edit.as_ref().map(|e| &e.action),
            Some(events::Action::Place(_))
        );
        let guard_severity = self.guard_severity.clone();
        let harvesting = matches!(
            edit.as_ref().map(|e| &e.action),
            Some(events::Action::Harvest(_))
        );
        // SetBlockCommand's normal replacement mode supplies
        // UPDATE_SKIP_BLOCK_ENTITY_SIDEEFFECTS to BlockInput.place.
        let side_effects = !replace || edit.is_some() || expected.is_some();
        let fish = edit.as_ref().and_then(|actor| match &actor.action {
            events::Action::Bucket(b) if b.item.fish_kind().is_some() => {
                Some((actor.uuid, b.item.clone()))
            }
            _ => None,
        });
        let (block, updated) = self.call(center, move |chunks| -> io::Result<_> {
            let bucket = match edit.as_ref().map(|e| &e.action) {
                Some(events::Action::Bucket(action)) => {
                    let [cx, cy, cz] = action.clicked;
                    let Some(chunk) = chunks.get(&ChunkPos::new(cx >> 4, cz >> 4)) else {
                        return Ok((None, None));
                    };
                    if chunk.writing.strong_count() != 0
                        || chunk.chunk.read().unwrap().block(cx, cy, cz)
                            != Some(&action.clicked_state)
                        || ([x, y, z] == action.clicked && !Self::can_empty_bucket(chunk, action)?)
                    {
                        return Ok((None, None));
                    }
                    Some(action.as_ref())
                }
                _ => None,
            };
            let Some(loaded) = chunks.get(&pos) else {
                return Ok((None, None));
            };
            let current = loaded.chunk.read().unwrap().clone();
            let Some(old) = current.block(x, y, z) else {
                return Ok((None, None));
            };
            let protected = current
                .block_entities()
                .map_err(io::Error::other)?
                .iter()
                .any(|entry| {
                    use crate::nbt::Tag;
                    let Tag::Compound(fields) = entry else {
                        return true;
                    };
                    fields.get("x") == Some(&Tag::Int(x))
                        && fields.get("y") == Some(&Tag::Int(y))
                        && fields.get("z") == Some(&Tag::Int(z))
                });
            use crate::chunk::{Banner, Sign};
            use crate::furnace::{Furnace, FurnaceKind};
            let old_sign = Sign::entity_id(&old.name().to_string_lossy()).is_some();
            let old_banner = Banner::dye(old).is_some();
            let old_statue = crate::chunk::statue::named(&old.name().to_string_lossy());
            let old_pot = *old.name() == crate::chunk::pot::ID;
            let old_hive = crate::chunk::Hive::is_hive(&old.name().to_string_lossy());
            let old_furnace = FurnaceKind::from_block(&old.name().to_string_lossy());
            if !loaded.editable
                || (bucket.is_some()
                    && protected
                    && (loaded.copied
                        || !waterlogged_entity(old)
                        || change.as_ref().is_none_or(|s| s.name() != old.name())))
                || (protected
                    && (registry.is_none()
                        || (StorageGrid::for_block(old, barrel_rows).is_none()
                            && !old_sign
                            && !old_banner
                            && *old.name() != "minecraft:ender_chest"
                            && !((*old.name() == "minecraft:bell"
                                || crate::chunk::skull(old)
                                || *old.name() == crate::chunk::DAYLIGHT
                                || *old.name() == crate::redstone::sulfur::ID
                                || *old.name() == crate::chunk::catalyst::ID
                                || *old.name() == crate::chunk::heart::ID
                                || crate::chunk::brush::is_brushable(old)
                                || *old.name() == "minecraft:end_portal"
                                || *old.name() == crate::chunk::HOPPER
                                || *old.name() == SHRIEKER
                                || *old.name() == crate::chunk::LECTERN
                                || *old.name() == crate::chunk::BEACON
                                || old_statue
                                || *old.name() == crate::chunk::CRAFTER
                                || *old.name() == crate::chunk::CONDUIT
                                || *old.name() == crate::chunk::JUKEBOX
                                || crate::chunk::Campfire::block(old)
                                || *old.name() == crate::chunk::SHELF
                                || crate::chunk::WoodenShelf::block(old)
                                || old_pot)
                                && !loaded.copied)
                            && !(circuit::sensor(old) && !loaded.copied)
                            && !(old_hive && !loaded.copied && mobs.get().is_some())
                            && !(*old.name() == "minecraft:spawner"
                                && !loaded.copied
                                && mobs.get().is_some())
                            && !(matches!(
                                &*old.name().to_string_lossy(),
                                "minecraft:trial_spawner" | crate::chunk::vault::ID
                            ) && !loaded.copied)
                            && !(cooking && old_furnace.is_some())
                            && !(brewing && *old.name() == crate::brewing::STAND)
                            && !(circuit.get().is_some()
                                && *old.name() == "minecraft:comparator")
                            && !(enchanting && *old.name() == "minecraft:enchanting_table"))))
                || edit.as_ref().is_some_and(|edit| &edit.expected != old)
                || expected.as_ref().is_some_and(|expected| expected != old)
            {
                return Ok((Some(old.clone()), None));
            }
            let Some(new) = change.filter(|new| {
                (new != old || bucket.is_some())
                    && (replace || *new.name() == "minecraft:air" || *old.name() == "minecraft:air")
            }) else {
                return Ok((Some(old.clone()), None));
            };
            if placing {
                let severity = *guard_severity.read().unwrap();
                TickGuard::guard_chunk(&owner, pos, severity, "Cannot place block async")
                    .map_err(io::Error::other)?;
            }
            let new = if placing && *new.name() == crate::chunk::heart::ID {
                let Some(state) = mobs.get().and_then(|sim| sim.place_heart(chunks, [x,y,z], new)) else {
                    return Ok((Some(old.clone()), None));
                };
                state
            } else if placing && farming::gravity::powder(&new) {
                let Some(sim) = mobs.get().filter(|_| !loaded.copied && circuit.get().is_some()) else {
                    return Ok((Some(old.clone()), None));
                };
                farming::gravity::placement(sim, chunks, &current, [x, y, z], old, new)
            } else {
                new
            };
            if placing
                && farming::lily::item(&new.name().to_string_lossy())
                && (loaded.copied || mobs.get().is_none() || circuit.get().is_none()
                    || loaded.registry.as_deref().is_none_or(|reg| {
                        !farming::lily::can_place(reg, &current, [x, y, z], &new)
                    }))
            {
                return Ok((Some(old.clone()), None));
            }
            if placing
                && *new.name() == farming::pointed::ID
                && (loaded.copied
                    || mobs.get().is_none()
                    || circuit.get().is_none()
                    || loaded
                        .registry
                        .as_deref()
                        .is_none_or(|reg| !farming::pointed::valid(reg, &current, [x, y, z], &new)))
            {
                return Ok((Some(old.clone()), None));
            }
            let new = if let Some(power) = circuit.get()
                && (placing
                    || ((circuit::sensor(&new)
                        || *new.name() == crate::chunk::HOPPER
                        || *new.name() == crate::chunk::CRAFTER
                        || *new.name() == "minecraft:target")
                        && old.name() != new.name()))
            {
                let Some(state) = power.placement(chunks, [x, y, z], new) else {
                    return Ok((Some(old.clone()), None));
                };
                state
            } else {
                new
            };
            // CauldronInteractions calls the bucket hook first. A cancelled
            // bucket action must never reach the level-change listener.
            let mut reply = BucketReply::Allow;
            if let Some(actor) = &edit
                && bucket.is_some()
            {
                reply = actor.bucket_reply(
                    bucket_events.as_ref(),
                    [x, y, z],
                    &current,
                    &owner,
                    ground.get(),
                );
                if reply == BucketReply::Cancel {
                    return Ok((Some(old.clone()), None));
                }
            }
            let cauldron = match edit.as_ref().map(|actor| &actor.action) {
                Some(events::Action::Bottle(reason)) => Some(*reason),
                Some(events::Action::Bucket(action)) => action.cauldron,
                _ => None,
            };
            let new = if let (Some(reason), Some(handler)) = (cauldron, cauldron_events) {
                let actor = edit.as_ref().unwrap();
                let proposed = handler(
                    events::CauldronEvent {
                        source: events::CauldronSource::Player(actor.uuid),
                        pos: [x, y, z],
                        old: old.clone(),
                        new,
                        chunk: current.clone(),
                        owner: owner.clone(),
                    },
                    reason,
                );
                let Some(approved) = proposed.and_then(|state| {
                    liquid::approved_cauldron(loaded.registry.as_deref()?, old, &state)
                }) else {
                    return Ok((Some(old.clone()), None));
                };
                approved
            } else {
                new
            };
            let mut edited = (*current).clone();
            let changed_type = old.name() != new.name();
            let new_sign = Sign::entity_id(&new.name().to_string_lossy()).is_some();
            let mut storage_name = None;
            if !loaded.copied && old.name() != new.name()
                && matches!(edit.as_ref().map(|e| &e.action),
                    Some(events::Action::Harvest(_) | events::Action::Break))
                && ChunkData::nameable_machine(&old.name().to_string_lossy())
            {
                let Ok(name) = edited.take_machine_name([x,y,z]) else {
                    return Ok((Some(old.clone()), None));
                };
                // VanillaBlockLoot uses dropSelf for crafters.
                if *old.name() != crate::chunk::CRAFTER {
                    storage_name = name;
                }
            }
            let new_banner = Banner::dye(&new).is_some();
            let new_statue = crate::chunk::statue::named(&new.name().to_string_lossy());
            let mut packed_drop = None;
            if old_statue || new_statue {
                let Some(registry) = registry.as_deref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                if loaded.writing.strong_count() != 0 || registry.chunk_metadata(&new).is_none() {
                    return Ok((Some(old.clone()), None));
                }
                if old_statue {
                    // All eight variants share the same name-bearing block entity.
                    let here = [x, y, z];
                    let Ok(stack) = (if new_statue {
                        current.statue_item(here)
                    } else {
                        edited.remove_statue(here)
                    }) else {
                        return Ok((Some(old.clone()), None));
                    };
                    if !new_statue && matches!(
                        edit.as_ref().map(|e| &e.action),
                        Some(events::Action::Harvest(_))
                    ) {
                        if crate::menu::metadata(registry, &stack).is_err() {
                            return Ok((Some(old.clone()), None));
                        }
                        packed_drop = Some((stack, false));
                    }
                }
            }
            if old_sign || new_sign || old_banner || new_banner {
                let Some(registry) = registry.as_deref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let here = [x, y, z];
                if loaded.writing.strong_count() != 0
                    || edit.as_ref().is_some_and(|actor| {
                        protection
                            .as_ref()
                            .is_some_and(|p| p.applies(here, actor.uuid))
                            || !signs::can_modify(loaded, actor.uuid, here, center)
                    })
                    || (new_sign || new_banner)
                        && (registry.chunk_metadata(&new).is_none()
                            || placing
                                && !signs::supported(chunks, registry, flow.get(), here, &new))
                {
                    return Ok((Some(old.clone()), None));
                }
                if old_banner {
                    if old.name() == new.name() {
                        if !matches!(current.banner_at(here), Ok(Some(_))) {
                            return Ok((Some(old.clone()), None));
                        }
                    } else {
                        let Ok(stack) = edited.remove_banner(here, registry) else {
                            return Ok((Some(old.clone()), None));
                        };
                        // BlockLootSubProvider.createBannerDrop copies the name
                        // and pattern layers into one standing banner.
                        if matches!(
                            edit.as_ref().map(|e| &e.action),
                            Some(events::Action::Harvest(_))
                        ) {
                            packed_drop = Some((stack, false));
                        }
                    }
                } else if old_sign {
                    // Preserve the existing entity on same-block state
                    // changes. Never erase an unsupported sign record.
                    let result = if old.name() == new.name() {
                        current.sign(x, y, z)
                    } else {
                        edited.remove_sign(x, y, z)
                    };
                    if result.is_err() {
                        return Ok((Some(old.clone()), None));
                    }
                }
            }
            let mut drops = Vec::new();
            // Keep slot order, including empty slots. Containers.dropContents
            // samples a position for every slot before splitting each stack.
            let mut contents = Vec::new();
            let mut points = Vec::new();
            if changed_type && crate::chunk::skull(old) {
                let Ok(head) = edited.remove_skull([x, y, z]) else {
                    return Ok((Some(old.clone()), None));
                };
                if loaded.copied {
                    return Ok((Some(old.clone()), None));
                }
                if harvesting {
                    packed_drop = Some((head, false));
                }
            }
            if changed_type && *old.name() == crate::chunk::DAYLIGHT
                && (loaded.copied || edited.remove_music([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if *old.name() == "minecraft:potent_sulfur"
                && (loaded.copied
                    || old.name() != new.name() && edited.remove_potent_sulfur([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if *old.name() == crate::chunk::BEACON
                && (loaded.copied
                    || old.name() != new.name() && edited.remove_beacon([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if *old.name() == crate::chunk::CONDUIT
                && (loaded.copied
                    || old.name() != new.name() && edited.remove_conduit([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if crate::chunk::brush::is_brushable(old)
                && (loaded.copied
                    || old.name() != new.name() && edited.remove_brushable([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if *old.name() == crate::chunk::catalyst::ID
                && (loaded.copied
                    || old.name() != new.name() && edited.remove_catalyst([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *old.name() == "minecraft:bell"
                && (loaded.copied || edited.remove_bell([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if *old.name() == "minecraft:end_portal"
                && protected
                && (loaded.copied || edited.remove_end_portal([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *old.name() == "minecraft:ender_chest"
                && (registry.is_none() || edited.remove_ender_chest(x, y, z).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            let mut chest_roll = None;
            let old_grid = StorageGrid::for_block(old, barrel_rows);
            let new_grid = StorageGrid::for_block(&new, barrel_rows);
            let old_box = old_grid == Some(StorageGrid::SHULKER_BOX);
            let old_variant = crate::chunk::ChestPair::material(old)
                .is_some_and(crate::chunk::ChestPair::named_variant);
            let new_variant = crate::chunk::ChestPair::material(&new)
                .is_some_and(crate::chunk::ChestPair::named_variant);
            let old_dispenser = old_grid.is_some_and(StorageGrid::is_dispenser_menu);
            let new_dispenser = new_grid.is_some_and(StorageGrid::is_dispenser_menu);
            // LevelChunk.setBlockState retains the entity when only
            // properties change. Never drain a chest on waterlogging.
            let keep_storage = (!changed_type || old_variant && new_variant)
                && old_grid.is_some()
                && old_grid.map(StorageGrid::entity_id) == new_grid.map(StorageGrid::entity_id);
            if (keep_storage || old_variant || new_variant || old_dispenser || new_dispenser)
                && (loaded.copied
                    || loaded.writing.strong_count() != 0
                    || registry
                        .as_ref()
                        .is_none_or(|r| r.chunk_metadata(&new).is_none())
                    || keep_storage
                        && !matches!(
                            current.find_block_entity_id([x, y, z], old_grid.unwrap().entity_id()),
                            Ok(Some(_))
                        ))
            {
                return Ok((Some(old.clone()), None));
            }
            let mut bee_release = None;
            if old_hive && old.name() != new.name() {
                let Some(registry) = registry
                    .as_deref()
                    .filter(|_| !loaded.copied && mobs.get().is_some())
                else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(removed) =
                    hive::remove(&mut edited, [x, y, z], old, edit.as_ref(), registry)
                else {
                    return Ok((Some(old.clone()), None));
                };
                packed_drop = removed.item;
                bee_release = removed.release;
            } else if old_box && old.name() != new.name() {
                let Some(registry) = registry.as_deref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(item) = shulker::remove(
                    &mut edited,
                    [x, y, z],
                    old,
                    edit.as_ref().map(|actor| &actor.action),
                    registry,
                    &treasure,
                    matches!(
                        edit.as_ref().map(|actor| &actor.action),
                        Some(events::Action::Harvest(_) | events::Action::Break)
                    ),
                ) else {
                    return Ok((Some(old.clone()), None));
                };
                packed_drop = item;
            } else if let Some(grid) = old_grid.filter(|_| !old_box && !keep_storage) {
                let Some(registry) = &registry else {
                    return Ok((Some(old.clone()), None));
                };
                if (grid.is_barrel()
                    || matches!(
                        grid,
                        StorageGrid::SINGLE_CHEST
                            | StorageGrid::CHEST_HALF
                            | StorageGrid::DISPENSER
                    ))
                    && old.name() != new.name()
                    && !loaded.copied
                {
                    let Ok(roll) = grid.remove_loot(&mut edited, [x, y, z]) else {
                        return Ok((Some(old.clone()), None));
                    };
                    chest_roll = roll;
                }
                if chest_roll.is_none() && (old_variant || old_dispenser
                    || !loaded.copied && old.name() != new.name()
                        && matches!(edit.as_ref().map(|e| &e.action),
                            Some(events::Action::Harvest(_) | events::Action::Break))) {
                    let Ok((slots, name)) = grid.remove_named(&mut edited, [x, y, z], registry)
                    else {
                        return Ok((Some(old.clone()), None));
                    };
                    storage_name = name;
                    contents = slots;
                } else if chest_roll.is_none() {
                    let Ok(slots) = grid.remove(&mut edited, [x, y, z], registry) else {
                        return Ok((Some(old.clone()), None));
                    };
                    contents = slots;
                }
            }
            if changed_type && *old.name() == "minecraft:enchanting_table"
                && (!enchanting || edited.remove_enchanting_table(x, y, z).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if *old.name() == crate::chunk::CRAFTER && old.name() != new.name() {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(crafter) = edited.remove_crafter([x, y, z], registry) else {
                    return Ok((Some(old.clone()), None));
                };
                contents.extend(crafter.slots);
            }
            if old_pot && old.name() != new.name() {
                let Some(registry) = registry.as_deref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(pot) = edited.remove_pot([x, y, z], registry) else {
                    return Ok((Some(old.clone()), None));
                };
                if let Some(events::Action::Harvest(tool)) = edit.as_ref().map(|e| &e.action) {
                    let cracked = old.property("cracked").is_some_and(|v| *v == "true")
                        || tool.as_ref().is_some_and(crate::chunk::pot::shatters);
                    drops.extend(pot.harvest(cracked)?);
                }
                // Share only the post-veto roll, never parse the pot as a chest.
                chest_roll = pot.roll;
                contents.push(pot.item);
            }
            if crate::chunk::WoodenShelf::block(old) && old.name() != new.name() {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(shelf) = edited.remove_wooden_shelf([x, y, z], registry) else {
                    return Ok((Some(old.clone()), None));
                };
                contents.extend(shelf.slots);
            }
            if *old.name() == crate::chunk::SHELF {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                if old.name() != new.name() {
                    let Ok(shelf) = edited.remove_shelf(x, y, z, registry) else {
                        return Ok((Some(old.clone()), None));
                    };
                    contents.extend(shelf.slots);
                } else if crate::chunk::Shelf::OCCUPIED
                    .iter()
                    .any(|&key| old.property(key) != new.property(key))
                {
                    return Ok((Some(old.clone()), None));
                }
            }
            if crate::chunk::Campfire::block(old) && old.name() != new.name() {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(campfire) = edited.remove_campfire([x, y, z], registry) else {
                    return Ok((Some(old.clone()), None));
                };
                contents.extend(campfire.slots);
            }
            // JukeboxBlockEntity and LecternBlockEntity eject the record or
            // book separately from loot, including on a creative break.
            let mut removed_book = None;
            if *old.name() == crate::chunk::JUKEBOX {
                if old.name() != new.name() {
                    let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                        return Ok((Some(old.clone()), None));
                    };
                    let Ok(jukebox) = edited.remove_jukebox([x, y, z], registry) else {
                        return Ok((Some(old.clone()), None));
                    };
                    if let Some(record) = jukebox.record {
                        removed_book = Some((jukebox::drop_origin([x, y, z])?, record));
                    }
                } else if old.property("has_record") != new.property("has_record") {
                    return Ok((Some(old.clone()), None));
                }
            }
            if *old.name() == crate::chunk::LECTERN {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                if old.name() != new.name() {
                    let Ok(stand) = edited.remove_lectern(x, y, z, registry) else {
                        return Ok((Some(old.clone()), None));
                    };
                    if let Some(book) = stand.book {
                        let (dx, dz) = match old
                            .property("facing")
                            .map(|v| v.to_string_lossy())
                            .as_deref()
                        {
                            Some("south") => (0., 0.25),
                            Some("west") => (-0.25, 0.),
                            Some("east") => (0.25, 0.),
                            _ => (0., -0.25),
                        };
                        let at = [
                            f64::from(x) + 0.5 + dx,
                            f64::from(y) + 1.,
                            f64::from(z) + 0.5 + dz,
                        ];
                        removed_book = Some((at, book));
                    }
                } else if old.property("has_book") != new.property("has_book") {
                    // A state-only edit must not manufacture or hide inventory.
                    return Ok((Some(old.clone()), None));
                }
            }
            let mut protector = None;
            if *old.name() == crate::chunk::heart::ID {
                if loaded.copied || mobs.get().is_none() {
                    return Ok((Some(old.clone()), None));
                }
                if old.name() != new.name() {
                    let Ok(id) = edited.remove_heart([x,y,z]) else {
                        return Ok((Some(old.clone()), None));
                    };
                    let destroyed = matches!(edit.as_ref().map(|e| &e.action), Some(events::Action::Harvest(_) | events::Action::Break));
                    protector = id.map(|uuid| (uuid, destroyed));
                }
            }
            let mut shrieker_warning = None;
            if *old.name() == SHRIEKER {
                let Ok(level) = current.warning([x, y, z]) else {
                    return Ok((Some(old.clone()), None));
                };
                if loaded.copied || mobs.get().is_none() {
                    return Ok((Some(old.clone()), None));
                }
                if old.name() != new.name() {
                    if edited.remove_shrieker([x, y, z]).is_err() {
                        return Ok((Some(old.clone()), None));
                    }
                    // SculkShriekerBlockEntity.preRemoveSideEffects uses the
                    // previous state. A veto or failed save must not respond.
                    if side_effects && level > 0
                        && ["shrieking", "can_summon"]
                            .iter()
                            .all(|key| old.property(key).is_some_and(|v| *v == "true"))
                    {
                        shrieker_warning = Some(level);
                    }
                }
            }
            if *old.name() == crate::chunk::HOPPER && old.name() != new.name() {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(hopper) = edited.remove_hopper(x, y, z, registry) else {
                    return Ok((Some(old.clone()), None));
                };
                contents.extend(hopper.slots);
            }
            if changed_type && *old.name() == crate::brewing::STAND {
                let Some(registry) = registry.as_ref().filter(|_| brewing) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(stand) = edited.remove_brewing_stand(x, y, z, registry) else {
                    return Ok((Some(old.clone()), None));
                };
                contents.extend(stand.slots().iter().cloned());
            }
            if changed_type && old_furnace.is_some() {
                let Some(registry) = registry.as_ref().filter(|_| cooking) else {
                    return Ok((Some(old.clone()), None));
                };
                let Ok(mut furnace) = edited.remove_furnace(x, y, z, registry) else {
                    return Ok((Some(old.clone()), None));
                };
                contents.extend_from_slice(furnace.slots());
                if side_effects {
                    points = furnace
                        .take_experience_awards(ovens.as_deref().unwrap(), &mut reward_random()?);
                }
            }
            if changed_type
                && *old.name() == "minecraft:spawner"
                && (loaded.copied || edited.remove_spawner([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && *old.name() == "minecraft:trial_spawner"
                && (loaded.copied || edited.remove_trial_spawner([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && *old.name() == crate::chunk::vault::ID
                && (loaded.copied || edited.remove_vault([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && circuit::sensor(old)
                && (loaded.copied
                    || circuit::remove_sensor(
                        &mut edited,
                        [x, y, z],
                        &old.name().to_string_lossy(),
                    )
                    .is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && *old.name() == "minecraft:comparator"
                && (circuit.get().is_none() || edited.remove_comparator([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            edited
                .set_block(x, y, z, new.clone())
                .map_err(io::Error::other)?;
            if changed_type && crate::chunk::Hive::is_hive(&new.name().to_string_lossy()) {
                let Some(registry) = registry
                    .as_deref()
                    .filter(|_| !loaded.copied && mobs.get().is_some())
                else {
                    return Ok((Some(old.clone()), None));
                };
                if hive::place(&mut edited, [x, y, z], &new, edit.as_ref(), registry).is_err() {
                    return Ok((Some(old.clone()), None));
                }
            }
            if new_statue && !old_statue {
                let name = match edit.as_ref().map(|e| &e.action) {
                    Some(events::Action::Place(placement)) => {
                        let item = &placement.item;
                        if *new.name() != item.id.as_str()
                            || item.statue_pose().ok() != crate::chunk::statue::pose(&new)
                                .ok().map(|i| crate::chunk::statue::POSES[i])
                            || item.components().iter().any(|(k, _)| {
                                *k != crate::anvil::CUSTOM_NAME
                                    && *k != crate::player_data::Item::BLOCK_STATE
                                    && !crate::consumption::custom::use_only(&k.to_string_lossy())
                            })
                        {
                            return Ok((Some(old.clone()), None));
                        }
                        item.custom_name()
                    }
                    None => None,
                    _ => return Ok((Some(old.clone()), None)),
                };
                if edited.place_statue([x, y, z], name.as_deref()).is_err() {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type && (new_banner || *new.name() == crate::chunk::pot::ID) {
                let item = match edit.as_ref().map(|e| &e.action) {
                    Some(events::Action::Place(placement)) => Some(&placement.item),
                    None => None,
                    _ => return Ok((Some(old.clone()), None)),
                };
                let Some(registry) = registry.as_deref() else {
                    return Ok((Some(old.clone()), None));
                };
                let placed = if new_banner {
                    edited.place_banner([x, y, z], item, registry)
                } else if !loaded.copied {
                    edited.place_pot([x, y, z], item, registry)
                } else {
                    return Ok((Some(old.clone()), None));
                };
                if placed.is_err() {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type && new_sign && edited.set_sign(x, y, z, &Sign::default()).is_err() {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *new.name() == "minecraft:spawner" {
                let Some(sim) = mobs.get().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                if edited.place_spawner([x, y, z], &sim.spawner_settings()).is_err() {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type
                && *new.name() == "minecraft:trial_spawner"
                && (loaded.copied || edited.place_trial_spawner([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && *new.name() == crate::chunk::vault::ID
                && (loaded.copied || edited.place_vault([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && circuit::sensor(&new)
                && (loaded.copied
                    || circuit.get().is_none()
                    || circuit::new_sensor(&mut edited, [x, y, z], &new.name().to_string_lossy())
                        .is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && *new.name() == "minecraft:comparator"
                && (circuit.get().is_none() || edited.set_comparator_output([x, y, z], 0).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *new.name() == "minecraft:bell"
                && (loaded.copied || !edited.set_bell([x, y, z])?)
            {
                return Ok((Some(old.clone()), None));
            }
            if *new.name() == "minecraft:end_portal"
                && (loaded.copied
                    || !current.bed_space([x, y, z])
                    || !edited.set_end_portal([x, y, z])?)
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *new.name() == "minecraft:ender_chest"
                && (registry.is_none() || edited.set_ender_chest(x, y, z).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if let Some(grid) = new_grid.filter(|_| !keep_storage) {
                let Some(registry) = &registry else {
                    return Ok((Some(old.clone()), None));
                };
                let new_label = changed_type && !grid.is_shulker()
                    && matches!(edit.as_ref().map(|e| &e.action),
                        Some(events::Action::Place(placement)) if placement.item.custom_name().is_some());
                if new_label && loaded.copied {
                    return Ok((Some(old.clone()), None));
                }
                if new_variant || new_dispenser || new_label {
                    let item = match edit.as_ref().map(|e| &e.action) {
                        Some(events::Action::Place(placement)) => Some(&placement.item),
                        None => None,
                        _ => return Ok((Some(old.clone()), None)),
                    };
                    if grid.place_named(&mut edited, [x, y, z], item, registry).is_err() {
                        return Ok((Some(old.clone()), None));
                    }
                } else if grid == StorageGrid::SHULKER_BOX {
                    if loaded.copied
                        || changed_type
                            && shulker::place(
                                &mut edited,
                                [x, y, z],
                                &new,
                                edit.as_ref().map(|actor| &actor.action),
                                registry,
                            )
                            .is_err()
                    {
                        return Ok((Some(old.clone()), None));
                    }
                } else if grid
                    .write(
                        &mut edited,
                        [x, y, z],
                        &vec![None; grid.capacity()],
                        registry,
                    )
                    .is_err()
                {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type && *new.name() == "minecraft:enchanting_table"
                && (!enchanting || edited.set_enchanting_table(x, y, z).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && crate::chunk::brush::is_brushable(&new)
                && (loaded.copied || !matches!(edited.add_brushable([x, y, z]), Ok(true)))
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && *new.name() == crate::chunk::heart::ID
                && (loaded.copied || mobs.get().is_none() || !matches!(edited.add_heart([x,y,z]), Ok(true)))
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type
                && *new.name() == crate::chunk::catalyst::ID
                && (loaded.copied || !matches!(edited.add_catalyst([x, y, z]), Ok(true)))
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && crate::chunk::WoodenShelf::block(&new)
                && (loaded.copied || !matches!(edited.add_wooden_shelf([x, y, z]), Ok(true)))
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *new.name() == crate::chunk::SHELF {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                if crate::chunk::Shelf::OCCUPIED
                    .iter()
                    .any(|&key| new.property(key).is_some_and(|v| *v == "true"))
                    || edited
                        .set_shelf(x, y, z, &crate::chunk::Shelf::default(), registry)
                        .is_err()
                {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type && *new.name() == crate::chunk::CRAFTER {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                let crafter = crate::chunk::Crafter {
                    triggered: new.property("triggered").is_some_and(|v| *v == "true"),
                    ..Default::default()
                };
                if edited.set_crafter([x, y, z], &crafter, registry).is_err() {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type && (*new.name() == crate::chunk::DAYLIGHT || crate::chunk::skull(&new)) {
                let held = match edit.as_ref().map(|e| &e.action) {
                    Some(events::Action::Place(place)) => Some(&place.item),
                    None => None,
                    _ => return Ok((Some(old.clone()), None)),
                };
                if loaded.copied || edited.place_music([x, y, z], held).is_err() {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type && *new.name() == "minecraft:potent_sulfur"
                && (loaded.copied || edited.add_potent_sulfur([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *new.name() == crate::chunk::BEACON
                && (loaded.copied || edited.place_beacon([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *new.name() == crate::chunk::CONDUIT
                && (loaded.copied || edited.place_conduit([x, y, z]).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && crate::chunk::Campfire::block(&new)
                && (loaded.copied || !matches!(edited.add_campfire([x,y,z]),Ok(true)))
            {
                return Ok((Some(old.clone()), None));
            }
            if changed_type && *new.name() == crate::chunk::JUKEBOX {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                if new.property("has_record").is_some_and(|v| *v == "true")
                    || edited.set_jukebox([x, y, z], &crate::chunk::Jukebox::default(), registry).is_err()
                {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type && *new.name() == crate::chunk::LECTERN {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                if new.property("has_book").is_some_and(|v| *v == "true")
                    || edited
                        .set_lectern(x, y, z, &crate::chunk::Lectern::default(), registry)
                        .is_err()
                {
                    return Ok((Some(old.clone()), None));
                }
            }
            if changed_type
                && *new.name() == SHRIEKER
                && (loaded.copied
                    || mobs.get().is_none()
                    || !matches!(edited.add_shrieker([x, y, z]), Ok(true)))
            {
                return Ok((Some(old.clone()), None));
            }
            if *new.name() == crate::chunk::HOPPER && old.name() != new.name() {
                let Some(registry) = registry.as_ref().filter(|_| !loaded.copied) else {
                    return Ok((Some(old.clone()), None));
                };
                edited.set_hopper(x, y, z, &crate::chunk::Hopper::default(), registry)?;
            }
            if changed_type && *new.name() == crate::brewing::STAND {
                let Some(registry) = registry.as_ref().filter(|_| brewing) else {
                    return Ok((Some(old.clone()), None));
                };
                edited.set_brewing_stand(
                    x,
                    y,
                    z,
                    &crate::brewing::BrewingStand::default(),
                    registry,
                )?;
            }
            if changed_type && let Some(kind) = FurnaceKind::from_block(&new.name().to_string_lossy()) {
                let Some(registry) = registry.as_ref().filter(|_| cooking) else {
                    return Ok((Some(old.clone()), None));
                };
                edited.set_furnace(x, y, z, &Furnace::new(kind), registry)?;
            }
            if let Some(events::Action::Place(placement)) = edit.as_ref().map(|e| &e.action)
                && placement.item.custom_name().is_some()
                && ChunkData::nameable_machine(&placement.item.id)
                && (loaded.copied || !changed_type
                    || edited.place_machine_name([x,y,z], &placement.item).is_err())
            {
                return Ok((Some(old.clone()), None));
            }
            if let Some(events::Action::Place(placement)) = edit.as_ref().map(|e| &e.action)
                && placement.item.has_container()
                && !placement.item.is_shulker_box()
                && (loaded.copied || !changed_type || keep_storage
                    || registry.as_deref().is_none_or(|r| {
                        edited.fill_from_item([x, y, z], &placement.item, r, barrel_rows).is_err()
                    }))
            {
                return Ok((Some(old.clone()), None));
            }
            let revision = edited.block_revision();
            let here = [x, y, z];
            let former = crate::chunk::ChestPair::from_half(here, old);
            let next = crate::chunk::ChestPair::from_half(here, &new);
            let bed = crate::chunk::Bed::is_pair(&old.name().to_string_lossy())
                || crate::chunk::Bed::is_pair(&new.name().to_string_lossy());
            let copied = loaded.copied;
            let door = if [old, &new].iter().any(|state| {
                crate::redstone::kind(&state.name().to_string_lossy())
                    == crate::redstone::Kind::Door
            }) {
                if bed || former.is_some() || next.is_some() {
                    return Ok((Some(old.clone()), None));
                }
                let placement = match edit.as_ref().map(|e| &e.action) {
                    Some(events::Action::Place(placement)) => Some(placement),
                    _ => None,
                };
                let Some(change) = circuit.get().and_then(|power| {
                    power.prepare_door(chunks, &mut edited, here, old, &new, placement)
                }) else {
                    return Ok((Some(old.clone()), None));
                };
                Some(Partner::Door(change))
            } else {
                None
            };
            let signs = if let Some(registry) = registry.as_deref() {
                let Some(batch) = signs::Detachments::prepare(
                    chunks,
                    center,
                    &mut edited,
                    here,
                    registry,
                    flow.get(),
                ) else {
                    return Ok((Some(old.clone()), None));
                };
                batch
            } else {
                signs::Detachments::default()
            };
            let remove_arm = *old.name() == crate::redstone::piston::HEAD
                || ((*old.name() == crate::redstone::piston::NORMAL
                    || *old.name() == crate::redstone::piston::STICKY)
                    && old.property("extended").is_some_and(|flag| *flag == "true"));
            let partner = if remove_arm && old.name() != new.name() {
                let Some(registry) = registry.as_deref() else {
                    return Ok((Some(old.clone()), None));
                };
                if bed || door.is_some() || next.is_some() {
                    return Ok((Some(old.clone()), None));
                }
                match bed_pair::PartnerEdit::piston(
                    chunks,
                    &mut edited,
                    here,
                    old,
                    registry,
                    &build_range,
                )? {
                    bed_pair::PistonPair::Unavailable => return Ok((Some(old.clone()), None)),
                    bed_pair::PistonPair::Separate => None,
                    bed_pair::PistonPair::Paired(change) => {
                        let [px, _, pz] = change.pos;
                        if !visible(center, ChunkPos::new(px >> 4, pz >> 4))
                            || edit.as_ref().is_some_and(|e| {
                                protection
                                    .as_ref()
                                    .is_some_and(|p| p.applies(change.pos, e.uuid))
                            })
                        {
                            return Ok((Some(old.clone()), None));
                        }
                        Some(Partner::Piston(change))
                    }
                }
            } else if bed {
                let Some(registry) = registry.as_ref() else {
                    return Ok((Some(old.clone()), None));
                };
                if former.is_some() || next.is_some() {
                    return Ok((Some(old.clone()), None));
                }
                if let Some(pair) = crate::chunk::Bed::from_half(here, &new) {
                    if pair.foot != here
                        || !visible(center, ChunkPos::new(pair.head[0] >> 4, pair.head[2] >> 4))
                        || edit.as_ref().is_some_and(|e| protection.as_ref().is_some_and(|p| p.applies(pair.head, e.uuid)))
                    {
                        return Ok((Some(old.clone()), None));
                    }
                    let Some(change) = Partner::place_bed(chunks, &mut edited, pair, registry)? else {
                        return Ok((Some(old.clone()), None));
                    };
                    Some(change)
                } else {
                    let Some(change) =
                        bed_pair::PartnerEdit::prepare(chunks, &mut edited, here, old, &new, registry)?
                    else {
                        return Ok((Some(old.clone()), None));
                    };
                    let [px, _, pz] = change.pos;
                    if !visible(center, ChunkPos::new(px >> 4, pz >> 4)) {
                        return Ok((Some(old.clone()), None));
                    }
                    Some(Partner::Bed(change))
                }
            } else if former.is_some() && former == next {
                // An unchanged pair does not require a second owner edit.
                None
            } else if let Some(pair) = former.or(next) {
                let Some(registry) = registry.as_ref() else {
                    return Ok((Some(old.clone()), None));
                };
                let [other_x, _, other_z] = pair.partner(here).unwrap();
                if former.is_some() && next.is_some()
                    || !visible(center, ChunkPos::new(other_x >> 4, other_z >> 4))
                {
                    return Ok((Some(old.clone()), None));
                }
                let placed_item = match edit.as_ref().map(|e| &e.action) {
                    Some(events::Action::Place(placement)) => Some(placement.item.id.as_str()),
                    _ => None,
                };
                if (old_variant || new_variant)
                    && edit.as_ref().is_some_and(|e| {
                        protection
                            .as_ref()
                            .is_some_and(|p| p.applies([other_x, y, other_z], e.uuid))
                    })
                {
                    return Ok((Some(old.clone()), None));
                }
                let Some(change) = double_chest::PartnerEdit::prepare(
                    chunks,
                    &mut edited,
                    here,
                    pair,
                    next.is_some(),
                    placed_item,
                    registry,
                )?
                else {
                    return Ok((Some(old.clone()), None));
                };
                Some(Partner::Chest(change))
            } else if changed_type && !copied && door.is_none()
                && matches!(edit.as_ref().map(|e| &e.action), Some(events::Action::Harvest(_) | events::Action::Break | events::Action::Place(_)))
                && let Some((other, replacement)) = farming::plant_partner(&edited, here, old)
            {
                Some(Partner::Plant(circuit::DoorEdit::stage(
                    &mut edited, other, replacement,
                )?))
            } else {
                door
            };
            // ServerPlayerGameMode initializes the listener's XP before
            // dispatch. Sample once using the pre-wear tool, including
            // enchantments. Creative and ineligible harvests default to 0.
            let mut rewards = BreakRewards {
                drop_items: true,
                experience: 0,
            };
            if let Some(events::Action::Harvest(tool)) = edit.as_ref().map(|actor| &actor.action)
                && let Some(tables) = &loot
            {
                rewards.experience = tables
                    .experience(
                        &ground.get().unwrap().registry,
                        old,
                        tool.as_ref(),
                        &mut reward_random()?,
                    )
                    .unwrap_or(0);
            }
            let mut drop_event = None;
            if let Some(action) = bucket {
                if action.drops
                    && let Some(tables) = &loot
                    && let Some(items) = tables.drops_with_random(
                        &ground.get().unwrap().registry,
                        old,
                        None,
                        &mut reward_random()?,
                    )
                {
                    drops.extend(items);
                }
            } else if let Some(actor) = &edit
                && cauldron.is_none()
                && (events.is_some() || break_events.is_some() || block_drop_events.is_some())
            {
                let event = BlockEvent {
                    player: actor.player.clone(),
                    uuid: actor.uuid,
                    pos: [x, y, z],
                    old: old.clone(),
                    new: new.clone(),
                    place: match &actor.action {
                        events::Action::Place(placement) => Some(placement.clone()),
                        _ => None,
                    },
                    chunk: current.clone(),
                    owner,
                };
                if event.place.is_none()
                    && let Some(handler) = block_drop_events
                {
                    drop_event = Some((handler, event.clone()));
                }
                if event.place.is_none()
                    && let Some(handler) = break_events
                {
                    let Some(approved) = handler(event, rewards) else {
                        return Ok((Some(old.clone()), None));
                    };
                    rewards = approved;
                } else if let Some(handler) = events
                    && !handler(event)
                {
                    return Ok((Some(old.clone()), None));
                }
            }
            // A veto above must not roll the deferred inventory, especially
            // when the chest uses the world's shared zero-seed stream.
            if side_effects && let Some(roll) = chest_roll {
                let registry = registry
                    .as_deref()
                    .expect("chest removal requires a registry");
                let table = roll.table.key();
                let capacity = if old_pot { 1 } else {
                    old_grid.map_or(crate::chunk::CHEST_SLOTS, StorageGrid::capacity)
                };
                let active_loot = datapacks.read().unwrap().tables.loot.clone();
                let slots = match active_loot.filter(|loot| loot.contains_datapack_table(table)) {
                    Some(loot) => {
                        let seed = if roll.seed == 0 {
                            use crate::random::RandomSource;
                            reward_random()?.next_long()
                        } else {
                            roll.seed
                        };
                        let mut random = crate::random::LegacyRandomSource::new(seed);
                        let items = loot.roll_datapack(table, registry, &mut random)
                            .transpose()?.unwrap_or_default();
                        treasure.fill_edited(&current, here, capacity, table, None, &mut random, items)
                    }
                    None => treasure.roll_removal(&current, here, roll, capacity, registry, None),
                };
                let slots = match slots {
                    Ok(slots) => slots,
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                        return Ok((Some(old.clone()), None));
                    }
                    Err(e) => return Err(e),
                };
                contents = slots;
            }
            let origin = if old_furnace.is_some() {
                crate::experience::OrbOrigin::Furnace(None)
            } else {
                crate::experience::OrbOrigin::BlockBreak(edit.as_ref().map(|actor| actor.uuid))
            };
            if rewards.experience > 0 {
                points.push(rewards.experience);
            }
            // CreakingHeartBlock.playerWillDestroy awards natural-heart XP
            // independently of tool enchantments and the block loot table.
            if harvesting && *old.name() == crate::chunk::heart::ID
                && old.property("natural").is_some_and(|v| *v == "true")
            {
                points.push(farming::precipitation::with_level_random(|random| {
                    use crate::random::RandomSource;
                    Ok(random.next_int_inclusive(20, 24))
                })?);
            }
            // playerWillDestroy primes unstable TNT after a successful
            // break event. A prime veto does not cancel the break itself.
            let primed = if harvesting && *old.name() == mobs::tnt::ID
                && old.property("unstable").is_some_and(|v| *v == "true")
                && chunks.get(&pos).is_some_and(|l| !l.copied)
                && let Some(sim) = mobs.get()
                && sim.clock.rules().tnt_explodes
                && let Some(player) = edit.as_ref().and_then(|actor| sim.players.current_id(actor.uuid))
                && sim.tnt_event(&current, here, crate::play::TntAction::BlockBreak(player)).is_some()
            {
                Some(sim.new_tnt(here, None, false)?)
            } else {
                None
            };
            // InfestedBlock.spawnAfterBreak only runs from an approved
            // survival harvest. None of the hosts require a correct tool.
            let infestation = if rewards.drop_items
                && chunks.get(&pos).is_some_and(|c| !c.copied)
                && let Some(events::Action::Harvest(tool)) =
                    edit.as_ref().map(|actor| &actor.action)
                && tool
                    .as_ref()
                    .is_none_or(|stack| stack.enchantment("minecraft:silk_touch") == 0)
                && let Some(sim) = mobs.get()
            {
                sim.stage_infestation(here, old)?.map(Box::new)
            } else {
                None
            };
            let mut drop_pos = here;
            if !rewards.drop_items {
                drops.clear();
            } else if !old_box
                && !old_hive
                && !old_banner
                && !old_statue
                && !crate::chunk::skull(old)
                && !old_pot
                && let Some(events::PlayerEdit {
                    action: events::Action::Harvest(tool),
                    ..
                }) = edit
                && let Some(tables) = &loot
            {
                let mut random = reward_random()?;
                // Only the bed head, lower door and piston base carry loot.
                // Mining the other half removes both in one transaction.
                let harvest = match &partner {
                    Some(Partner::Bed(other))
                        if old.property("part").is_none_or(|v| *v == "foot") =>
                    {
                        &other.previous
                    }
                    Some(Partner::Piston(other))
                        if *old.name() == crate::redstone::piston::HEAD =>
                    {
                        drop_pos = other.pos;
                        &other.previous
                    }
                    Some(Partner::Door(other) | Partner::Plant(other)) if other.pos[1] < y => {
                        drop_pos = other.pos;
                        &other.previous
                    }
                    _ => old,
                };
                let seeds = if matches!(partner.as_ref(), Some(Partner::Plant(_))) {
                    farming::seed_drops(harvest, tool.as_ref(), &mut random)?
                } else {
                    None
                };
                if let Some(mut items) = seeds.or_else(|| tables.drops_with_random(
                    &ground.get().unwrap().registry,
                    harvest,
                    tool.as_ref(),
                    &mut random,
                )) {
                    if let Some(name) = storage_name.as_deref()
                        && let Some(storage) = items
                            .iter_mut()
                            .find(|item| *old.name() == item.id.as_str())
                    {
                        storage.set_custom_name(Some(name))?;
                    }
                    drops.extend(items);
                }
            }
            let block_drops = time.as_ref().is_none_or(|clock| clock.rules().block_drops);
            if !block_drops {
                drops.clear();
                points.clear();
            }
            let mut source = ground::Source::Block(drop_pos);
            if rewards.drop_items
                && let Some((stack, creative)) = packed_drop
            {
                // ShulkerBoxBlock and BeehiveBlock create creative drops
                // directly. Only BeehiveBlock also checks BLOCK_DROPS.
                if creative {
                    let offset = if old_hive { 0. } else { 0.5 };
                    source = ground::Source::Mob(here.map(|v| f64::from(v) + offset));
                }
                if creative && !old_hive || block_drops {
                    if ground.get().is_none() {
                        return Ok((Some(old.clone()), None));
                    }
                    drops.push(stack);
                }
            }
            // ServerPlayerGameMode captures all item additions across
            // removeBlock and playerDestroy. Ejected inventories, records
            // and lectern books bypass BLOCK_DROPS, but are still part of
            // the one cancellable BlockDropItemEvent preceding publication.
            let mut batch = Vec::new();
            if side_effects && rewards.drop_items && (!contents.is_empty() || removed_book.is_some()) {
                let Some(items) = ground.get() else {
                    return Ok((Some(old.clone()), None));
                };
                if !contents.is_empty() {
                    batch = farming::precipitation::with_level_random(|random| {
                        items.scatter_contents(chunks, here.map(f64::from), &contents, random)
                    })?;
                }
                if let Some((at, book)) = removed_book {
                    batch.extend(items.prepare(chunks, ground::Source::Mob(at), vec![book])?);
                }
            }
            if !drops.is_empty() {
                batch.extend(ground.get().unwrap().prepare(chunks, source, drops)?);
            }
            if rewards.drop_items
                && let Some((handler, event)) = drop_event
            {
                handler(event, &batch).apply(&mut batch, &ground.get().unwrap().registry);
            }
            // Shape drops are separate from the clicked block's loot
            // and its BlockDropItemEvent, including for creative edits.
            if block_drops && let (Some(ground), Some(loot)) = (ground.get(), &loot) {
                signs.drops(chunks, ground, loot, &mut batch)?;
            }
            let token = chunks.get_mut(&pos).unwrap().begin_write();
            Ok((
                Some(new),
                Some(PreparedEdit {
                    chunk: edited,
                    previous: old.clone(),
                    revision,
                    partner,
                    signs,
                    infestation,
                    primed,
                    bee_release,
                    removed_beacon: (changed_type && *old.name() == crate::chunk::BEACON)
                        .then(|| current.clone()),
                    shrieker_warning,
                    protector,
                    drops: batch,
                    points,
                    origin,
                    reply,
                    token,
                }),
            ))
        })??;
        if let Some(PreparedEdit {
            chunk: value,
            drops,
            points,
            origin,
            token: _token,
            reply,
            revision,
            partner,
            mut signs,
            infestation,
            primed,
            bee_release,
            removed_beacon,
            shrieker_warning,
            protector,
            previous,
        }) = updated
        {
            // CraftEventFactory ignores the return value of snapshot.place.
            // A listener can keep the old level and still allow the item
            // exchange, without notifying observers or writing the chunk.
            if self.cauldron_events.is_some()
                && block.as_ref() == Some(&previous)
                && crate::fluids::containers::is_cauldron(&previous)
            {
                return Ok((None, Some(reply)));
            }
            let mut records = vec![&value];
            records.extend(signs.extra());
            records.extend(partner.as_ref().and_then(Partner::extra));
            let receipt = match self.save.stage_edit(&records) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok((None, None)),
                result => result?,
            };
            let state = block.unwrap();
            let seams = self.sign_seams.clone();
            seams.configure(self, &signs);
            let ground = self.ground.clone();
            let liquid = self.liquid.clone();
            let circuit = self.circuit.clone();
            let mobs = self.mobs.clone();
            let live = self.live.clone();
            receipt.commit(self, view.center, move |chunks, installed| {
                let loaded = chunks.get_mut(&pos).expect("view ticket pins edited chunk");
                loaded.forget_barrel([x, y, z]);
                loaded.forget_lid([x, y, z]);
                loaded.replace(Arc::new(value));
                if *state.name() == farming::turtle::EGGS
                    && state.name() != previous.name()
                    && loaded
                        .chunk
                        .read()
                        .unwrap()
                        .block(x, y - 1, z)
                        .is_some_and(|b| crate::mobs::Kind::turtle_sand(b.name()))
                {
                    loaded.effects.level_event_data([x, y, z], 2012, 15);
                }
                if harvesting
                    && *previous.name() == farming::turtle::EGGS
                    && let Some(sim) = mobs.get()
                {
                    farming::turtle::break_sound(sim, [x, y, z]);
                }
                // The second state may have incremented the same chunk's
                // revision. Each update must retain its own sequence number.
                if let Some(
                    Partner::Door(edit) | Partner::Plant(edit) | Partner::BedHead(edit, None),
                ) = &partner
                {
                    edit.publish(loaded, [x, y, z], &previous, &state, revision);
                } else {
                    loaded.broadcast_at([x, y, z], &previous, &state, false, revision);
                }
                signs.publish(chunks);
                seams.commit([x, y, z], &mut signs);
                let mut updated_pair = None;
                match partner {
                    Some(Partner::Chest(edit)) => edit.publish(chunks),
                    Some(Partner::BedHead(edit, Some((data, _token)))) => {
                        let loaded = chunks.get_mut(&data.pos()).unwrap();
                        loaded.replace(Arc::new(*data));
                        loaded.publish(edit.pos, &edit.previous, &edit.state);
                        updated_pair = Some((edit.pos, edit.previous));
                    }
                    Some(
                        Partner::Door(edit) | Partner::Plant(edit) | Partner::BedHead(edit, None),
                    ) => updated_pair = Some((edit.pos, edit.previous)),
                    Some(Partner::Bed(edit) | Partner::Piston(edit)) => {
                        updated_pair = Some((edit.pos, edit.previous.clone()));
                        edit.publish(chunks);
                    }
                    None => {}
                }
                installed.done();
                // Block.playerWillDestroy ignores line of sight. Only the
                // player-broken block counts, even for a two-part container.
                if let Some((uuid, "minecraft:block_destroy")) = vibration
                    && let Some(sim) = mobs.get()
                    && sim
                        .registry
                        .id("minecraft:block", &previous.name().to_string_lossy())
                        .is_some_and(|id| sim.piglin_guarded.contains(&id))
                    && let Some(actor) = sim.players.current_id(uuid)
                {
                    sim.anger_piglins(chunks, actor, false);
                }
                if let (Some(tnt), Some(sim)) = (primed, mobs.get()) {
                    sim.publish_tnt(vec![tnt]);
                    sim.tnt_sound(chunks, [x, y, z], None);
                }
                if let (Some((uuid, bucket)), Some(sim)) = (fish, mobs.get()) {
                    sim.release_fish(
                        chunks,
                        &live,
                        [x, y, z],
                        &bucket,
                        sim.players.current_id(uuid),
                        false,
                    )?;
                }
                if *previous.name() == crate::chunk::JUKEBOX
                    && previous.name() != state.name()
                    && let Some(sim) = mobs.get()
                {
                    jukebox::stop(sim, chunks, &live, circuit.get(), [x, y, z]);
                }
                if let (Some(snapshot), Some(sim)) = (removed_beacon, mobs.get()) {
                    sim.beacon_removed([x, y, z], snapshot);
                }
                if let (Some((id, destroyed)), Some(sim)) = (protector, mobs.get()) {
                    sim.remove_protector(&live, [x, y, z], id, destroyed);
                }
                if let (Some(level), Some(sim)) = (shrieker_warning, mobs.get()) {
                    sim.shrieker_response(chunks, &live, [x, y, z], level)?;
                }
                if state.name() != previous.name()
                    && farming::golem::head(&state)
                    && let (Some(sim), Some(ground)) = (mobs.get(), ground.get())
                {
                    farming::golem::construct(sim, chunks, ground, liquid.get(), [x, y, z])?;
                }
                if let (Some(release), Some(sim)) = (bee_release, mobs.get()) {
                    let player = sim.players.current_id(release.player);
                    sim.broken_hive(chunks, [x, y, z], &previous, release.hive, player, false)?;
                }
                if let (Some(mob), Some(sim)) = (infestation, mobs.get()) {
                    sim.release_silverfish(chunks, *mob);
                }
                if let Some(flow) = liquid.get() {
                    flow.notify(chunks, ground.get().unwrap(), [x, y, z])?;
                    for (at, _) in signs.updates() {
                        flow.notify(chunks, ground.get().unwrap(), at)?;
                    }
                    if let Some((at, _)) = &updated_pair {
                        flow.notify(chunks, ground.get().unwrap(), *at)?;
                    }
                }
                if let Some(power) = circuit.get() {
                    use crate::chunk_wire::ChunkIds;
                    let ground = ground.get().unwrap();
                    if matches!(vibration, Some((_, "minecraft:fluid_place")))
                        && let Some(cue) = liquid::waterlogging_sound(&previous, &state)
                    {
                        liquid::waterlogging_feedback(
                            chunks,
                            power,
                            &ground.registry,
                            [x, y, z],
                            cue,
                        );
                    }
                    // TripWireBlock.playerWillDestroy changes the state's
                    // DISARMED flag with UPDATE_NONE, after the break veto.
                    // Only the removal physics consume this transient state.
                    let removed = if disarm {
                        ground
                            .registry
                            .block_id(&previous.clone().with_property("disarmed", "true"))
                    } else {
                        ground.registry.block_id(&previous)
                    };
                    power.notify(chunks, ground, [x, y, z], removed)?;
                    for (at, old_id) in signs.updates() {
                        power.notify(chunks, ground, at, Some(old_id))?;
                    }
                    if let Some((at, old)) = &updated_pair {
                        let before = ground.registry.block_id(old);
                        power.notify(chunks, ground, *at, before)?;
                        // Only the clicked block went through the receipt's
                        // staged sign walk. The other door or bed half may
                        // have supported a different sign on its own.
                        if let Some(id) = before {
                            power.support_loss(chunks, ground, *at, id)?;
                        }
                    }
                    if placing {
                        power.placed(chunks, ground, [x, y, z], &state)?;
                    }
                    if let Some((uuid, event)) = vibration {
                        let affected = if event == "minecraft:block_destroy" {
                            &previous
                        } else {
                            &state
                        };
                        power.block_event(chunks, [x, y, z], event, uuid, affected);
                    }
                }
                // ItemStack.useOn checks the placed skull after the
                // placement listener and neighbor updates have run.
                if placing
                    && previous.name() != state.name()
                    && farming::golem::wither::head(&state)
                    && let (Some(sim), Some(ground)) = (mobs.get(), ground.get())
                {
                    farming::golem::wither::construct(
                        sim,
                        chunks,
                        ground,
                        liquid.get(),
                        [x, y, z],
                    )?;
                }
                if !drops.is_empty() {
                    ground.get().unwrap().publish(drops);
                }
                if !points.is_empty() {
                    ground.get().unwrap().award(
                        chunks,
                        [x, y, z].map(|v| v as f64 + 0.5),
                        &points,
                        origin,
                    )?;
                }
                Ok::<_, io::Error>(())
            })??;
            // Subscribers, including this session, now have the update.
            return Ok((None, Some(reply)));
        }
        Ok((block, None))
    }
}

impl World {
    /// SpawnEggItem.useOn on a trial spawner retargets the stored entity.
    /// The owner re-reads the live block entity, so a tick that advanced
    /// the spawner after the click is kept rather than overwritten.
    pub(in crate::play) fn configure_trial_spawner(
        &self,
        view: &View,
        pos @ [x, y, z]: [i32; 3],
        expected: Arc<ChunkData>,
        actor: [u8; 16],
        kind: crate::mobs::Kind,
    ) -> io::Result<spawner_egg::Reply> {
        use spawner_egg::Reply;
        let key = ChunkPos::new(x >> 4, z >> 4);
        if self.staged_copy()
            || expected.pos() != key
            || !visible(view.center, key)
            || expected.trial(pos).is_none()
        {
            return Ok(Reply::Denied);
        }
        let _guard = self.files[stripe(key)].lock().unwrap();
        let simulation = self.mobs.clone();
        let protection = self.spawn_protection.clone();
        let (reply, staged) = self.call(view.center, move |chunks| -> io::Result<_> {
            let deny = || Ok((Reply::Denied, None));
            let (Some(sim), Some(loaded)) = (simulation.get(), chunks.get_mut(&key)) else {
                return deny();
            };
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0
                || protection.is_some_and(|p| p.applies(pos, actor))
                || !sim.allowed(kind)
            {
                return deny();
            }
            let current = loaded.chunk.read().unwrap().clone();
            let mut edited = (*current).clone();
            let Some((_, after)) = edited.retarget_trial(pos, kind) else {
                return deny();
            };
            let Some(state) = edited.block(x, y, z).cloned() else {
                return deny();
            };
            if !sim.spawners_enabled() {
                return Ok((Reply::Disabled, None));
            }
            let notify = sim.trial_retargeted(&state, &after)?;
            Ok((
                Reply::Changed,
                Some((Arc::new(edited), notify, loaded.begin_write())),
            ))
        })??;
        if let Some((edited, notify, _token)) = staged {
            self.save.write(&edited)?;
            self.commit(view.center, move |chunks| {
                let loaded = chunks.get_mut(&key).expect("view pins edited spawner");
                loaded.replace(edited);
                notify();
            })?;
        }
        Ok(reply)
    }
}

#[test]
fn runtime_recipe_generations_change_an_existing_crafting_book() -> io::Result<()> {
    use crate::{crafting::RecipeBook, player_data::Item};
    use serde_json::json;

    let directory = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut settings = PlaySettings {
        recipes: Some(Arc::new(RecipeBook::load(crate::crafting::VANILLA_RECIPES, &registry)?)),
        ..Default::default()
    };
    let (world, executor) = World::configured(directory.path(), &settings)?;
    world.configure_datapacks(registry.clone(), &mut settings)?;
    let world = Arc::new(world);
    world.weak.set(Arc::downgrade(&world)).unwrap();
    let access = world.access();
    let book = settings.recipes.as_ref().unwrap();
    let live = world.live_recipes();
    let original = live.get().unwrap();
    let key = "fixture:working_recipe";
    let grid = [Some(Item::new("bedrock", 1)?), None, None, None];
    let recipe = |result| json!({
        "type": "minecraft:crafting_shapeless",
        "ingredients": ["minecraft:bedrock"],
        "result": {"id": result}
    });
    assert!(book.resolve(&grid, &registry)?.is_none());
    let revision = access.edit_runtime_recipes(RuntimeRecipeEdit::Add(key, recipe("minecraft:diamond")))?;
    assert!(revision > 0);
    let added = live.get().unwrap();
    assert!(!Arc::ptr_eq(&original, &added));
    assert_eq!(added.crafting.as_ref().unwrap().displays_for(key).len(), 1);
    assert_eq!(book.resolve(&grid, &registry)?.unwrap().result.id, "minecraft:diamond");
    assert_eq!(access.edit_runtime_recipes(RuntimeRecipeEdit::Add(key, recipe("minecraft:emerald")))?, 0);
    let preferred = "fixture:second_recipe";
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Add(preferred, recipe("minecraft:gold_ingot")))? > 0);
    assert_eq!(book.resolve(&grid, &registry)?.unwrap().recipe, preferred);
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Remove(preferred))? > 0);
    assert_eq!(book.resolve(&grid, &registry)?.unwrap().recipe, key);
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Remove(key))? > revision);
    assert!(book.resolve(&grid, &registry)?.is_none());
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Add(key, recipe("minecraft:emerald")))? > 0);
    assert_eq!(book.resolve(&grid, &registry)?.unwrap().result.id, "minecraft:emerald");
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Reset)? > 0);
    assert!(book.resolve(&grid, &registry)?.is_none());
    let exact = json!({
        "type": "minecraft:crafting_shapeless",
        "ingredients": [{"rustolia_exact": [
            {"id": "minecraft:bedrock", "components": {"minecraft:repair_cost": 3}}
        ]}],
        "result": {"id": "minecraft:diamond"}
    });
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Add(key, exact))? > 0);
    assert!(book.resolve(&grid, &registry)?.is_none());
    let mut exact_grid = grid.clone();
    exact_grid[0] = Some(crate::crafting::recipe_result(&json!({
        "id": "minecraft:bedrock", "components": {"minecraft:repair_cost": 3}
    }), &registry)?);
    assert_eq!(book.resolve(&exact_grid, &registry)?.unwrap().result.id, "minecraft:diamond");
    let before_sync = live.get().unwrap();
    access.edit_runtime_recipes(RuntimeRecipeEdit::Synchronize)?;
    assert!(!Arc::ptr_eq(&before_sync, &live.get().unwrap()));
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Clear)? > 0);
    assert!(book.resolve(&exact_grid, &registry)?.is_none());
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn runtime_predicate_tests_the_candidate_stack_independently_of_its_example() -> io::Result<()> {
    use crate::{crafting::RecipeBook, player_data::Item};
    use serde_json::json;

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut settings = PlaySettings {
        recipes: Some(Arc::new(RecipeBook::load(crate::crafting::VANILLA_RECIPES, &registry)?)),
        paper_events: PaperEvents {
            recipe_predicate: Some(Arc::new(|id, stack| {
                assert_eq!(id, 37);
                stack.id == "minecraft:bedrock" && stack.count == 3
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    let (world, executor) = World::configured(root.path(), &settings)?;
    world.configure_datapacks(registry.clone(), &mut settings)?;
    let world = Arc::new(world);
    world.weak.set(Arc::downgrade(&world)).unwrap();
    let access = world.access();
    let book = settings.recipes.as_ref().unwrap();
    let key = "test:predicate";
    let definition = json!({
        "type": "minecraft:crafting_shapeless",
        "ingredients": [{"rustolia_predicate": 37, "example": {"id": "minecraft:barrier"}}],
        "result": {"id": "minecraft:diamond"}
    });
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Add(key, definition))? > 0);
    for (id, count, matches) in [("barrier", 3, false), ("bedrock", 1, false), ("bedrock", 3, true)] {
        let grid = [Some(Item::new(id, count)?), None, None, None];
        assert_eq!(book.resolve(&grid, &registry)?.is_some(), matches);
    }
    assert!(access.edit_runtime_recipes(RuntimeRecipeEdit::Remove(key))? > 0);
    let grid = [Some(Item::new("bedrock", 3)?), None, None, None];
    assert!(book.resolve(&grid, &registry)?.is_none());
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn configured_initial_datapacks_set_priority_disable_packs_and_survive_restart() -> io::Result<()> {
    use crate::datapack::tests::write_pack;
    use crate::properties::ServerProperties;

    let root = tempfile::tempdir()?;
    let directory = root.path().join("world");
    for id in ["alpha", "disabled", "zeta"] {
        write_pack(&directory, id, None, &[])?;
    }
    let first = ServerProperties::from_bytes(
        b"online-mode=false\nserver-port=0\nserver-ip=127.0.0.1\ninitial-enabled-packs=zeta,vanilla,alpha,disabled\ninitial-disabled-packs=file/disabled\n",
    )?;
    let later = ServerProperties::from_bytes(
        b"online-mode=false\nserver-port=0\nserver-ip=127.0.0.1\ninitial-enabled-packs=vanilla,disabled\ninitial-disabled-packs=zeta\n",
    )?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    for properties in [&first, &later] {
        let world = crate::play::DedicatedWorld {
            root: root.path(),
            properties,
            directory: directory.clone(),
            seed: None,
            java: false,
        };
        let server = crate::play::LocalServer::with_properties(world, registry.clone(), PlaySettings::default())?;
        assert_eq!(server.world.enabled_datapacks(), ["file/zeta", "vanilla", "file/alpha"]);
        let selection = server.world.pack_selection()?;
        assert_eq!(selection.available, ["file/disabled"]);
        assert_eq!(selection.disabled, ["file/disabled"]);
        server.shutdown()?;
    }
    Ok(())
}

#[test]
fn datapack_command_selection_survives_restart_and_a_failed_reload() -> io::Result<()> {
    use crate::datapack::{Placement, place_pack, tests::write_pack};

    let dir = tempfile::tempdir()?;
    let mut settings = PlaySettings::default();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::configured(dir.path(), &settings)?;
    world.configure_datapacks(registry, &mut settings)?;
    for id in ["a", "z", "disabled"] {
        write_pack(dir.path(), id, None, &[])?;
    }
    world.reload_datapacks(|packs| {
        packs.disabled.push("file/disabled".into());
        place_pack(&mut packs.enabled, "file/z", Placement::First)?;
        place_pack(&mut packs.enabled, "file/a", Placement::Last)?;
        Ok(None)
    })?;
    let expected = ["file/z", "vanilla", "file/a"];
    assert_eq!(world.enabled_datapacks(), expected);

    write_pack(dir.path(), "broken", None, &[("test/recipe/bad.json", "{")])?;
    assert!(world.reload_datapacks(|packs| {
        packs.enabled.retain(|id| id != "file/a");
        packs.disabled.push("file/a".into());
        Ok(None)
    }).is_err());
    assert_eq!(world.enabled_datapacks(), expected);
    std::fs::remove_dir_all(dir.path().join("datapacks/broken"))?;
    executor.shutdown().unwrap();
    drop(world);

    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    assert_eq!(world.enabled_datapacks(), expected);
    let selection = world.pack_selection()?;
    assert_eq!(selection.disabled, ["file/disabled"]);
    assert_eq!(selection.available, ["file/disabled"]);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn brewing_reload_replaces_slot_filters_and_rechecks_in_flight_batches() -> io::Result<()> {
    use crate::brewing::{Brewing, BrewingStand, CONTENTS, VANILLA_BREWING};
    use crate::datapack::tests::write_pack;
    use crate::nbt::Tag;
    use crate::player_data::Item;
    use serde_json::json;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let mut settings = PlaySettings {
        brewing: Some(Arc::new(Brewing::load(VANILLA_BREWING, &registry)?)),
        ..PlaySettings::default()
    };
    let (world, executor) = World::configured(dir.path(), &settings)?;
    world.configure_datapacks(registry.clone(), &mut settings)?;
    let tables = settings.brewing.as_deref().unwrap();
    let mut water = Item::new("potion", 1)?;
    water.set_potion("water", &registry)?;
    let mut awkward = Item::new("potion", 1)?;
    awkward.set_potion("awkward", &registry)?;
    let wart = Item::new("nether_wart", 1)?;
    let reagent = Item::new("stick", 1)?;
    let fuel = Item::new("blaze_powder", 1)?;
    let slots = |bottle: Item, reagent: Item| [Some(bottle), None, None, Some(reagent), Some(fuel.clone())];

    let mut previous = BrewingStand::default();
    previous.set_slots(&slots(water.clone(), wart.clone()), tables, &registry)?;
    assert!(previous.tick(tables).changed);
    assert!(previous.data()[0] > 0);
    assert!(!tables.is_reagent(&reagent));

    let recipe = json!({
        "type": "minecraft:brewing",
        "input": {"item": "minecraft:potion", "potion_contents": {"potions": "minecraft:water"}},
        "reagent": {"item": "#lane:brew_reagents"},
        "output": {"id": "minecraft:splash_potion", "components": {
            "minecraft:potion_contents": {"potion": "minecraft:awkward", "custom_color": 12345}
        }}
    }).to_string();
    write_pack(
        dir.path(),
        "brew",
        Some(json!({"block": [{
            "namespace": "^minecraft$",
            "path": "^recipe/brewing/.*_nether_wart\\.json$"
        }]})),
        &[
            ("lane/recipe/brew.json", &recipe),
            ("lane/tags/item/brew_reagents.json", r#"{"values":["minecraft:stick"]}"#),
        ],
    )?;
    world.reload_datapacks(|_| Ok(None))?;
    assert!(tables.is_reagent(&reagent));
    assert!(!tables.is_reagent(&wart));
    assert!(previous.tick(tables).changed);
    assert_eq!(previous.data()[0], 0);
    assert_eq!(previous.slots()[0], Some(water.clone()));

    let mut stand = BrewingStand::default();
    stand.set_slots(&slots(awkward, reagent.clone()), tables, &registry)?;
    assert!(!stand.tick(tables).completed);
    assert_eq!(stand.data()[0], 0);
    stand.set_slots(&slots(water, reagent), tables, &registry)?;
    stand.tick(tables);
    for _ in 1..stand.data()[0] {
        assert!(!stand.tick(tables).completed);
    }
    assert!(stand.tick(tables).completed);
    let output = stand.slots()[0].as_ref().unwrap();
    assert_eq!(output.id, "minecraft:splash_potion");
    assert_eq!(output.base_potion().as_deref(), Some("minecraft:awkward"));
    let Some(Tag::Compound(contents)) = output.components().get(CONTENTS) else {
        panic!("missing output template components");
    };
    assert_eq!(contents.get("custom_color"), Some(&Tag::Int(12345)));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn recentered_view_can_dispatch_on_its_owner_between_ticks() -> io::Result<()> {
    use crate::canvas_runtime::util::TickGuard;

    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), TickRate::from_config(2.).unwrap())?;
    let (first, _) = world.watch(CENTER)?;
    let center = ChunkPos::new(CENTER.x + 1, CENTER.z);
    let (next, _) = world.watch_from(center, Some(&first))?;
    drop(first);
    let mut between_ticks = false;
    for _ in 0..4 {
        let live = world.live.clone();
        let (owned, inside_tick) = world.dispatch(center, RequestMode::View, move |chunks| {
            (
                owns_view(&live, center) && grid(center).all(|pos| chunks.contains_key(&pos)),
                TickGuard::is_inside_tick(),
            )
        })?;
        assert!(owned);
        if !inside_tick {
            between_ticks = true;
            break;
        }
    }
    assert!(between_ticks);
    drop(next);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn chunk_lifecycle_tracks_residency_across_overlapping_views() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let (send, recv) = mpsc::channel();
    let settings = PlaySettings {
        chunk_lifecycle_events: Some(Arc::new(move |event| {
            if event.chunk == CENTER {
                let _ = send.send((
                    event.world,
                    event.chunk,
                    event.loaded,
                    event.flag,
                    TickWorld::is_worker(),
                ));
            }
        })),
        ..PlaySettings::default()
    };
    let (world, executor) = World::configured(root.path(), &settings)?;
    let (first, _) = world.watch(CENTER)?;
    let (second, _) = world.watch(ChunkPos::new(CENTER.x + 1, CENTER.z))?;
    let next = || {
        recv.recv_timeout(Duration::from_secs(10))
            .map_err(io::Error::other)
    };
    assert_eq!(next()?, (world.dimension(), CENTER, true, false, true));
    drop(first);
    world.call(second.center, |_| ())?;
    assert!(recv.try_recv().is_err());
    // Keep a worker ticking without retaining the observed column.
    let (outer, _) = world.watch(ChunkPos::new(
        CENTER.x + i32::from(VIEW_RADIUS) + 1,
        CENTER.z,
    ))?;
    drop(second);
    assert_eq!(next()?, (world.dimension(), CENTER, false, true, true));
    drop(outer);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn plugin_edit_creates_preserves_and_removes_ender_chest_tile() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let kind = "minecraft:ender_chest";
    let air = registry.default_block_state("minecraft:air").unwrap();
    let chest = registry.default_block_state(kind).unwrap();
    let wet_chest = registry
        .block_state_id(kind, &[("facing", "north"), ("waterlogged", "true")])
        .unwrap();
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry);
    let (view, _) = world.watch(CENTER)?;
    let pos @ [x, y, z] = [40, 90, 40];
    let access = world.access();
    roster::Slot::on_region(&world.live, CENTER, {
        let access = access.clone();
        move || {
            assert_eq!(access.plugin_set_block(pos, chest), Ok(true));
            let chunk = access.owned_chunk(CENTER).unwrap();
            let tile = chunk.ender_chest(x, y, z).unwrap();
            assert_eq!(tile.get("id"), Some(&Tag::String(kind.into())));
            assert!(tile.get("Items").is_none());

            assert_eq!(access.plugin_set_block(pos, air), Ok(true));
            let chunk = access.owned_chunk(CENTER).unwrap();
            assert!(chunk.ender_chest(x, y, z).is_err());
            assert_eq!(access.plugin_set_block(pos, chest), Ok(true));
        }
    })?;
    let snapshot = world.call(CENTER, move |chunks| {
        let loaded = chunks.get_mut(&CENTER).unwrap();
        let mut chunk = (**loaded.chunk.read().unwrap()).clone();
        let mut data = Compound::new();
        data.insert("test:marker", Tag::Int(42));
        assert!(chunk.set_tile_data(pos, kind, data).unwrap());
        let snapshot = chunk.ender_chest(x, y, z).unwrap().clone();
        loaded.replace(Arc::new(chunk));
        snapshot
    })?;
    roster::Slot::on_region(&world.live, CENTER, move || {
        assert_eq!(access.plugin_set_block(pos, wet_chest), Ok(true));
        let chunk = access.owned_chunk(CENTER).unwrap();
        assert_eq!(chunk.ender_chest(x, y, z).unwrap(), &snapshot);
        assert_eq!(
            *chunk
                .block(x, y, z)
                .unwrap()
                .property("waterlogged")
                .unwrap(),
            "true"
        );
    })?;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn plugin_physics_stone_write_notifies_resident_neighbor() -> io::Result<()> {
    use crate::queue::{Priority, QueueKind};
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let sand = registry.default_block_state("minecraft:sand").unwrap();
    let stone = registry.default_block_state("minecraft:stone").unwrap();
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry,
        Default::default(),
        Default::default(),
    )?;
    world.install_circuit(false, 1_000_000, None);
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    let access = world.access();
    let (send, recv) = mpsc::channel();
    let _task = world
        .live
        .queue_task(CENTER, QueueKind::Chunk, Priority::Normal, move || {
            assert_eq!(access.plugin_set_block([38, 90, 40], sand), Ok(true));
            assert_eq!(access.plugin_set_block([40, 90, 40], sand), Ok(true));
            let plain = access.plugin_set_block([38, 89, 40], stone);
            let physics = access.plugin_set_block_with_physics([40, 89, 40], stone, true);
            let unchanged = access.plugin_set_block_with_physics([40, 89, 40], stone, true);
            let _ = send.send((plain, physics, unchanged));
        })
        .unwrap();
    assert_eq!(
        recv.recv_timeout(Duration::from_secs(10))
            .map_err(io::Error::other)?,
        (Ok(true), Ok(true), Ok(false))
    );
    let chunk = view.chunk(CENTER).unwrap();
    assert_eq!(*chunk.block(40, 89, 40).unwrap().name(), "minecraft:stone");
    let [crate::nbt::Tag::Compound(tick)] = chunk.block_ticks().unwrap() else {
        panic!("expected one scheduled sand tick");
    };
    assert_eq!(tick.get("x"), Some(&crate::nbt::Tag::Int(40)));
    assert_eq!(tick.get("t"), Some(&crate::nbt::Tag::Int(2)));
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn dispatch_rejects_untracked_centers_and_accepts_new_tickets() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), TickRate::default())?;
    let key = ChunkPos::new(-500, 1000);
    let start = Instant::now();
    for mode in [RequestMode::Resident, RequestMode::TickView] {
        let result = world.dispatch(key, mode, |_| ());
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
    }
    assert!(start.elapsed() < Duration::from_millis(500));
    assert!(world.live.owner(key).is_none());
    let (view, _) = world.watch(key)?;
    assert!(world.call(key, move |chunks| chunks.contains_key(&key))?);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn dispatch_resident_runs_between_ticks_on_a_full_column() -> io::Result<()> {
    use crate::canvas_runtime::util::TickGuard;
    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), TickRate::from_config(2.).unwrap())?;
    let tile = world.full_tile(CENTER, true, None, || false)?.unwrap();
    assert_eq!(
        world.live.chunk_state(CENTER).unwrap().status,
        FullChunkStatus::Full
    );
    let mut between_ticks = false;
    for _ in 0..4 {
        let live = world.live.clone();
        let (owned, inside_tick) =
            world.dispatch(CENTER, RequestMode::Resident, move |chunks| {
                (
                    live.owns(CENTER) && chunks.contains_key(&CENTER),
                    TickGuard::is_inside_tick(),
                )
            })?;
        assert!(owned);
        if !inside_tick {
            between_ticks = true;
            break;
        }
    }
    assert!(between_ticks);
    drop(tile);
    executor.shutdown().unwrap();
    Ok(())
}

// The TNT callback is synchronous. Keep the two FireBlock prime sites
// distinct within the callback without changing other TNT producers.
thread_local! {
    static LEGACY_FIRE_PRIME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl crate::play::TntEvent {
    /// Whether this fire proposal is the legacy Paper event after block spread.
    pub fn legacy_fire_prime(&self) -> bool {
        matches!(self.action, crate::play::TntAction::Fire(_))
            && LEGACY_FIRE_PRIME.with(std::cell::Cell::get)
    }
}

fn with_legacy_fire_prime<T>(callback: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            LEGACY_FIRE_PRIME.with(|phase| phase.set(self.0));
        }
    }
    let _restore = Restore(LEGACY_FIRE_PRIME.with(|phase| phase.replace(true)));
    callback()
}

#[test]
fn legacy_tnt_fire_phase_is_scoped_to_the_second_callback() {
    assert!(!LEGACY_FIRE_PRIME.with(std::cell::Cell::get));
    assert_eq!(
        with_legacy_fire_prime(|| {
            assert!(LEGACY_FIRE_PRIME.with(std::cell::Cell::get));
            None::<()>
        }),
        None
    );
    assert!(!LEGACY_FIRE_PRIME.with(std::cell::Cell::get));
}
