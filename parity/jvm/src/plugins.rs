//! Synchronous plugin bridge. The JVM owns plugin objects and callbacks.
//! Rust owns location and global task state on either the scheduler comparison
//! world or the active loopback server. The two registrations never overlap.

mod blocks;
mod entities;

use crate::api_bridge::{
    blocks as api_blocks, commands as api_commands, entities as api_entities, events::Events,
    lifecycle, scheduling::ServerTickSamples, world as api_world,
};
use crate::live::LiveAccess;
use rustolia::entity::EntityHandle;
use rustolia::paper_plugin_lifecycle::metadata::DependencyPhase;
use rustolia::queue::{Priority, QueueKind};
use rustolia::region::ChunkPos;
use rustolia::scheduler::{Scheduler, TickWorld};
use rustolia::task::{CancelledState, ExecutionState, TaskHandle};
use rustolia::tick::TickRate;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::panic::{UnwindSafe, catch_unwind};
use std::sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

pub(super) type Visit = extern "C" fn(i64, i64);
const WEST: ChunkPos = ChunkPos::new(0, 0);
const NEARBY: ChunkPos = ChunkPos::new(7, 0);
const EAST: ChunkPos = ChunkPos::new(96, 0);

enum Storage {
    Fixture(Arc<blocks::Blocks>),
    Live(Arc<LiveAccess>),
}

enum Owner {
    Region(std::sync::Weak<()>),
    Global(i64),
    Entity(i32),
}

struct Session {
    generation: u64,
    events: OnceLock<Arc<Events>>,
    live: Arc<TickWorld>,
    storage: Storage,
    tick_samples: Option<Arc<ServerTickSamples>>,
    visit: Visit,
    handles: HashMap<i64, (Owner, TaskHandle)>,
    entities: HashMap<i32, EntityHandle>,
}

// Match the reference driver's interleaving without wall-clock sleeps.
// TickWorld still orders, dispatches, repeats and cancels the actual tasks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    #[default]
    Starting,
    Ready,
    Enabled,
    EarlyGlobals,
    Disabled,
    LateGlobals,
}

#[derive(Default)]
struct Phases {
    phase: Mutex<Phase>,
    progress: Condvar,
}

impl Phases {
    fn signal(&self, phase: Phase) {
        *self.phase.lock().unwrap() = phase;
        self.progress.notify_all();
    }

    fn wait(&self, phase: Phase) {
        let (current, _) = self
            .progress
            .wait_timeout_while(
                self.phase.lock().unwrap(),
                Duration::from_secs(15),
                |current| *current < phase,
            )
            .unwrap();
        assert!(*current >= phase, "timed out waiting for {phase:?}");
    }
}

// One active JVM session per process. The registration never outlives run().
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn generation() -> Option<u64> {
    NEXT_GENERATION
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .ok()
}

pub(super) struct Registration;

pub(super) fn register_live(access: LiveAccess, visit: Visit) -> Option<Registration> {
    let mut slot = SESSION.lock().ok()?;
    if slot.is_some() {
        return None;
    }
    let access = Arc::new(access);
    *slot = Some(Session {
        generation: generation()?,
        events: OnceLock::new(),
        live: access.world.scheduler(),
        tick_samples: Some(ServerTickSamples::start(&access)),
        storage: Storage::Live(access),
        visit,
        handles: HashMap::new(),
        entities: HashMap::new(),
    });
    Some(Registration)
}

pub(super) fn server_tick_samples() -> Option<Arc<ServerTickSamples>> {
    SESSION.lock().ok()?.as_ref()?.tick_samples.clone()
}

pub(super) fn live_access() -> Option<Arc<LiveAccess>> {
    match &SESSION.lock().ok()?.as_ref()?.storage {
        Storage::Live(access) => Some(access.clone()),
        Storage::Fixture(_) => None,
    }
}

pub(super) fn install_login_events(events: rustolia::play::LoginProfileEvents) -> bool {
    live_access()
        .is_some_and(|live| rustolia::play::install_login_profile_events(&live.world.scheduler(), events))
}

pub(super) fn admission_access() -> Option<Option<Arc<rustolia::play::AdmissionAccess>>> {
    let live = live_access()?;
    Some(rustolia::play::AdmissionAccess::for_scheduler(
        &live.world.scheduler(),
    ))
}

