use super::TickWorld;
use crate::config::GuardSeverity;
use crate::region::ChunkPos;
use std::fmt;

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

impl TickGuard {
    pub fn guard_chunk(
        world: &TickWorld,
        chunk: ChunkPos,
        severity: GuardSeverity,
        reason: &str,
    ) -> Result<GuardOutcome, GuardError> {
        let is_tick_thread = TickWorld::is_worker();
        let owns_target = is_tick_thread && severity != GuardSeverity::Silent && world.owns(chunk);
        Self::check(is_tick_thread, owns_target, severity, reason, Some(chunk))
    }

    pub fn guard_owner(
        is_tick_thread: bool,
        owns_target: bool,
        severity: GuardSeverity,
        reason: &str,
    ) -> Result<GuardOutcome, GuardError> {
        Self::check(is_tick_thread, owns_target, severity, reason, None)
    }

    fn check(
        is_tick_thread: bool,
        owns_target: bool,
        severity: GuardSeverity,
        reason: &str,
        chunk: Option<ChunkPos>,
    ) -> Result<GuardOutcome, GuardError> {
        if is_tick_thread && (owns_target || severity == GuardSeverity::Silent) {
            return Ok(GuardOutcome::Allowed);
        }
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let mut message = format!("Thread failed main thread check: {reason}, context={name}");
        if let Some(chunk) = chunk {
            message.push_str(&format!(", chunk_pos=[{}, {}]", chunk.x, chunk.z));
        }
        eprintln!("{message}");
        if !is_tick_thread {
            Err(GuardError::NotTickThread(reason.into()))
        } else if severity == GuardSeverity::Throw {
            Err(GuardError::WrongOwner(reason.into()))
        } else {
            Ok(GuardOutcome::Warned(message))
        }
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
