//! A bounded background pool for Moonrise chunk progression. The background
//! job owns its inputs. Applying the result requires a live Folia region claim.

use super::{RegionDataMut, ScheduleError, TickWorld};
use crate::moonrise_paper::chunk::ChunkStatus;
use crate::moonrise_paper::chunk_tasks::{ChunkBackend, ChunkProgressionTask, ChunkTaskScheduler};
use crate::moonrise_paper::runtime::{FoliaWatchdogThread, WatchdogReport};
use crate::region::ChunkPos;
use std::collections::BTreeMap;
use std::io;
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::Instant;

pub use crate::moonrise_paper::chunk_tasks::{ChunkTaskError, TaskStage};
pub use crate::moonrise_paper::region::Priority;

#[derive(Clone, Copy)]
pub struct ChunkRequest {
    pub chunk: ChunkPos,
    pub target: ChunkStatus,
    pub priority: Priority,
}

struct Progress {
    task: ChunkProgressionTask<()>,
    cancelled: bool,
}

/// A handle to queued or running chunk work. A running job can check
/// cancellation between stages and read its current elevated priority.
#[derive(Clone)]
pub struct ChunkJob {
    id: u64,
    shared: Weak<Shared>,
    progress: Arc<Mutex<Progress>>,
}

type Work = Box<dyn FnOnce(bool) + Send>;

struct Entry {
    job: ChunkJob,
    run: Work,
}

#[derive(Default)]
struct Queue {
    waiting: BTreeMap<(Priority, u64), Entry>,
    running: usize,
    next: u64,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
    watchdog: FoliaWatchdogThread,
}

impl ChunkJob {
    pub fn stage(&self) -> TaskStage {
        self.progress.lock().unwrap().task.stage()
    }

    pub fn priority(&self) -> Priority {
        self.progress.lock().unwrap().task.priority()
    }

    pub fn is_cancelled(&self) -> bool {
        self.progress.lock().unwrap().cancelled
    }

    pub fn raise_priority(&self, priority: Priority) -> bool {
        let Some(shared) = self.shared.upgrade() else {
            return false;
        };
        let mut queue = shared.queue.lock().unwrap();
        let mut progress = self.progress.lock().unwrap();
        let old = progress.task.priority();
        if progress.cancelled
            || priority >= old
            || !matches!(
                progress.task.stage(),
                TaskStage::Queued | TaskStage::Running
            )
        {
            return false;
        }
        progress.task.raise_priority(priority);
        if let Some(entry) = queue.waiting.remove(&(old, self.id)) {
            queue.waiting.insert((priority, self.id), entry);
        }
        true
    }

    /// Remove a queued job immediately or request cooperative cancellation
    /// of a running job. The owner receives one terminal result.
    pub fn cancel(&self) -> bool {
        let Some(shared) = self.shared.upgrade() else {
            return false;
        };
        let removed = {
            let mut queue = shared.queue.lock().unwrap();
            let mut progress = self.progress.lock().unwrap();
            if progress.cancelled {
                return false;
            }
            let removed = match progress.task.stage() {
                TaskStage::Queued => {
                    let key = (progress.task.priority(), self.id);
                    let entry = queue.waiting.remove(&key).expect("queued chunk job");
                    progress.task.cancel();
                    Some(entry)
                }
                TaskStage::Running => None,
                _ => return false,
            };
            progress.cancelled = true;
            removed
        };
        if let Some(entry) = removed {
            (entry.run)(false);
        }
        true
    }
}

/// Supervises background workers for one world. Capacity counts both queued
/// and running jobs. Each job also reserves capacity in the owner's queue.
#[must_use]
pub struct MoonriseChunkExecutor {
    world: Weak<TickWorld>,
    shared: Arc<Shared>,
    capacity: usize,
    workers: Vec<JoinHandle<()>>,
}

impl MoonriseChunkExecutor {
    pub fn start(
        world: &Arc<TickWorld>,
        workers: NonZeroUsize,
        capacity: NonZeroUsize,
    ) -> io::Result<Self> {
        let mut executor = Self {
            world: Arc::downgrade(world),
            shared: Arc::default(),
            capacity: capacity.get(),
            workers: Vec::new(),
        };
        for index in 0..workers.get().min(capacity.get()) {
            let shared = Arc::clone(&executor.shared);
            executor.workers.push(
                thread::Builder::new()
                    .name(format!("rustolia-moonrise-{index}"))
                    .spawn(move || shared.worker())?,
            );
        }
        Ok(executor)
    }

