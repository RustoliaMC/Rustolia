//! Portal workers resolve destination terrain outside any region. Tasks
//! carry no player connection or owner locks, and retain worlds only while
//! running. Dropping an unstarted task returns its mob to the source.
use super::{BuiltinDimension, Mounted, World};
use crate::play::checkpoint::Checkpoints;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce(&World, &Arc<Checkpoints>) -> io::Result<()> + Send>;
type Destinations = Arc<[(Arc<str>, Weak<World>)]>;

#[derive(Clone)]
pub(in crate::play) struct Queue {
    running: Arc<AtomicBool>,
    destinations: Destinations,
    jobs: mpsc::SyncSender<(Arc<str>, Job)>,
}

/// Wake promptly when Worker::stop cancels a pending owner or loader wait.
pub(in crate::play) fn receive<T>(
    result: &mpsc::Receiver<T>,
    timeout: Duration,
    running: &AtomicBool,
) -> Result<T, mpsc::RecvTimeoutError> {
    let start = Instant::now();
    while running.load(Ordering::Acquire) {
        let remaining = timeout.saturating_sub(start.elapsed());
        match result.recv_timeout(remaining.min(Duration::from_millis(25))) {
            Err(mpsc::RecvTimeoutError::Timeout) if start.elapsed() < timeout => continue,
            outcome => return outcome,
        }
    }
    Err(mpsc::RecvTimeoutError::Disconnected)
}

impl Queue {
    pub(in crate::play) fn running(&self) -> Arc<AtomicBool> {
        self.running.clone()
    }

    fn active_key(&self, target: &str) -> Option<&Arc<str>> {
        if !self.running.load(Ordering::Acquire) {
            return None;
        }
        self.destinations.iter().find_map(|(key, world)| {
            (key.as_ref() == target && world.upgrade().is_some_and(|world| world.mount.is_active()))
                .then_some(key)
        })
    }

    pub(in crate::play) fn mounted(&self, target: BuiltinDimension) -> bool {
        self.active_key(target.id()).is_some()
    }

    pub(in crate::play) fn submit(
        &self,
        target: BuiltinDimension,
        job: impl FnOnce(&World, &Arc<Checkpoints>) -> io::Result<()> + Send + 'static,
    ) -> bool {
        self.submit_key(target.id(), job)
    }

    pub(in crate::play) fn submit_key(
        &self,
        target: &str,
        job: impl FnOnce(&World, &Arc<Checkpoints>) -> io::Result<()> + Send + 'static,
    ) -> bool {
        self.active_key(target)
            .is_some_and(|key| self.jobs.try_send((key.clone(), Box::new(job))).is_ok())
    }
}

pub(super) struct Worker {
    running: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Worker {
    pub(super) fn start(
        levels: &[Mounted],
        checkpoints: &Arc<Checkpoints>,
    ) -> io::Result<Option<Self>> {
        let destinations: Destinations = levels
            .iter()
            .filter(|level| !level.world.staged_copy())
            .map(|level| {
                (
                    Arc::from(level.world.dimension_key()),
                    Arc::downgrade(&level.world),
                )
            })
            .collect();
        // A single generated dimension may still have linked gateways.
        if destinations.is_empty() {
            return Ok(None);
        }
        let (jobs, incoming) = mpsc::sync_channel::<(Arc<str>, Job)>(32);
        let running = Arc::new(AtomicBool::new(true));
        let active = running.clone();
        let checkpoints = checkpoints.clone();
        let enabled = destinations.clone();
        let handle = thread::Builder::new()
            .name("mob-portals".into())
            .spawn(move || {
                while active.load(Ordering::Acquire) {
                    match incoming.recv_timeout(Duration::from_millis(100)) {
                        Ok((id, job)) => {
                            if !active.load(Ordering::Acquire) {
                                break;
                            }
                            if let Some(world) = destinations
                                .iter()
                                .find(|(key, _)| key.as_ref() == id.as_ref())
                                .and_then(|(_, world)| Weak::upgrade(world))
                                && let Some(Err(error)) =
                                    world.mount.with_portal_job(|| job(&world, &checkpoints))
                            {
                                eprintln!("Mob portal transfer to {id} failed: {error}");
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })?;
        let queue = Queue {
            running: running.clone(),
            jobs,
            destinations: enabled,
        };
        for level in levels {
            level.world.bind_mob_portals(queue.clone());
        }
        Ok(Some(Self {
            running,
            thread: Mutex::new(Some(handle)),
        }))
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        self.running.store(false, Ordering::Release);
        if let Some(thread) = self.thread.lock().unwrap().take() {
            thread
                .join()
                .map_err(|_| io::Error::other("mob portal worker failed"))?;
        }
        Ok(())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
    }
}

#[test]
fn stop_interrupts_blocked_owner_wait() {
    let running = Arc::new(AtomicBool::new(true));
    let active = running.clone();
    let (_sender, result) = mpsc::channel::<()>();
    let (started, waiting) = mpsc::channel();
    let worker = Worker {
        running,
        thread: Mutex::new(Some(thread::spawn(move || {
            started.send(()).unwrap();
            assert_eq!(
                receive(&result, Duration::from_secs(10), &active),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
        }))),
    };
    waiting.recv().unwrap();
    let start = Instant::now();
    worker.stop().unwrap();
    assert!(start.elapsed() < Duration::from_secs(1));
}