impl Session {
    fn scheduler(&self, dimension: i32) -> Option<Arc<TickWorld>> {
        match &self.storage {
            Storage::Live(access) => Some(access.dimension(dimension)?.scheduler()),
            Storage::Fixture(_) if dimension == 0 => Some(self.live.clone()),
            Storage::Fixture(_) => None,
        }
    }
}

pub(super) fn scheduler(dimension: i32) -> Option<Arc<TickWorld>> {
    SESSION.lock().ok()?.as_ref()?.scheduler(dimension)
}

pub(super) fn bridge_events() -> Option<Arc<Events>> {
    let slot = SESSION.lock().ok()?;
    let session = slot.as_ref()?;
    Some(
        session
            .events
            .get_or_init(|| Arc::new(Events::for_session(session.generation)))
            .clone(),
    )
}

pub(super) fn bridge_session_is_active(generation: u64) -> bool {
    SESSION.lock().ok().is_some_and(|slot| {
        slot.as_ref()
            .is_some_and(|session| session.generation == generation)
    })
}

pub(super) fn bridge_access(generation: u64) -> Option<Arc<LiveAccess>> {
    let slot = SESSION.lock().ok()?;
    let session = slot.as_ref()?;
    match &session.storage {
        Storage::Live(access) if session.generation == generation => Some(access.clone()),
        _ => None,
    }
}

pub(super) fn bridge_player(uuid: [u8; 16]) -> Option<api_entities::PlayerHandle> {
    let (generation, access) = {
        let slot = SESSION.lock().ok()?;
        let session = slot.as_ref()?;
        let Storage::Live(access) = &session.storage else {
            return None;
        };
        (session.generation, access.clone())
    };
    let entity = access.players.get(uuid)?;
    let id = i32::try_from(entity.id()).ok()?;
    let mut slot = SESSION.lock().ok()?;
    let session = slot.as_mut()?;
    if session.generation != generation {
        return None;
    }
    session.entities.entry(id).or_insert(entity);
    Some(api_entities::PlayerHandle {
        id,
        session: session.generation,
    })
}

pub(super) fn bridge_entity(handle: api_entities::PlayerHandle) -> Option<EntityHandle> {
    let slot = SESSION.lock().ok()?;
    let session = slot.as_ref()?;
    if session.generation != handle.session {
        return None;
    }
    session.entities.get(&handle.id).cloned()
}

impl Drop for Registration {
    fn drop(&mut self) {
        let old = SESSION.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(Storage::Live(access)) = old.as_ref().map(|s| &s.storage) {
            access.teleports.close();
        }
        drop(old);
    }
}

pub(super) fn ffi(run: impl FnOnce() -> Option<i32> + UnwindSafe) -> i32 {
    catch_unwind(run).ok().flatten().unwrap_or(-1)
}

