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
        let main_thread_check = || {
            format!(
                "Thread failed main thread check: {reason}, context={}",
                context.thread_context,
            )
        };
        if severity != GuardSeverity::Throw && !context.is_tick_thread {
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
        if thread == TickThread::Shutdown
            || (started && thread == TickThread::Global)
            || (!started && thread == TickThread::Startup)
        {
            return Ok(());
        }
        let message = if started {
            reason.into()
        } else {
            format!("Thread failed startup thread check: {reason}, context={thread_context}")
        };
        log(TickDiagnostic {
            level: TickLogLevel::Error,
            message,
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
        if started && !owns_target() {
            log(TickDiagnostic {
                level: TickLogLevel::Error,
                message: format!(
                    "Thread failed main thread check: {reason}, context={thread_context}"
                ),
                cause: TickLogCause::Throwable,
            });
            return Err(TickGuardError(reason.into()));
        }
        Ok(())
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
