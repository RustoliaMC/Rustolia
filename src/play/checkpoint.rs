//! The current inventory, open menu and last confirmed pose live on each
//! connection. Let that thread settle a copy at a packet boundary, and keep
//! pickups/transfers from crossing the player and ground saves. Region and
//! global ticks never wait on this barrier.
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Checkpoints {
    // Fast path for player polls. Only saves requiring player snapshots set
    // this flag, while State::saving serializes every host checkpoint.
    active: AtomicBool,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    saving: bool,
    transfers_paused: usize,
    transfers: usize,
    publishing: usize,
    generation: u64,
    sessions: usize,
    pending: usize,
    error: Option<io::Error>,
}

pub(super) struct Session<'a> {
    group: &'a Checkpoints,
    generation: u64,
    saved_on_exit: bool,
}

pub(super) struct Pause<'a> {
    group: &'a Checkpoints,
    pub save_ground_and_chunks: bool,
}

pub(super) struct TransferPause<'a>(&'a Checkpoints);

impl Drop for TransferPause<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().transfers_paused -= 1;
    }
}

pub(super) struct Reservation<'a> {
    group: &'a Checkpoints,
    publication: bool,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut state = self.group.state.lock().unwrap();
        state.transfers -= 1;
        if self.publication {
            state.publishing -= 1;
        }
        self.group.changed.notify_all();
    }
}

impl Checkpoints {
    /// A death sweep must drain short portal publications (including
    /// pearls), but never wait for a plugin teleport's owner dispatch.
    pub(super) fn pause_transfers(&self) -> TransferPause<'_> {
        let mut state = self.state.lock().unwrap();
        state.transfers_paused += 1;
        let _state = self
            .changed
            .wait_while(state, |s| s.publishing != 0)
            .unwrap();
        TransferPause(self)
    }

    fn reserve(&self, publication: bool) -> Option<Reservation<'_>> {
        let mut state = self.state.try_lock().ok()?;
        if state.saving || state.transfers_paused != 0 {
            return None;
        }
        state.transfers += 1;
        state.publishing += usize::from(publication);
        Some(Reservation {
            group: self,
            publication,
        })
    }

    pub(super) fn reserve_teleport(&self) -> Option<Reservation<'_>> {
        self.reserve(false)
    }

    pub(super) fn try_transfer(&self, publish: impl FnOnce()) -> bool {
        let Some(_reservation) = self.reserve(true) else {
            return false;
        };
        publish();
        true
    }

    pub fn register(&self) -> Session<'_> {
        let mut state = self
            .changed
            .wait_while(self.state.lock().unwrap(), |state| state.saving)
            .unwrap();
        state.sessions += 1;
        Session {
            group: self,
            generation: state.generation,
            saved_on_exit: false,
        }
    }

    pub fn pause(&self, timeout: Duration) -> io::Result<Pause<'_>> {
        self.pause_selected(timeout, true)
    }

    pub fn pause_selected(&self, timeout: Duration, players: bool) -> io::Result<Pause<'_>> {
        let mut state = self.state.lock().unwrap();
        if state.saving {
            return Err(io::Error::new(io::ErrorKind::WouldBlock, "already saving"));
        }
        state.saving = true;
        // Serialize all writes and exclude new sessions. Only ask existing
        // connections to stop and save when player data was selected.
        let pause = Pause {
            group: self,
            save_ground_and_chunks: players || state.sessions == 0,
        };
        if players {
            state.generation = state.generation.wrapping_add(1);
            state.pending = state.sessions;
            state.error = None;
            self.active.store(true, Ordering::Release);
        }
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, timeout, |state| {
                (!players || state.error.is_none())
                    && (state.transfers != 0 || players && state.pending != 0)
            })
            .unwrap();
        // Do not hold the mutex during any disk access. The guard releases
        // participants even on a save error, timeout, or unwinding.
        let error = players.then(|| state.error.take()).flatten().or_else(|| {
            (state.transfers != 0 || players && state.pending != 0).then(|| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out waiting for player saves or transfers",
                )
            })
        });
        drop(state);
        match error {
            Some(e) => Err(e),
            None => Ok(pause),
        }
    }
}

impl Drop for Pause<'_> {
    fn drop(&mut self) {
        let mut state = self.group.state.lock().unwrap();
        state.saving = false;
        self.group.active.store(false, Ordering::Release);
        self.group.changed.notify_all();
    }
}