/// The upcall must stay valid until this function returns, and must never
/// unwind. Token 0 enables the plugin, positive tokens invoke plugin tasks
/// and -1 collects terminal states before registrations are discarded.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_run(visit: Option<Visit>) -> i32 {
    ffi(|| {
        let visit = visit?;
        let mut slot = SESSION.lock().ok()?;
        if slot.is_some() {
            return None;
        }
        let blocks = Arc::new(blocks::Blocks::load()?);
        let world = Scheduler::new(4, TickRate::new(200.0).ok()?);
        let global = Arc::new(Phases::default());
        let west = global.clone();
        let runtime = world
            .start(
                NonZeroUsize::new(3)?,
                NonZeroUsize::new(64)?,
                move |tick, live, _| {
                    if live.owns(WEST) {
                        match tick.number {
                            1 => {
                                west.wait(Phase::Ready);
                                visit(0, tick.number);
                                west.signal(Phase::Enabled);
                                west.wait(Phase::EarlyGlobals);
                            }
                            7 => {
                                west.signal(Phase::Disabled);
                                west.wait(Phase::LateGlobals);
                                visit(-1, tick.number);
                                live.request_stop();
                            }
                            _ => {}
                        }
                    }
                },
                // The global callback runs after the queue for this tick.
                // Register at tick 1, run two ticks before location callbacks
                // and four more after the plugin manager has disabled it.
                move |tick, _| match tick.number {
                    1 => {
                        global.signal(Phase::Ready);
                        global.wait(Phase::Enabled);
                    }
                    3 => {
                        global.signal(Phase::EarlyGlobals);
                        global.wait(Phase::Disabled);
                    }
                    7 => global.signal(Phase::LateGlobals),
                    _ => {}
                },
            )
            .ok()?;
        let live = runtime.handle();
        *slot = Some(Session {
            generation: generation()?,
            events: OnceLock::new(),
            live: live.clone(),
            storage: Storage::Fixture(blocks.clone()),
            tick_samples: None,
            visit,
            handles: HashMap::new(),
            entities: HashMap::new(),
        });
        let _registration = Registration;
        drop(slot);
        live.load(EAST).ok()?;
        live.load(WEST).ok()?;
        live.load(NEARBY).ok()?;
        runtime.join().ok()?;
        blocks.verify_after_shutdown()?;
        Some(0)
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_is_global() -> i32 {
    ffi(|| {
        let guard = SESSION.lock().ok()?;
        Some(i32::from(
            guard
                .as_ref()
                .is_some_and(|session| session.live.owns_global()),
        ))
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_schedule_global(
    id: i64,
    owner: i64,
    delay: i64,
    period: i64,
) -> i32 {
    ffi(|| {
        let mut slot = SESSION.lock().ok()?;
        let session = slot.as_mut()?;
        if id <= 0 || owner <= 0 || session.handles.contains_key(&id) {
            return None;
        }
        let visit = session.visit;
        let task = session
            .live
            .schedule_global(delay, (period != 0).then_some(period), move |_, tick| {
                rustolia::scheduler::profiler::measure_jvm_bridge(|| visit(id, tick.number));
            })
            .ok()?;
        session.handles.insert(id, (Owner::Global(owner), task));
        Some(0)
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_cancel_globals(owner: i64) -> i32 {
    ffi(|| {
        // Paper's manager cancels pending global tasks by plugin identity.
        // Do not invoke cancellation under the session lock.
        let tasks = SESSION
            .lock()
            .ok()?
            .as_ref()?
            .handles
            .values()
            .filter(|(id, _)| matches!(id, Owner::Global(found) if *found == owner))
            .map(|(_, task)| task.clone())
            .collect::<Vec<_>>();
        for task in tasks {
            if task.execution_state() == ExecutionState::Idle {
                task.cancel();
            }
        }
        Some(0)
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_owns(x: i32, z: i32) -> i32 {
    ffi(|| {
        let live = SESSION.lock().ok()?.as_ref()?.live.clone();
        Some(i32::from(live.owns(ChunkPos::new(x, z))))
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_schedule(
    id: i64,
    x: i32,
    z: i32,
    delay: i64,
    period: i64,
) -> i32 {
    rustolia_plugin_schedule_world(id, 0, x, z, delay, period)
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_schedule_world(
    id: i64,
    dimension: i32,
    x: i32,
    z: i32,
    delay: i64,
    period: i64,
) -> i32 {
    ffi(|| {
        let mut slot = SESSION.lock().ok()?;
        let session = slot.as_mut()?;
        if id <= 0 || session.handles.contains_key(&id) {
            return None;
        }
        // A location always stays on its submitted world, even if the
        // player who scheduled it has since changed dimensions.
        let live = session.scheduler(dimension)?;
        let visit = session.visit;
        if delay == 0 && period == 0 {
            // RegionScheduler.execute uses the intermediate tick queue and
            // returns no ScheduledTask. Zero signals that no tick advanced.
            live.queue_task(
                ChunkPos::new(x, z),
                QueueKind::Tick,
                Priority::Normal,
                move || {
                    visit(id, 0);
                },
            )
            .ok()?;
            return Some(0);
        }
        // A location repeater cancelled from inside its callback retains
        // CANCELLED_RUNNING after return. Track release of the closure so a
        // Java sweeper cannot evict an upcall about to enter the JVM.
        let lifetime = Arc::new(());
        let owner = Owner::Region(Arc::downgrade(&lifetime));
        let task = live
            .schedule(
                ChunkPos::new(x, z),
                delay,
                (period != 0).then_some(period),
                move |_, tick| {
                    let _alive = &lifetime;
                    rustolia::scheduler::profiler::measure_jvm_bridge(|| visit(id, tick.number));
                },
            )
            .ok()?;
        session.handles.insert(id, (owner, task));
        Some(0)
    })
}

fn handle(id: i64) -> Option<TaskHandle> {
    Some(SESSION.lock().ok()?.as_ref()?.handles.get(&id)?.1.clone())
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_state(id: i64) -> i32 {
    ffi(|| {
        Some(match handle(id)?.execution_state() {
            ExecutionState::Idle => 0,
            ExecutionState::Running => 1,
            ExecutionState::Finished => 2,
            ExecutionState::Cancelled => 3,
            ExecutionState::CancelledRunning => 4,
        })
    })
}

// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_cancel(id: i64) -> i32 {
    ffi(|| {
        Some(match handle(id)?.cancel() {
            CancelledState::CancelledByCaller => 0,
            CancelledState::CancelledAlready => 1,
            CancelledState::Running => 2,
            CancelledState::AlreadyExecuted => 3,
            CancelledState::NextRunsCancelled => 4,
            CancelledState::NextRunsCancelledAlready => 5,
        })
    })
}

/// Transfer only a terminal state to a Java ScheduledTask. Pending callbacks
/// and tasks still being registered remain owned by the native scheduler.
// SAFETY: this library owns this symbol with this C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_collect(id: i64) -> i32 {
    ffi(|| {
        let mut slot = SESSION.lock().ok()?;
        let handles = &mut slot.as_mut()?.handles;
        let Some((owner, task)) = handles.get(&id) else {
            return Some(0);
        };
        let terminal = match (task.execution_state(), owner) {
            (ExecutionState::Finished, _) => 2,
            (ExecutionState::Cancelled, _) => 3,
            (ExecutionState::CancelledRunning, Owner::Region(lifetime))
                if lifetime.strong_count() == 0 =>
            {
                4
            }
            _ => return Some(0),
        };
        handles.remove(&id);
        Some(terminal)
    })
}

const MAX_DESCRIPTOR_BYTES: i32 = 256 * 1024;
const MAX_PLUGINS: i32 = 4096;

pub(crate) fn bridge_text(length: i32, limit: i32, read: impl FnMut(i32) -> i32) -> Option<String> {
    if !(0..=limit).contains(&length) {
        return None;
    }
    let bytes = (0..length)
        .map(read)
        .map(u8::try_from)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// Preflight descriptors before the launcher constructs plugin instances.
/// The reader receives plugin index, descriptor (0 Paper, 1 Bukkit), and
/// byte offset (-1 requests length, with -1 for an absent descriptor).
/// The visitor receives the original indices in dependency order only after
/// the entire batch passes validation. Phase 0 is bootstrap and 1 is server.
/// Returns 0 on success, 1 for invalid input/metadata, 2 for dependency failure.
/// SAFETY: callbacks are synchronous and this library owns this symbol.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_preflight(
    count: i32,
    phase: i32,
    read: Option<extern "C" fn(i32, i32, i32) -> i32>,
    visit: Option<extern "C" fn(i32)>,
) -> i32 {
    ffi(|| {
        let (read, visit) = (read?, visit?);
        let phase = match phase {
            0 => DependencyPhase::Bootstrap,
            1 => DependencyPhase::Server,
            _ => return Some(1),
        };
        if !(0..=MAX_PLUGINS).contains(&count) {
            return Some(1);
        }
        let mut candidates = Vec::new();
        let mut names = HashSet::new();
        let mut bytes_left = MAX_DESCRIPTOR_BYTES * 16;
        for index in 0..count {
            let mut descriptor = |kind| {
                let length = read(index, kind, -1);
                if length == -1 {
                    return Some(None);
                }
                let text = bridge_text(length, bytes_left.min(MAX_DESCRIPTOR_BYTES), |offset| {
                    read(index, kind, offset)
                })?;
                bytes_left -= length;
                Some(Some(text))
            };
            let Some(paper) = descriptor(0) else {
                return Some(1);
            };
            let Some(bukkit) = descriptor(1) else {
                return Some(1);
            };
            // Check each descriptor's metadata. Paper takes precedence for the load graph.
            let paper = paper
                .as_deref()
                .map(|yaml| lifecycle::Manifest::read(Some(yaml), None))
                .transpose();
            let bukkit = bukkit
                .as_deref()
                .map(|yaml| lifecycle::Manifest::read(None, Some(yaml)))
                .transpose();
            let (Ok(paper), Ok(bukkit)) = (paper, bukkit) else {
                return Some(1);
            };
            let Some(manifest) = paper.or(bukkit) else {
                return Some(1);
            };
            let meta = manifest.metadata();
            if !std::iter::once(meta.name())
                .chain(meta.provides.iter().map(String::as_str))
                .all(|name| names.insert(name.to_lowercase()))
            {
                return Some(2);
            }
            candidates.push(manifest);
        }
        lifecycle::resolve_legacy_dependency_names(&mut candidates);
        let Ok(plan) = lifecycle::load_plan(&candidates, &[], phase) else {
            return Some(2);
        };
        if !plan.rejected.is_empty() {
            return Some(2);
        }
        let indices: HashMap<_, _> = candidates
            .iter()
            .enumerate()
            .map(|(index, manifest)| (manifest.metadata().name(), index as i32))
            .collect();
        for manifest in plan.ordered {
            visit(indices[manifest.name()]);
        }
        Some(0)
    })
}

/// Look up a runtime state ID using a synchronous UTF-8 byte reader.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_block_state(
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    ffi(|| {
        let read = read?;
        let text = bridge_text(length, 4096, |offset| read(offset))?;
        i32::try_from(api_blocks::resolve_live_state(&text)?).ok()
    })
}

/// Read the projected state ID on the current region, including event previews.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_block_at(dimension: i32, x: i32, y: i32, z: i32) -> i32 {
    ffi(|| {
        let block = rustolia::paper_destroystokyo_blocks::block::CraftBlock::at(
            u64::try_from(dimension).ok()?,
            [x, y, z],
        );
        i32::try_from(api_blocks::live_block(block)?.id).ok()
    })
}

/// Write a live block state on the current region.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_block_set(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    state_id: i32,
) -> i32 {
    rustolia_plugin_api_set_block_physics(dimension, x, y, z, state_id, 0)
}

/// Write a block on the current owner, optionally notifying resident neighbors.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_set_block_physics(
    dimension: i32,
    x: i32,
    y: i32,
    z: i32,
    state_id: i32,
    physics: i32,
) -> i32 {
    use rustolia::play::PluginBlockError;
    ffi(|| {
        let physics = match physics {
            0 => false,
            1 => true,
            _ => return None,
        };
        match api_blocks::set_live_block(dimension, [x, y, z], state_id as u32, physics) {
            Ok(changed) => Some(i32::from(changed)),
            Err(PluginBlockError::WrongOwner) => Some(blocks::WRONG_OWNER),
            Err(PluginBlockError::Unavailable) => None,
        }
    })
}

/// Spawn on the destination tick owner with a synchronous UTF-8 entity ID reader.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_spawn_entity(
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    use rustolia::play::PluginBlockError;
    ffi(|| {
        if length <= 0 {
            return None;
        }
        let read = read?;
        let entity_id = bridge_text(length, 256, |offset| read(offset))?;
        match api_entities::spawn_live_entity(dimension, &entity_id, [x, y, z], yaw, pitch) {
            Ok(id) => Some(id),
            Err(PluginBlockError::WrongOwner) => Some(blocks::WRONG_OWNER),
            Err(PluginBlockError::Unavailable) => None,
        }
    })
}

/// Spawn a ground stack on the destination owner with a synchronous UTF-8 item ID reader.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_drop_item(
    dimension: i32,
    x: f64,
    y: f64,
    z: f64,
    natural: i32,
    count: i32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    use rustolia::play::PluginBlockError;
    ffi(|| {
        let natural = match natural {
            0 => false,
            1 => true,
            _ => return None,
        };
        if length <= 0 {
            return None;
        }
        let read = read?;
        let item_id = bridge_text(length, 256, |offset| read(offset))?;
        match api_world::drop_item(dimension, [x, y, z], natural, &item_id, count) {
            Ok(id) => Some(id),
            Err(PluginBlockError::WrongOwner) => Some(blocks::WRONG_OWNER),
            Err(PluginBlockError::Unavailable) => None,
        }
    })
}

/// Read a ground item's position before returning to the owning tick.
/// SAFETY: this library owns this symbol and never retains the visitor.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_item_position(
    dimension: i32,
    id: i32,
    visit: Option<extern "C" fn(f64, f64, f64)>,
) -> i32 {
    ffi(|| {
        let visit = visit?;
        let [x, y, z] = api_world::item_position(dimension, id)?;
        visit(x, y, z);
        Some(0)
    })
}

/// Read the current surface, reserving two sentinels below any valid height.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_highest_block_y(dimension: i32, x: i32, z: i32) -> i32 {
    rustolia_plugin_api_highest_block_y_map(dimension, x, z, 0)
}

/// Read the selected Bukkit heightmap, using the same sentinels as the default lookup.
// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_highest_block_y_map(
    dimension: i32,
    x: i32,
    z: i32,
    heightmap: i32,
) -> i32 {
    use rustolia::play::PluginBlockError;
    match catch_unwind(|| api_world::highest_block_y(dimension, x, z, heightmap)) {
        Ok(Ok(y)) => y,
        Ok(Err(PluginBlockError::WrongOwner)) => i32::MIN,
        Ok(Err(PluginBlockError::Unavailable)) | Err(_) => i32::MIN + 1,
    }
}

/// Set the live Overworld difficulty on the global owner.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_set_difficulty(dimension: i32, value: i32) -> i32 {
    use rustolia::play::PluginBlockError;
    ffi(|| match api_world::set_difficulty(dimension, value) {
        Ok(()) => Some(0),
        Err(PluginBlockError::WrongOwner) => Some(blocks::WRONG_OWNER),
        Err(PluginBlockError::Unavailable) => None,
    })
}

/// Discard a live entity on the owning region.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_remove_entity(dimension: i32, id: i32) -> i32 {
    use rustolia::play::PluginBlockError;
    ffi(|| match api_entities::remove_live_entity(dimension, id) {
        Ok(removed) => Some(i32::from(removed)),
        Err(PluginBlockError::WrongOwner) => Some(blocks::WRONG_OWNER),
        Err(PluginBlockError::Unavailable) => None,
    })
}

/// Resolve a Paper registry key and entry key to the live native ID.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_registry_id(
    registry_len: i32,
    entry_len: i32,
    read: Option<extern "C" fn(i32, i32) -> i32>,
) -> i32 {
    ffi(|| {
        let read = read?;
        let registry = bridge_text(registry_len, 1024, |offset| read(0, offset))?;
        let entry = bridge_text(entry_len, 1024, |offset| read(1, offset))?;
        i32::try_from(api_commands::live_registry_id(&registry, &entry)?).ok()
    })
}

/// Resolve a registered login's health on its active owner. NaN means the
/// login, owner, or staged details are unavailable.
/// SAFETY: this library owns this symbol and returns a double by value.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_health(id: i32) -> f64 {
    catch_unwind(|| {
        let handle = {
            let slot = SESSION.lock().ok()?;
            let session = slot.as_ref()?;
            session.entities.get(&id)?;
            api_entities::PlayerHandle {
                id,
                session: session.generation,
            }
        };
        api_entities::player(handle)?.craft_health().ok()
    })
    .ok()
    .flatten()
    .unwrap_or(f64::NAN)
}

/// Queue a UTF-8 system message for the active login.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_send_message(
    id: i32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    ffi(|| {
        let read = read?;
        let text = bridge_text(length, 8192, |offset| read(offset))?;
        api_entities::send_message(id, text).map(i32::from)
    })
}

