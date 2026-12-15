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

    /// The ownership check can describe either an entity or a block/chunk.
    pub fn guard(
        severity: GuardSeverity,
        is_tick_thread: bool,
        owns_target: impl FnOnce() -> bool,
        reason: &str,
        log: impl FnOnce(&str),
    ) -> Result<(), TickGuardError> {
        if !is_tick_thread {
            log(reason);
            return Err(TickGuardError(reason.into()));
        }
        if severity != GuardSeverity::Silent && !owns_target() {
            log(reason);
            if severity == GuardSeverity::Throw {
                return Err(TickGuardError(reason.into()));
            }
        }
        Ok(())
    }

    pub fn ensure_global_or_startup(
        started: bool,
        thread: TickThread,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        if thread == TickThread::Shutdown
            || (started && thread == TickThread::Global)
            || (!started && thread == TickThread::Startup)
        {
            return Ok(());
        }
        Err(TickGuardError(reason.into()))
    }

    pub fn hard_throw_if_started(
        started: bool,
        owns_target: impl FnOnce() -> bool,
        reason: &str,
    ) -> Result<(), TickGuardError> {
        if started && !owns_target() {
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
