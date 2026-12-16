use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardSeverity {
    Silent,
    Log,
    Throw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickThread {
    Other,
    Startup,
    Region,
    Global,
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TickGuardError(pub String);

impl fmt::Display for TickGuardError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for TickGuardError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickCheckContext<'a> {
    pub is_tick_thread: bool,
    pub thread_context: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickLogLevel {
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickLogCause {
    Throwable,
    ThreadViolationException,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TickDiagnostic {
    pub level: TickLogLevel,
    pub message: String,
    pub cause: TickLogCause,
}

thread_local! {
    static INSIDE_TICK: Cell<bool> = const { Cell::new(false) };
}

pub struct TickGuard(PhantomData<Rc<()>>);

impl TickGuard {
    pub fn enter() -> Result<Self, TickGuardError> {
        if INSIDE_TICK.replace(true) {
            return Err(TickGuardError(
                "tick already in progress on this thread".into(),
            ));
        }
        Ok(Self(PhantomData))
    }

    pub fn is_inside_tick() -> bool {
        INSIDE_TICK.get()
    }

    /// Checks ownership when the caller already has a predicate for the target.
    pub fn guard(
        severity: GuardSeverity,
        is_tick_thread: bool,
        owns_target: impl FnOnce() -> bool,
        reason: &str,
        log: impl FnOnce(&str),
    ) -> Result<(), TickGuardError> {
        Self::check_target(
            severity,
            TickCheckContext {
                is_tick_thread,
                thread_context: "",
            },
            owns_target,
            reason,
            String::new,
            |_| log(reason),
        )
        .map_err(|_| TickGuardError(reason.into()))
    }

    pub fn guard_block(
        severity: GuardSeverity,
        context: TickCheckContext<'_>,
        world: &str,
        [x, _, z]: [i32; 3],
        reason: &str,
        owns_chunk: impl FnOnce(&str, [i32; 2]) -> bool,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        Self::guard_chunk(
            severity,
            context,
            world,
            [x >> 4, z >> 4],
            reason,
            owns_chunk,
            log,
        )
    }

    pub fn guard_chunk(
        severity: GuardSeverity,
        context: TickCheckContext<'_>,
        world: &str,
        [x, z]: [i32; 2],
        reason: &str,
        owns_chunk: impl FnOnce(&str, [i32; 2]) -> bool,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        Self::check_target(
            severity,
            context,
            || owns_chunk(world, [x, z]),
            reason,
            || format!(", world={world}, chunk_pos=[{x}, {z}]"),
            log,
        )
    }

    pub fn guard_entity(
        severity: GuardSeverity,
        context: TickCheckContext<'_>,
        entity: Option<&str>,
        reason: &str,
        owns_entity: impl FnOnce() -> bool,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        Self::check_target(
            severity,
            context,
            || entity.is_none() || owns_entity(),
            reason,
            || format!(", entity={}", entity.unwrap_or("null")),
            log,
        )
    }

    fn check_target(
        severity: GuardSeverity,
        context: TickCheckContext<'_>,
        owns_target: impl FnOnce() -> bool,
        reason: &str,
        describe_target: impl FnOnce() -> String,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        Self::guard_target_with_context(
            severity,
            || context.is_tick_thread,
            owns_target,
            || context.thread_context.to_owned(),
            describe_target,
            reason,
            log,
        )
    }

    /// The general tick predicate, owner predicate and diagnostic context
    /// are sampled only on the branches that use them.
    pub fn guard_target_with_context(
        severity: GuardSeverity,
        is_tick_thread: impl FnOnce() -> bool,
        owns_target: impl FnOnce() -> bool,
        thread_context: impl FnOnce() -> String,
        describe_target: impl FnOnce() -> String,
        reason: &str,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        let main_thread_check = || {
            format!(
                "Thread failed main thread check: {reason}, context={}",
                thread_context(),
            )
        };
        if severity != GuardSeverity::Throw && !is_tick_thread() {
            log(TickDiagnostic {
                level: TickLogLevel::Error,
                message: main_thread_check(),
                cause: TickLogCause::Throwable,
            });
            return Err(TickGuardError(reason.into()));
        }
        if severity == GuardSeverity::Silent || owns_target() {
            return Ok(());
        }
        let message = main_thread_check() + &describe_target();
        if severity == GuardSeverity::Throw {
            log(TickDiagnostic {
                level: TickLogLevel::Error,
                message: message.clone(),
                cause: TickLogCause::ThreadViolationException,
            });
            return Err(TickGuardError(message));
        }
        log(TickDiagnostic {
            level: TickLogLevel::Warn,
            message,
            cause: TickLogCause::Throwable,
        });
        Ok(())
    }

    pub fn ensure_is_tick_thread(
        is_tick_thread: impl FnOnce() -> bool,
        thread_context: impl FnOnce() -> String,
        reason: &str,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        Self::guard_target_with_context(
            GuardSeverity::Silent,
            is_tick_thread,
            || true,
            thread_context,
            String::new,
            reason,
            log,
        )
    }

    pub fn ensure_global_or_startup(
        started: bool,
        thread: TickThread,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        Self::ensure_global_or_startup_with_log(started, thread, "", reason, |_| {})
    }

    pub fn ensure_global_or_startup_with_log(
        started: bool,
        thread: TickThread,
        thread_context: &str,
        reason: &str,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        Self::ensure_global_or_startup_live(
            || thread == TickThread::Shutdown,
            || started,
            || thread == TickThread::Global,
            || thread == TickThread::Startup,
            || thread_context.to_owned(),
            reason,
            log,
        )
    }

    /// Startup owns the server until regions start, then only the global
    /// tick owns this check. The shutdown thread bypasses both branches.
    pub fn ensure_global_or_startup_live(
        is_shutdown: impl FnOnce() -> bool,
        has_started: impl FnOnce() -> bool,
        is_global_tick: impl FnOnce() -> bool,
        is_startup_thread: impl FnOnce() -> bool,
        thread_context: impl FnOnce() -> String,
        reason: &str,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        if is_shutdown() {
            return Ok(());
        }
        if has_started() {
            return Self::ensure_global_tick_thread(is_global_tick, reason, log);
        }
        if is_startup_thread() {
            return Ok(());
        }
        log(TickDiagnostic {
            level: TickLogLevel::Error,
            message: format!(
                "Thread failed startup thread check: {reason}, context={}",
                thread_context(),
            ),
            cause: TickLogCause::Throwable,
        });
        Err(TickGuardError(reason.into()))
    }

    pub fn ensure_global_tick_thread(
        is_global_tick: impl FnOnce() -> bool,
        reason: &str,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        if is_global_tick() {
            return Ok(());
        }
        log(TickDiagnostic {
            level: TickLogLevel::Error,
            message: reason.into(),
            cause: TickLogCause::Throwable,
        });
        Err(TickGuardError(reason.into()))
    }

    pub fn hard_throw_if_started(
        started: bool,
        owns_target: impl FnOnce() -> bool,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        Self::hard_throw_if_started_with_log(started, owns_target, "", reason, |_| {})
    }

    pub fn hard_throw_if_started_with_log(
        started: bool,
        owns_target: impl FnOnce() -> bool,
        thread_context: &str,
        reason: &str,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        Self::hard_throw_if_started_live(
            || started,
            owns_target,
            || thread_context.to_owned(),
            reason,
            log,
        )
    }

    pub fn hard_throw_if_started_live(
        has_started: impl FnOnce() -> bool,
        owns_target: impl FnOnce() -> bool,
        thread_context: impl FnOnce() -> String,
        reason: &str,
        log: impl FnOnce(TickDiagnostic),
    ) -> Result<(), TickGuardError> {
        if !has_started() {
            return Ok(());
        }
        Self::ensure_is_tick_thread(owns_target, thread_context, reason, log)
    }
}

impl Drop for TickGuard {
    fn drop(&mut self) {
        INSIDE_TICK.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_guard_resets_after_unwind_and_is_thread_local() {
        let _ = std::panic::catch_unwind(|| {
            let _guard = TickGuard::enter().unwrap();
            assert!(TickGuard::enter().is_err());
            assert!(
                std::thread::spawn(|| TickGuard::enter().is_ok())
                    .join()
                    .unwrap()
            );
            panic!("tick failure");
        });
        assert!(TickGuard::enter().is_ok());
    }

    #[test]
    fn tick_checks_follow_severity_and_server_phase() {
        assert!(
            TickGuard::guard(GuardSeverity::Silent, true, || panic!("unused"), "", |_| {}).is_ok()
        );
        let warned = Cell::new(false);
        assert!(
            TickGuard::guard(
                GuardSeverity::Log,
                true,
                || false,
                "owner",
                |_| warned.set(true)
            )
            .is_ok()
        );
        assert!(warned.get());
        assert!(TickGuard::guard(GuardSeverity::Throw, true, || false, "owner", |_| {}).is_err());
        assert!(TickGuard::ensure_global_or_startup(false, TickThread::Startup, "").is_ok());
        assert!(TickGuard::ensure_global_or_startup(true, TickThread::Startup, "").is_err());
        assert!(TickGuard::ensure_global_or_startup(true, TickThread::Shutdown, "").is_ok());
    }
}

#[cfg(test)]
mod live_guard_tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn live_phase_seams_check_only_the_current_owner_in_canvas_order() {
        TickGuard::ensure_global_or_startup_live(
            || true,
            || panic!("shutdown already owns the server"),
            || panic!("shutdown never checks global"),
            || panic!("shutdown never checks startup"),
            || panic!("no logging context"),
            "shutdown",
            |_| panic!("shutdown must pass"),
        )
        .unwrap();

        let events = RefCell::new(Vec::new());
        let error = TickGuard::ensure_global_or_startup_live(
            || {
                events.borrow_mut().push("shutdown");
                false
            },
            || {
                events.borrow_mut().push("started");
                true
            },
            || {
                events.borrow_mut().push("global");
                false
            },
            || panic!("regions already started"),
            || panic!("global failure logs plain reason"),
            "mutation",
            |diagnostic| {
                assert_eq!(diagnostic.level, TickLogLevel::Error);
                assert_eq!(diagnostic.cause, TickLogCause::Throwable);
                assert_eq!(diagnostic.message, "mutation");
                events.borrow_mut().push("log");
            },
        )
        .unwrap_err();
        assert_eq!(error.0, "mutation");
        assert_eq!(
            events.into_inner(),
            ["shutdown", "started", "global", "log"]
        );

        TickGuard::ensure_global_or_startup_live(
            || false,
            || false,
            || panic!("not started"),
            || true,
            || panic!("startup succeeded"),
            "load",
            |_| panic!("no warning"),
        )
        .unwrap();
    }

    #[test]
    fn strict_target_guard_checks_ownership_before_accessing_diagnostics() {
        let events = RefCell::new(Vec::new());
        let error = TickGuard::guard_target_with_context(
            GuardSeverity::Throw,
            || panic!("strict mode delegates to owner check"),
            || {
                events.borrow_mut().push("owns");
                false
            },
            || {
                events.borrow_mut().push("context");
                "region worker".into()
            },
            || {
                events.borrow_mut().push("target");
                ", world=test, chunk_pos=[-1, 2]".into()
            },
            "block edit",
            |diagnostic| {
                assert_eq!(diagnostic.cause, TickLogCause::ThreadViolationException);
                events.borrow_mut().push("log");
            },
        )
        .unwrap_err();
        assert_eq!(
            error.0,
            "Thread failed main thread check: block edit, context=region worker, world=test, chunk_pos=[-1, 2]"
        );
        assert_eq!(events.into_inner(), ["owns", "context", "target", "log"]);
    }

    #[test]
    fn started_guard_skips_ownership_until_start_and_preserves_error_reason() {
        TickGuard::hard_throw_if_started_live(
            || false,
            || panic!("startup must skip ownership"),
            || panic!("startup must skip diagnostics"),
            "edit",
            |_| panic!("no log"),
        )
        .unwrap();
        let error = TickGuard::hard_throw_if_started_live(
            || true,
            || false,
            || "other".into(),
            "edit",
            |diagnostic| {
                assert_eq!(
                    diagnostic.message,
                    "Thread failed main thread check: edit, context=other"
                );
                assert_eq!(diagnostic.cause, TickLogCause::Throwable);
            },
        )
        .unwrap_err();
        assert_eq!(error.0, "edit");
    }
}