/// Query one Bukkit permission node for the active login.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_has_permission(
    id: i32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    ffi(|| {
        let read = read?;
        let node = bridge_text(length, 256, |offset| read(offset))?;
        api_entities::has_permission(id, &node).map(i32::from)
    })
}

/// Queue a player mode change for Rust to apply on the owning region.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_set_gamemode(id: i32, mode: i32) -> i32 {
    ffi(|| api_entities::set_gamemode(id, mode).map(i32::from))
}

/// Queue a player vitals edit for the owning region.
/// SAFETY: this library owns this symbol and uses primitive parameters.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_set_vitals(id: i32, field: i32, value: f64) -> i32 {
    ffi(|| api_entities::set_vitals(id, field, value).map(i32::from))
}

/// Queue a player inventory write with a synchronous UTF-8 item ID reader.
/// SAFETY: this library owns this symbol and never retains the reader.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_player_set_item(
    id: i32,
    slot: i32,
    count: i32,
    length: i32,
    read: Option<extern "C" fn(i32) -> i32>,
) -> i32 {
    ffi(|| {
        if count == 0 && length == 0 {
            return api_entities::set_item(id, slot, "", 0).map(i32::from);
        }
        if count <= 0 || length <= 0 || !(0..=40).contains(&slot) {
            return None;
        }
        let read = read?;
        let item_id = bridge_text(length, 256, |offset| read(offset))?;
        api_entities::set_item(id, slot, &item_id, count).map(i32::from)
    })
}

/// Report the active Canvas host configuration.
/// SAFETY: this library owns this symbol and returns a scalar bitmask.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_plugin_api_config_flags() -> i32 {
    ffi(crate::api_bridge::services::config_flags)
}
