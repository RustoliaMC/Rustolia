use std::fmt;
use std::io;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(super) enum SessionError {
    /// The reason was already sent to the client.
    Disconnect(String),
    Fatal(io::Error),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disconnect(reason) => f.write_str(reason),
            Self::Fatal(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl From<io::Error> for SessionError {
    fn from(error: io::Error) -> Self {
        Self::Fatal(error)
    }
}

impl From<SessionError> for io::Error {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Disconnect(reason) => Self::new(io::ErrorKind::ConnectionAborted, reason),
            SessionError::Fatal(error) => error,
        }
    }
}

impl SessionError {
    #[cfg(test)]
    pub(super) fn kind(&self) -> io::ErrorKind {
        match self {
            Self::Disconnect(_) => io::ErrorKind::ConnectionAborted,
            Self::Fatal(error) => error.kind(),
        }
    }

    pub(super) fn finish(result: Result<(), Self>) -> io::Result<()> {
        match result {
            Ok(()) => Ok(()),
            Err(Self::Disconnect(reason)) => {
                Err(io::Error::new(io::ErrorKind::ConnectionAborted, reason))
            }
            Err(Self::Fatal(error)) => Err(error),
        }
    }

    pub(super) fn cleanup(
        result: &mut Result<(), Self>,
        action: &str,
        cleanup: io::Result<()>,
    ) -> bool {
        match cleanup {
            Ok(()) => true,
            Err(error) => {
                if result.is_ok() {
                    *result = Err(Self::Fatal(error));
                } else {
                    eprintln!("Play session cleanup ({action}): {error}");
                }
                false
            }
        }
    }
}

pub(super) enum PacketOutcome {
    Ignored,
    Resync,
}

#[derive(Default)]
pub(super) struct PacketDiagnostics {
    last: Option<Instant>,
}

impl PacketDiagnostics {
    pub(super) fn rejected(&mut self, outcome: PacketOutcome, reason: impl fmt::Display) {
        let now = Instant::now();
        if self
            .last
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(5))
        {
            return;
        }
        self.last = Some(now);
        let action = match outcome {
            PacketOutcome::Ignored => "ignored",
            PacketOutcome::Resync => "resync",
        };
        eprintln!("Play packet {action}: {reason}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_preserves_the_primary_session_error() {
        let mut result = Err(SessionError::Fatal(io::Error::new(
            io::ErrorKind::InvalidData,
            "primary failure",
        )));
        assert!(!SessionError::cleanup(
            &mut result,
            "save player profile",
            Err(io::Error::other("secondary failure")),
        ));
        let error = SessionError::finish(result).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "primary failure");
    }

    #[test]
    fn cleanup_preserves_an_explicit_disconnect_reason() {
        let mut result = Err(SessionError::Disconnect("disconnect.timeout".into()));
        SessionError::cleanup(
            &mut result,
            "park ride",
            Err(io::Error::other("cleanup failure")),
        );
        let error = SessionError::finish(result).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
        assert_eq!(error.to_string(), "disconnect.timeout");
    }

    #[test]
    fn cleanup_returns_the_first_failure_after_an_orderly_close() {
        let mut result = Ok(());
        SessionError::cleanup(
            &mut result,
            "park ride",
            Err(io::Error::other("first failure")),
        );
        SessionError::cleanup(
            &mut result,
            "save chunks",
            Err(io::Error::other("later failure")),
        );
        assert_eq!(
            SessionError::finish(result).unwrap_err().to_string(),
            "first failure"
        );
    }
}
