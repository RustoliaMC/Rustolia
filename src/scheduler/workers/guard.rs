use super::TickWorld;
use crate::canvas_runtime::util::{
    GuardSeverity as CanvasSeverity, TickDiagnostic, TickGuard as CanvasGuard, TickGuardError,
    TickLogLevel,
};
use crate::config::GuardSeverity;
use crate::region::ChunkPos;
use std::cell::Cell;
use std::fmt;
use std::sync::atomic::Ordering;
use std::thread;

thread_local! {
    // True for the server-wide shutdown callback, false for a single region.
    static SHUTDOWN: Cell<Option<bool>> = const { Cell::new(None) };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardOutcome {
    Allowed,
    Warned(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardError {
    NotTickThread(String),
    WrongOwner(String),
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotTickThread(reason) | Self::WrongOwner(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for GuardError {}

pub struct TickGuard;

fn thread_context() -> String {
    let thread = thread::current();
    format!("{} ({:?})", thread.name().unwrap_or("unnamed"), thread.id())
}

fn log(diagnostic: &TickDiagnostic) {
    let TickDiagnostic {
        level,
        message,
        cause,
    } = diagnostic;
    let level = match level {
        TickLogLevel::Warn => "WARN",
        TickLogLevel::Error => "ERROR",
    };
    eprintln!("[{level}] {message} ({cause:?})");
}

impl TickGuard {
    pub fn guard_chunk(
        world: &TickWorld,
        chunk: ChunkPos,
        severity: GuardSeverity,
        reason: &str,
    ) -> Result<GuardOutcome, GuardError> {
        Self::check(
            Self::is_tick_thread(),
            || Self::owns_chunk(world, chunk),
            severity,
            reason,
            || {
                format!(
                    ", world={}, chunk_pos=[{}, {}]",
                    Self::world_name(world),
                    chunk.x,
                    chunk.z
                )
            },
        )
    }

    pub(crate) fn guard_entity(
        world: &TickWorld,
        chunk: ChunkPos,
        entity_id: i32,
        severity: GuardSeverity,
        reason: &str,
    ) -> Result<GuardOutcome, GuardError> {
        Self::check(
            Self::is_tick_thread(),
            || Self::owns_chunk(world, chunk),
            severity,
            reason,
            || {
                format!(
                    ", entity={entity_id}, world={}, chunk_pos=[{}, {}]",
                    Self::world_name(world),
                    chunk.x,
                    chunk.z
                )
            },
        )
    }

    pub fn guard_owner(
        is_tick_thread: bool,
        owns_target: bool,
        severity: GuardSeverity,
        reason: &str,
    ) -> Result<GuardOutcome, GuardError> {
        Self::check(
            is_tick_thread,
            || is_tick_thread && owns_target,
            severity,
            reason,
            String::new,
        )
    }

    fn check(
        is_tick_thread: bool,
        owns_target: impl FnOnce() -> bool,
        severity: GuardSeverity,
        reason: &str,
        describe_target: impl FnOnce() -> String,
    ) -> Result<GuardOutcome, GuardError> {
        let severity = match severity {
            GuardSeverity::Silent => CanvasSeverity::Silent,
            GuardSeverity::Log => CanvasSeverity::Log,
            GuardSeverity::Throw => CanvasSeverity::Throw,
        };
        let mut outcome = GuardOutcome::Allowed;
        CanvasGuard::guard_target_with_context(
            severity,
            || is_tick_thread,
            owns_target,
            thread_context,
            describe_target,
            reason,
            |diagnostic| {
                log(&diagnostic);
                if diagnostic.level == TickLogLevel::Warn {
                    outcome = GuardOutcome::Warned(diagnostic.message);
                }
            },
        )
        .map_err(|_| {
            if is_tick_thread {
                GuardError::WrongOwner(reason.into())
            } else {
                GuardError::NotTickThread(reason.into())
            }
        })?;
        Ok(outcome)
    }

    fn world_name(world: &TickWorld) -> &str {
        world
            .watchdog_world_name
            .get()
            .map_or("overworld", AsRef::as_ref)
    }

    pub(crate) fn is_tick_thread() -> bool {
        TickWorld::is_worker() || SHUTDOWN.get().is_some()
    }

    fn owns_chunk(world: &TickWorld, chunk: ChunkPos) -> bool {
        SHUTDOWN.get() == Some(true) || world.owns(chunk)
    }

    pub(crate) fn ensure_global_or_startup(
        world: &TickWorld,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        CanvasGuard::ensure_global_or_startup_live(
            || SHUTDOWN.get().is_some(),
            || world.started.load(Ordering::Acquire),
            || world.owns_global(),
            || thread::current().id() == world.startup_thread,
            thread_context,
            reason,
            |diagnostic| log(&diagnostic),
        )
    }

    pub(crate) fn ensure_global(world: &TickWorld, reason: &str) -> Result<(), TickGuardError> {
        CanvasGuard::ensure_global_tick_thread(
            || world.owns_global(),
            reason,
            |diagnostic| log(&diagnostic),
        )
    }

    pub(super) fn ensure_region(
        world: &TickWorld,
        region: crate::region::RegionId,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        CanvasGuard::hard_throw_if_started_live(
            || world.started.load(Ordering::Acquire),
            || world.local_data_owner() == Some(region),
            thread_context,
            reason,
            |diagnostic| log(&diagnostic),
        )
    }

    pub(super) fn enter_component_shutdown_region() -> bool {
        if SHUTDOWN.get() != Some(true) {
            return false;
        }
        SHUTDOWN.set(Some(false));
        true
    }

    pub(super) fn leave_component_shutdown_region() {
        SHUTDOWN.set(Some(true));
    }

    pub(crate) fn with_shutdown<T>(visit: impl FnOnce() -> T) -> T {
        Self::with_shutdown_scope(true, visit)
    }

    pub(super) fn with_shutdown_scope<T>(server_wide: bool, visit: impl FnOnce() -> T) -> T {
        struct Reset(Option<bool>);
        impl Drop for Reset {
            fn drop(&mut self) {
                SHUTDOWN.set(self.0);
            }
        }
        let _reset = Reset(SHUTDOWN.replace(Some(server_wide)));
        visit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::Scheduler;
    use std::num::NonZeroUsize;

    #[test]
    fn guard_severity_requires_a_tick_thread_and_controls_wrong_owner_outcomes() {
        use GuardSeverity::{Log, Silent, Throw};
        for severity in [Silent, Log, Throw] {
            assert_eq!(
                TickGuard::guard_owner(true, true, severity, "edit"),
                Ok(GuardOutcome::Allowed)
            );
            assert_eq!(
                TickGuard::guard_owner(false, false, severity, "edit"),
                Err(GuardError::NotTickThread("edit".into()))
            );
        }
        assert_eq!(
            TickGuard::guard_owner(true, false, Silent, "edit"),
            Ok(GuardOutcome::Allowed)
        );
        assert!(matches!(
            TickGuard::guard_owner(true, false, Log, "edit"),
            Ok(GuardOutcome::Warned(message)) if message.starts_with("Thread failed main thread check: edit")
        ));
        assert_eq!(
            TickGuard::guard_owner(true, false, Throw, "edit"),
            Err(GuardError::WrongOwner("edit".into()))
        );
    }

    #[test]
    fn chunk_guard_uses_the_current_worker_and_region_claim() {
        let mut scheduler = Scheduler::default();
        let owned = ChunkPos::new(0, 0);
        let outside = ChunkPos::new(128, 128);
        scheduler.load(owned).unwrap();
        scheduler.run_ticks_with(1, NonZeroUsize::MIN, |_, world| {
            assert_eq!(
                TickGuard::guard_chunk(world, owned, GuardSeverity::Throw, "edit"),
                Ok(GuardOutcome::Allowed)
            );
            assert!(matches!(
                TickGuard::guard_chunk(world, outside, GuardSeverity::Log, "edit"),
                Ok(GuardOutcome::Warned(message)) if message.ends_with("chunk_pos=[128, 128]")
            ));
            assert!(matches!(
                std::thread::scope(|s| s
                    .spawn(|| TickGuard::guard_chunk(world, owned, GuardSeverity::Silent, "edit"))
                    .join()
                    .unwrap()),
                Err(GuardError::NotTickThread(_))
            ));
        });
    }
}

#[cfg(test)]
mod phase_tests {
    use super::*;
    use crate::scheduler::Scheduler;
    use std::num::NonZeroUsize;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn component_shutdown_region_limits_ownership_until_the_claim_drops() {
        let chunk = ChunkPos::new(0, 0);
        let far = ChunkPos::new(128, 128);
        let mut scheduler = Scheduler::default();
        let region = scheduler.load(chunk).unwrap();
        let executor = scheduler
            .start(NonZeroUsize::MIN, NonZeroUsize::MIN, |_, _, _| {}, |_, _| {})
            .unwrap();
        let live = executor.handle();
        live.enable_region_reports();
        executor.shutdown().unwrap();
        assert!(live.component_shutdown_region(region).is_none());

        TickGuard::with_shutdown(|| {
            assert!(live.component_shutdown_region(region + 1).is_none());
            let claim = live.component_shutdown_region(region).unwrap();
            assert!(live.in_shutdown_region());
            assert!(live.component_shutdown_region(region).is_none());
            assert!(TickGuard::guard_chunk(&live, chunk, GuardSeverity::Throw, "edit").is_ok());
            assert!(TickGuard::guard_chunk(&live, far, GuardSeverity::Throw, "edit").is_err());
            drop(claim);
            assert!(!live.in_shutdown_region());
            assert!(TickGuard::guard_chunk(&live, far, GuardSeverity::Throw, "edit").is_ok());
        });
        assert!(!TickGuard::is_tick_thread());
    }

    #[test]
    fn live_tick_guard_checks_startup_global_region_and_shutdown_owners() {
        let startup = TickWorld::new(Scheduler::default(), None);
        TickGuard::ensure_global_or_startup(&startup, "startup owner").unwrap();
        thread::scope(|scope| {
            let error = scope
                .spawn(|| {
                    TickGuard::ensure_global_or_startup(&startup, "startup owner").unwrap_err()
                })
                .join()
                .unwrap();
            assert_eq!(error.to_string(), "startup owner");
        });

        let chunk = ChunkPos::new(0, 0);
        let mut scheduler = Scheduler::default();
        let region = scheduler.load(chunk).unwrap();
        let (region_done, region_seen) = mpsc::sync_channel(1);
        let (global_done, global_seen) = mpsc::sync_channel(1);
        let executor = scheduler.start(
            NonZeroUsize::MIN,
            NonZeroUsize::new(4).unwrap(),
            move |_, live, _| {
                assert!(CanvasGuard::is_inside_tick());
                assert!(TickGuard::ensure_global_or_startup(live, "global owner").is_err());
                TickGuard::ensure_region(live, region, "region owner").unwrap();
                assert!(TickGuard::ensure_region(live, region + 1, "foreign region").is_err());
                assert_eq!(
                    TickGuard::guard_entity(live, chunk, 42, GuardSeverity::Throw, "edit"),
                    Ok(GuardOutcome::Allowed)
                );
                let far = ChunkPos::new(-128, 128);
                let Ok(GuardOutcome::Warned(warning)) =
                    TickGuard::guard_entity(live, far, 42, GuardSeverity::Log, "edit")
                else { panic!("missing entity warning"); };
                assert!(warning.contains("Thread failed main thread check: edit, context=Folia Region Scheduler Thread"));
                assert!(warning.ends_with("entity=42, world=overworld, chunk_pos=[-128, 128]"));
                assert_eq!(
                    TickGuard::guard_entity(live, far, 42, GuardSeverity::Throw, "edit"),
                    Err(GuardError::WrongOwner("edit".into()))
                );
                let _ = region_done.try_send(());
            },
            move |_, live| {
                assert!(CanvasGuard::is_inside_tick());
                TickGuard::ensure_global_or_startup(live, "global owner").unwrap();
                TickGuard::ensure_global(live, "global owner").unwrap();
                assert!(TickGuard::guard_chunk(live, chunk, GuardSeverity::Throw, "edit").is_err());
                let _ = global_done.try_send(());
            },
        ).unwrap();
        let live = executor.handle();
        live.enable_region_reports();
        assert!(TickGuard::ensure_global_or_startup(&live, "global owner").is_err());
        let timeout = Duration::from_secs(10);
        region_seen.recv_timeout(timeout).unwrap();
        global_seen.recv_timeout(timeout).unwrap();
        executor.shutdown().unwrap();

        TickGuard::with_shutdown(|| {
            TickGuard::ensure_global_or_startup(&live, "shutdown owner").unwrap();
            let far = ChunkPos::new(128, 128);
            assert_eq!(
                TickGuard::guard_chunk(&live, far, GuardSeverity::Throw, "edit"),
                Ok(GuardOutcome::Allowed)
            );
            assert!(live.with_shutdown_region(region, || {
                TickGuard::ensure_global_or_startup(&live, "shutdown region owner").unwrap();
                assert_eq!(
                    TickGuard::guard_chunk(&live, chunk, GuardSeverity::Throw, "edit"),
                    Ok(GuardOutcome::Allowed)
                );
                assert!(TickGuard::guard_chunk(&live, far, GuardSeverity::Throw, "edit").is_err());
            }));
        });
        assert!(TickGuard::ensure_global_or_startup(&live, "global owner").is_err());
        assert!(!TickGuard::is_tick_thread());
    }
}