    /// Submit background load, generation or lighting work, followed by a
    /// callback on the chunk's current owner. Shutdown of the tick world
    /// drops unclaimed completions, like other region tasks.
    pub fn submit<T: Send + 'static>(
        &self,
        request: ChunkRequest,
        work: impl FnOnce(&ChunkJob) -> Result<T, ChunkTaskError> + Send + 'static,
        complete: impl FnOnce(RegionDataMut<'_>, Result<T, ChunkTaskError>) + Send + 'static,
    ) -> Result<ChunkJob, ScheduleError> {
        let world = self.world.upgrade().ok_or(ScheduleError::Stopped)?;
        let mut queue = self.shared.queue.lock().unwrap();
        if queue.closed {
            return Err(ScheduleError::Stopped);
        }
        if queue.waiting.len() + queue.running >= self.capacity {
            return Err(ScheduleError::QueueFull);
        }
        let completion = world.reserve_owner_completion(request.chunk)?;
        let mut task = ChunkProgressionTask::new(
            crate::moonrise_paper::ChunkPos::new(request.chunk.x, request.chunk.z),
            request.target,
            request.priority,
        );
        task.schedule();
        let job = ChunkJob {
            id: queue.next,
            shared: Arc::downgrade(&self.shared),
            progress: Arc::new(Mutex::new(Progress {
                task,
                cancelled: false,
            })),
        };
        queue.next += 1;
        let handle = job.clone();
        let run = Box::new(move |claimed| {
            let (priority, result) = if claimed {
                let result = if handle.is_cancelled() {
                    Err(ChunkTaskError::Cancelled)
                } else {
                    catch_unwind(AssertUnwindSafe(|| work(&handle))).unwrap_or_else(|_| {
                        Err(ChunkTaskError::Backend("chunk job panicked".into()))
                    })
                };
                let mut progress = handle.progress.lock().unwrap();
                let result = if progress.cancelled {
                    Err(ChunkTaskError::Cancelled)
                } else {
                    result
                };
                progress.cancelled = matches!(result, Err(ChunkTaskError::Cancelled));
                progress
                    .task
                    .complete(result.as_ref().map(|_| ()).map_err(Clone::clone));
                (progress.task.priority(), result)
            } else {
                (handle.priority(), Err(ChunkTaskError::Cancelled))
            };
            completion.deliver(owner_priority(priority), move |owner| {
                complete(owner, result)
            });
        });
        queue.waiting.insert(
            (request.priority, job.id),
            Entry {
                job: job.clone(),
                run,
            },
        );
        self.shared.changed.notify_one();
        Ok(job)
    }

    /// Run Moonrise's persisted chunk, entity and POI load against a backend
    /// owned by this job. The result is installed by the caller on the owner.
    pub fn submit_load<B: ChunkBackend + Send + 'static>(
        &self,
        chunk: ChunkPos,
        priority: Priority,
        backend: B,
        generate: bool,
        complete: impl FnOnce(RegionDataMut<'_>, Result<B::Chunk, ChunkTaskError>) + Send + 'static,
    ) -> Result<ChunkJob, ScheduleError>
    where
        B::Chunk: Send + 'static,
    {
        self.submit_progression(
            ChunkRequest {
                chunk,
                target: ChunkStatus::Empty,
                priority,
            },
            backend,
            generate,
            complete,
        )
    }

    /// Run the ported Moonrise progression through the requested status,
    /// including dependencies, generation, lighting and full promotion.
    /// Poll control between stages so running jobs can react to changes.
    pub fn submit_progression<B: ChunkBackend + Send + 'static>(
        &self,
        request: ChunkRequest,
        backend: B,
        generate: bool,
        complete: impl FnOnce(RegionDataMut<'_>, Result<B::Chunk, ChunkTaskError>) + Send + 'static,
    ) -> Result<ChunkJob, ScheduleError>
    where
        B::Chunk: Send + 'static,
    {
        self.submit(
            request,
            move |job| {
                let mut scheduler = ChunkTaskScheduler::new(backend);
                let pos = crate::moonrise_paper::ChunkPos::new(request.chunk.x, request.chunk.z);
                for stage in ChunkStatus::ALL
                    .into_iter()
                    .take_while(|&stage| stage <= request.target)
                {
                    if job.is_cancelled() {
                        return Err(ChunkTaskError::Cancelled);
                    }
                    scheduler.advance(pos, stage, generate, job.priority())?;
                }
                scheduler.unload(pos).ok_or(ChunkTaskError::MissingChunk)
            },
            complete,
        )
    }

    /// Inspect background jobs using Moonrise's watchdog timing.
    pub fn poll_watchdog(&self, now: Instant) -> Vec<WatchdogReport> {
        self.world.upgrade().map_or_else(Vec::new, |world| {
            world.poll_tick_watchdog(&self.shared.watchdog, now)
        })
    }

    /// Stop accepting work and finish all admitted background jobs.
    /// Owner callbacks remain scheduled on their world.
    pub fn shutdown(self) {
        drop(self);
    }
}

impl Drop for MoonriseChunkExecutor {
    fn drop(&mut self) {
        self.shared.queue.lock().unwrap().closed = true;
        self.shared.changed.notify_all();
        let current = thread::current().id();
        if self
            .workers
            .iter()
            .all(|worker| worker.thread().id() != current)
        {
            for worker in self.workers.drain(..) {
                let _ = worker.join();
            }
        }
    }
}

impl Shared {
    fn worker(&self) {
        loop {
            let entry = {
                let mut queue = self.queue.lock().unwrap();
                loop {
                    if let Some((_, entry)) = queue.waiting.pop_first() {
                        queue.running += 1;
                        entry.job.progress.lock().unwrap().task.begin();
                        break entry;
                    }
                    if queue.closed {
                        return;
                    }
                    queue = self.changed.wait(queue).unwrap();
                }
            };
            self.watchdog
                .add_tick(entry.job.id, Instant::now(), None, thread::current());
            // A failed owner submission (for example, a poisoned world)
            // must release the pool slot and let other jobs proceed.
            let _ = catch_unwind(AssertUnwindSafe(|| (entry.run)(true)));
            self.watchdog.remove_tick(entry.job.id);
            self.queue.lock().unwrap().running -= 1;
        }
    }
}

fn owner_priority(priority: Priority) -> crate::queue::Priority {
    use crate::queue::Priority as Owner;
    match priority {
        Priority::Blocking => Owner::Blocking,
        Priority::Highest => Owner::Highest,
        Priority::Higher => Owner::Higher,
        Priority::High => Owner::High,
        Priority::Normal => Owner::Normal,
        Priority::Low => Owner::Low,
        Priority::Lower => Owner::Lower,
        Priority::Lowest => Owner::Lowest,
        Priority::Idle => Owner::Idle,
    }
}
