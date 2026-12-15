//! Synchronous plugin bridge. The JVM owns plugin objects and callbacks.
//! Rust owns location and global task state on either the scheduler comparison
//! world or the active loopback server. The two registrations never overlap.

mod blocks;
mod entities;

use crate::live::LiveAccess;
use rustolia::entity::EntityHandle;
use rustolia::queue::{Priority, QueueKind};
use rustolia::region::ChunkPos;
use rustolia::scheduler::{Scheduler, TickWorld};
use rustolia::task::{CancelledState, ExecutionState, TaskHandle};
use rustolia::tick::TickRate;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::panic::{UnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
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
    live: Arc<TickWorld>,
    storage: Storage,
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

pub(super) struct Registration;

pub(super) fn register_live(access: LiveAccess, visit: Visit) -> Option<Registration> {
    let mut slot = SESSION.lock().ok()?;
    if slot.is_some() {
        return None;
    }
    *slot = Some(Session {
        live: access.world.scheduler(),
        storage: Storage::Live(Arc::new(access)),
        visit,
        handles: HashMap::new(),
        entities: HashMap::new(),
    });
    Some(Registration)
}

pub(super) fn live_access() -> Option<Arc<LiveAccess>> {
    match &SESSION.lock().ok()?.as_ref()?.storage {
        Storage::Live(access) => Some(access.clone()),
        Storage::Fixture(_) => None,
    }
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
            live: live.clone(),
            storage: Storage::Fixture(blocks.clone()),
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
                visit(id, tick.number);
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
        let live = match &session.storage {
            Storage::Live(access) => access.dimension(dimension)?.scheduler(),
            Storage::Fixture(_) if dimension == 0 => session.live.clone(),
            Storage::Fixture(_) => return None,
        };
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
                    visit(id, tick.number);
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