impl Session<'_> {
    pub fn poll(&mut self, save: impl FnOnce() -> io::Result<()>) {
        let group = self.group;
        if !group.active.load(Ordering::Acquire) {
            return;
        }
        let generation = group.state.lock().unwrap().generation;
        if generation == self.generation {
            return;
        }
        let result = save();
        let mut state = group.state.lock().unwrap();
        // A timed-out request may have been superseded during the save.
        if generation != state.generation {
            return;
        }
        self.generation = generation;
        state.pending -= 1;
        if let Err(error) = result {
            state.error.get_or_insert(error);
        }
        group.changed.notify_all();
        let _state = group
            .changed
            .wait_while(state, |state| {
                state.generation == generation && group.active.load(Ordering::Relaxed)
            })
            .unwrap();
    }

    pub fn saved_on_exit(mut self) {
        self.saved_on_exit = true;
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let mut state = self.group.state.lock().unwrap();
        state.sessions -= 1;
        // A disconnect can be inside its final save when a request starts.
        if self.generation != state.generation {
            state.pending -= 1;
            if !self.saved_on_exit {
                state
                    .error
                    .get_or_insert_with(|| io::Error::other("player exited without saving"));
            }
            self.group.changed.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Instant;

    const LIMIT: Duration = Duration::from_secs(5);

    fn until_active(group: &Checkpoints) {
        let end = Instant::now() + LIMIT;
        while !group.active.load(Ordering::Acquire) {
            assert!(Instant::now() < end, "no save request");
            thread::yield_now();
        }
    }

    #[test]
    fn save_holds_both_sessions_until_the_snapshot_is_complete() {
        let group = Checkpoints::default();
        let left = group.register();
        let right = group.register();
        let (wrote, saved) = mpsc::channel();
        let (exit, resumed) = mpsc::channel();
        thread::scope(|scope| {
            for (mut player, id) in [(left, 1), (right, 2)] {
                let group = &group;
                let wrote = wrote.clone();
                let exit = exit.clone();
                scope.spawn(move || {
                    until_active(group);
                    player.poll(|| {
                        wrote.send(id).unwrap();
                        Ok(())
                    });
                    exit.send(id).unwrap();
                });
            }
            let pause = group.pause(LIMIT).unwrap();
            assert_eq!(saved.try_iter().sum::<i32>(), 3);
            assert!(resumed.try_recv().is_err());
            assert_eq!(
                group.pause(Duration::ZERO).err().unwrap().kind(),
                io::ErrorKind::WouldBlock
            );
            drop(pause);
            resumed.recv_timeout(LIMIT).unwrap();
            resumed.recv_timeout(LIMIT).unwrap();
        });
        group.pause(Duration::ZERO).unwrap();
    }

    #[test]
    fn errors_and_timeouts_release_waiters_and_do_not_end_the_session() {
        let group = Checkpoints::default();
        let mut player = group.register();
        assert_eq!(
            group.pause(Duration::ZERO).err().unwrap().kind(),
            io::ErrorKind::TimedOut
        );
        for fail in [true, false] {
            thread::scope(|scope| {
                scope.spawn(|| {
                    until_active(&group);
                    player.poll(|| {
                        if fail {
                            Err(io::ErrorKind::PermissionDenied.into())
                        } else {
                            Ok(())
                        }
                    });
                });
                let result = group.pause(LIMIT).err().map(|e| e.kind());
                assert_eq!(result, fail.then_some(io::ErrorKind::PermissionDenied));
            });
        }
    }

    #[test]
    fn concurrent_disconnect_must_finish_its_final_save() {
        for saved in [false, true] {
            let group = Checkpoints::default();
            let player = group.register();
            thread::scope(|scope| {
                let group = &group;
                scope.spawn(move || {
                    until_active(group);
                    if saved {
                        player.saved_on_exit();
                    } else {
                        drop(player);
                    }
                });
                assert_eq!(group.pause(LIMIT).is_ok(), saved);
            });
        }
    }
}

#[test]
fn transfer_reservations_do_not_block_sessions_or_checkpoint_deadlines() {
    let group = Checkpoints::default();
    let first = group.reserve_teleport().unwrap();
    let second = group.reserve_teleport().unwrap();
    assert!(group.state.try_lock().is_ok());
    drop(group.register());
    for players in [false, true] {
        assert_eq!(
            group
                .pause_selected(Duration::ZERO, players)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::TimedOut
        );
    }
    drop(first);
    assert!(group.pause(Duration::ZERO).is_err());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !group.active.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            assert!(group.reserve_teleport().is_none());
            drop(second);
        });
        let _paused = group.pause(Duration::from_secs(5)).unwrap();
        assert!(!group.try_transfer(|| unreachable!()));
    });
    assert!(group.try_transfer(|| assert!(group.state.try_lock().is_ok())));
}
