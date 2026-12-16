//! Canvas region operations are keyed by the schedule identity, not a
//! chunk coordinate that might point at a different owner after a split.
use super::{ChunkPos, LiveAccess, live_access};
use rustolia::level::BuiltinDimension;
use rustolia::region::RegionState;
use rustolia::tick::{Action, TickRate};
use std::collections::HashMap;
use std::sync::Mutex;

const GLOBAL: i64 = -1;

thread_local! {
    // None outside plugin disable, Some(true) inside a shutdown callback.
    static SHUTDOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

struct ShutdownScope(Option<bool>);

impl Drop for ShutdownScope {
    fn drop(&mut self) {
        SHUTDOWN.set(self.0);
    }
}

pub(super) fn finish_plugins(finish: super::Finish) -> i32 {
    let _scope = ShutdownScope(SHUTDOWN.replace(Some(false)));
    finish()
}

// SAFETY: The host supplies a synchronous callback valid until return.
// No task or callback pointer escapes this thread or enters a queue.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_shutdown_region(
    dimension: i32,
    id: i64,
    visit: Option<extern "C" fn()>,
) -> i32 {
    super::ffi(|| {
        let visit = visit?;
        if SHUTDOWN.get() != Some(false) {
            return None;
        }
        let _scope = ShutdownScope(SHUTDOWN.replace(Some(true)));
        let scheduler = live_access()?.dimension(dimension)?.scheduler();
        Some(i32::from(
            scheduler.with_shutdown_region(u64::try_from(id).ok()?, || visit()),
        ))
    })
}

type SaveJob = Box<dyn FnOnce() -> std::io::Result<()> + Send>;

pub(super) struct Tickets {
    request: Box<dyn Fn(BuiltinDimension, u64, bool) -> Option<SaveJob> + Send + Sync>,
    pending: Mutex<HashMap<(i32, i64), SaveJob>>,
}

impl Tickets {
    pub(super) fn new(server: &super::LocalServer) -> Self {
        Self {
            request: Box::new(server.region_save_provider()),
            pending: Mutex::new(HashMap::new()),
        }
    }
}

// The wire indices match CanvasRegions.Op. Rates use raw float bits and
// metrics raw double bits. The only negative region id is the global handle.
fn query(live: &LiveAccess, dimension: i32, id: i64, op: i32, arg: i64) -> Option<i64> {
    let scheduler = live.dimension(dimension)?.scheduler();
    let region = || u64::try_from(id).ok();
    let mounted = || {
        (0..3)
            .filter_map(|dimension| live.dimension(dimension))
            .map(|level| level.scheduler())
    };
    match op {
        0 => Some(
            scheduler
                .owner(ChunkPos::from_packed(arg))
                .map_or(-1, |n| n as i64),
        ),
        1 => Some(i64::from(scheduler.section_dimensions().0)),
        2 => Some(i64::from(scheduler.section_dimensions().1)),
        3 => Some(
            scheduler
                .dead_section_fraction(region()?)
                .unwrap_or(f64::NAN)
                .to_bits() as i64,
        ),
        4 => Some(match scheduler.state(region()?) {
            RegionState::Transient => 0,
            RegionState::Ready => 1,
            RegionState::Ticking => 2,
            RegionState::Dead => 3,
        }),
        5 => scheduler.region_tick_number(region()?),
        6..=8 => {
            let report = scheduler.region_report(region()?, i32::try_from(arg).ok()?)?;
            let value = match op {
                6 => report.tps,
                7 => report.mspt,
                _ => report.utilisation,
            };
            Some(value.to_bits() as i64)
        }
        9 => Some(i64::from(scheduler.tick_rate().tps().to_bits())),
        10 | 11 => {
            let rate = if op == 10 {
                Some(TickRate::new(f32::from_bits(arg.try_into().ok()?)).ok()?)
            } else {
                None
            };
            for world in mounted() {
                if let Some(rate) = rate {
                    world.set_rate(rate).ok()?;
                }
                world.request_tick_update();
            }
            Some(0)
        }
        12..=15 => {
            let action = match op {
                12 => Action::Pause,
                13 => Action::Play,
                14 => Action::Walk,
                _ => Action::Sprint(i64::from(i32::try_from(arg).ok()?)),
            };
            // One global queue drives each mounted level. Apply global
            // requests to all the queues without touching region handles.
            if id == GLOBAL {
                for world in mounted() {
                    world.global_control()?.post(action).ok()?;
                }
            } else {
                scheduler.region_control(region()?)?.post(action).ok()?;
            }
            Some(0)
        }
        18 => Some(scheduler.local_data_owner().map_or(-1, |n| n as i64)),
        19 => {
            let world = match dimension {
                0 => BuiltinDimension::Overworld,
                1 => BuiltinDimension::Nether,
                2 => BuiltinDimension::End,
                _ => return None,
            };
            let mut tickets = live.tickets.pending.lock().ok()?;
            let entry = tickets.entry((dimension, id));
            let std::collections::hash_map::Entry::Vacant(entry) = entry else {
                return None;
            };
            entry.insert((live.tickets.request)(world, region()?, arg != 0)?);
            Some(0)
        }
        20 => {
            let job = live.tickets.pending.lock().ok()?.remove(&(dimension, id))?;
            if let Err(error) = job() {
                eprintln!("Region {id} checkpoint failed: {error}");
                return None;
            }
            Some(0)
        }
        21 => {
            let target = if id == GLOBAL { None } else { Some(region()?) };
            Some(i64::from(scheduler.track_region_data(target)?))
        }
        16 | 17 => {
            let target = if id == GLOBAL { None } else { Some(region()?) };
            let (running, sprinting) = scheduler.owned_tick_flags(target)?;
            Some(i64::from(if op == 16 { running } else { sprinting }))
        }
        _ => None,
    }
}

// SAFETY: This crate owns the symbol and its primitive-only signature.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_region(dimension: i32, id: i64, op: i32, arg: i64) -> i64 {
    std::panic::catch_unwind(|| query(live_access()?.as_ref(), dimension, id, op, arg))
        .ok()
        .flatten()
        .unwrap_or(i64::MIN)
}

// SAFETY: The host supplies a synchronous collector, valid until this
// call returns. The snapshot is copied before invoking any Java code.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_live_region_list(
    dimension: i32,
    id: i64,
    collect: Option<extern "C" fn(i64)>,
) -> i32 {
    super::ffi(|| {
        let collect = collect?;
        let scheduler = live_access()?.dimension(dimension)?.scheduler();
        if id == -2 {
            use rustolia::scheduler::RegionMigration;
            for change in scheduler.take_region_migrations() {
                match change {
                    RegionMigration::Destroy(id) => {
                        collect(0);
                        collect(id as i64);
                    }
                    RegionMigration::Merge { from, into, offset } => {
                        collect(1);
                        collect(from as i64);
                        collect(into as i64);
                        collect(offset);
                    }
                    RegionMigration::Split {
                        from,
                        shift,
                        sections,
                    } => {
                        collect(2);
                        collect(from as i64);
                        collect(i64::from(shift));
                        collect(sections.len() as i64);
                        for (section, owner) in sections {
                            collect(section);
                            collect(owner as i64);
                        }
                    }
                }
            }
        } else if id == GLOBAL {
            for region in scheduler.region_ids() {
                collect(region as i64);
            }
        } else {
            for chunk in scheduler.region_chunks(id.try_into().ok()?) {
                collect(chunk.packed());
            }
        }
        Some(1)
    })
}
