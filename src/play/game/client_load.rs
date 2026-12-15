//! Client readiness is independent of position confirmation. The server
//! opens the damage and input gates after a player-loaded packet or sixty
//! ticks of the player's own clock, whichever arrives first.
use super::*;

const TIMEOUT: u8 = 60;

pub(super) struct ClientLoad {
    remaining: u8,
    waiting_for_respawn: bool,
    pending: Option<bool>,
}

impl Default for ClientLoad {
    fn default() -> Self {
        Self {
            remaining: TIMEOUT,
            waiting_for_respawn: false,
            pending: None,
        }
    }
}

impl ClientLoad {
    pub(super) fn ready(&self) -> bool {
        !self.waiting_for_respawn && self.remaining == 0
    }

    pub(super) fn died(&mut self) {
        self.waiting_for_respawn = true;
    }

    pub(super) fn confirm(&mut self) {
        self.mark(false);
    }

    fn mark(&mut self, timeout: bool) {
        if !self.ready() {
            self.pending = Some(timeout);
        }
        self.remaining = 0;
    }

    pub(super) fn advance(&mut self, ticks: i64) {
        if self.remaining > 0 && ticks > 0 {
            if ticks >= i64::from(self.remaining) {
                self.mark(true);
            } else {
                self.remaining -= ticks as u8;
            }
        }
    }

    pub(super) fn notify(&mut self, slot: &Slot) -> io::Result<()> {
        if let Some(timeout) = self.pending.take() {
            slot.notify_loaded(timeout)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_load_and_teleport_are_independent_across_timeout_and_death() {
        let mut load = ClientLoad::default();
        load.advance(59);
        assert!(!load.ready());
        load.confirm();
        assert!(load.ready());
        assert_eq!(load.pending.take(), Some(false));
        load.confirm();
        load.advance(60);
        assert!(load.pending.is_none());
        load.died();
        assert!(!load.ready());
        load.advance(100);
        assert!(!load.ready());
        load = ClientLoad::default();
        load.advance(59);
        assert!(!load.ready());
        load.advance(1);
        assert!(load.ready());
        assert_eq!(load.pending.take(), Some(true));
        load.confirm();
        assert!(load.pending.is_none());
    }

    #[test]
    #[ignore = "requires JDK 25 and the assembled Canvas server"]
    fn paper_load_callbacks_and_sixty_tick_fallback_match_canvas_listener() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("load.bin");
        let result = std::process::Command::new(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        })
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/client_load/trace.gradle",
            ":canvas-server:rustoliaClientLoadTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .output()
        .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        let bytes = std::fs::read(trace).unwrap();
        assert_eq!(bytes.len(), 209 * 3);
        let mut load = ClientLoad::default();
        for (i, &[step, ready, event]) in bytes.as_chunks::<3>().0.iter().enumerate() {
            match step {
                b'R' => load = ClientLoad::default(),
                b'D' => load.died(),
                b't' => load.advance(1),
                b'A' => load.confirm(),
                _ => panic!("unknown step"),
            }
            assert_eq!(load.ready(), ready != 0, "step {i}");
            assert_eq!(
                load.pending.take(),
                match event {
                    0 => None,
                    1 => Some(false),
                    2 => Some(true),
                    _ => panic!("invalid event"),
                },
                "step {i}"
            );
        }
    }
}
