//! Write immutable owner snapshots through a bounded, FIFO Anvil writer.

use crate::{
    chunk::{ChunkData, DATA_VERSION},
    nbt::{self, Compound},
    storage::{self, Compression, RegionChunk, RegionFile, RegionPos},
};
use std::{
    collections::VecDeque,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    },
    thread::{self, JoinHandle},
};

/// A panicked writer must not turn every later checkpoint into a panic.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An immutable chunk publication includes dirty block entities in its NBT.
/// A separate entity-region payload can accompany the same publication.
#[derive(Debug)]
pub struct ChunkSnapshot {
    chunk: Arc<ChunkData>,
    entities: Option<Arc<Compound>>,
}

impl From<Arc<ChunkData>> for ChunkSnapshot {
    fn from(chunk: Arc<ChunkData>) -> Self {
        Self {
            chunk,
            entities: None,
        }
    }
}

impl From<ChunkData> for ChunkSnapshot {
    fn from(chunk: ChunkData) -> Self {
        Arc::new(chunk).into()
    }
}

impl ChunkSnapshot {
    pub fn with_entities(mut self, entities: Arc<Compound>) -> Self {
        self.entities = Some(entities);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsyncSaveProgress {
    pub queued: u64,
    pub in_flight: u64,
    pub completed: u64,
    pub failed: u64,
    /// Bytes published to region files and new sidecars, including Anvil framing.
    pub bytes_written: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LowDiskSpaceWarning {
    pub directory: PathBuf,
    pub available_bytes: u64,
    pub minimum_mib: u64,
}

#[derive(Default)]
struct Progress {
    queued: AtomicU64,
    in_flight: AtomicU64,
    completed: AtomicU64,
    failed: AtomicU64,
    bytes_written: AtomicU64,
    warning: Mutex<Option<LowDiskSpaceWarning>>,
    error: Mutex<Option<io::Error>>,
}

impl Progress {
    fn result(&self) -> io::Result<()> {
        match lock(&self.error).as_ref() {
            Some(error) => Err(error.raw_os_error().map_or_else(
                || io::Error::new(error.kind(), error.to_string()),
                io::Error::from_raw_os_error,
            )),
            None => Ok(()),
        }
    }
}

enum Work {
    Write(ChunkSnapshot),
    Flush(SyncSender<()>),
}

#[derive(Clone)]
pub struct AsyncSaveQueue {
    sender: Arc<Mutex<Option<SyncSender<Work>>>>,
    progress: Arc<Progress>,
}

impl AsyncSaveQueue {
    /// Return the intact snapshot on backpressure or shutdown so the owner
    /// can retain it for its next checkpoint.
    pub fn try_enqueue(
        &self,
        snapshot: impl Into<ChunkSnapshot>,
    ) -> Result<(), TrySendError<ChunkSnapshot>> {
        let snapshot = snapshot.into();
        let Ok(gate) = self.sender.try_lock() else {
            return Err(TrySendError::Full(snapshot));
        };
        let Some(sender) = gate.as_ref() else {
            return Err(TrySendError::Disconnected(snapshot));
        };
        self.progress.queued.fetch_add(1, Relaxed);
        match sender.try_send(Work::Write(snapshot)) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.progress.queued.fetch_sub(1, Relaxed);
                Err(match error {
                    TrySendError::Full(Work::Write(snapshot)) => TrySendError::Full(snapshot),
                    TrySendError::Disconnected(Work::Write(snapshot)) => {
                        TrySendError::Disconnected(snapshot)
                    }
                    _ => unreachable!("only write jobs are submitted by region owners"),
                })
            }
        }
    }

    pub fn try_enqueue_with_entities(
        &self,
        chunk: Arc<ChunkData>,
        entities: Arc<Compound>,
    ) -> Result<(), TrySendError<ChunkSnapshot>> {
        self.try_enqueue(ChunkSnapshot::from(chunk).with_entities(entities))
    }

    pub fn progress(&self) -> AsyncSaveProgress {
        let value = &self.progress;
        AsyncSaveProgress {
            queued: value.queued.load(Relaxed),
            in_flight: value.in_flight.load(Relaxed),
            completed: value.completed.load(Relaxed),
            failed: value.failed.load(Relaxed),
            bytes_written: value.bytes_written.load(Relaxed),
        }
    }

    pub fn take_low_disk_space_warning(&self) -> Option<LowDiskSpaceWarning> {
        lock(&self.progress.warning).take()
    }
}

/// Owns one writer so successive snapshots of the same Anvil file preserve
/// submission order. Use one coordinator per destination, with exclusive
/// write access to its region and entity directories.
pub struct AsyncRegionSaver {
    queue: AsyncSaveQueue,
    worker: Option<JoinHandle<()>>,
}

impl AsyncRegionSaver {
    pub fn new(
        world: impl AsRef<Path>,
        capacity: usize,
        minimum_free_mib: u64,
    ) -> io::Result<Self> {
        if capacity == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "save queue capacity must be positive",
            ));
        }
        let region = world.as_ref().join("region");
        let entities = world.as_ref().join("entities");
        fs::create_dir_all(&region)?;
        fs::create_dir_all(&entities)?;
        let (sender, receiver) = sync_channel(capacity);
        let progress = Arc::new(Progress::default());
        let worker_progress = progress.clone();
        let worker = thread::Builder::new()
            .name("region-checkpoint".into())
            .spawn(move || {
                run(
                    receiver,
                    &worker_progress,
                    &region,
                    &entities,
                    minimum_free_mib,
                );
            })?;
        Ok(Self {
            queue: AsyncSaveQueue {
                sender: Arc::new(Mutex::new(Some(sender))),
                progress,
            },
            worker: Some(worker),
        })
    }

    pub fn queue(&self) -> AsyncSaveQueue {
        self.queue.clone()
    }

    pub fn progress(&self) -> AsyncSaveProgress {
        self.queue.progress()
    }

    /// Wait for every accepted submission preceding this barrier.
    pub fn flush(&self) -> io::Result<()> {
        check_barrier_thread()?;
        let (done, wait) = sync_channel(1);
        lock(&self.queue.sender)
            .as_ref()
            .ok_or_else(worker_stopped)?
            .send(Work::Flush(done))
            .map_err(|_| worker_stopped())?;
        wait.recv().map_err(|_| worker_stopped())?;
        self.queue.progress.result()
    }

    /// Submit as many autosave snapshots as the bounded queue accepts without
    /// blocking and return how many were taken. Snapshots that do not fit stay
    /// in `pending`, in order, for the next autosave pass.
    pub fn enqueue_autosave(&self, pending: &mut VecDeque<ChunkSnapshot>) -> io::Result<usize> {
        let mut accepted = 0;
        while let Some(snapshot) = pending.pop_front() {
            match self.queue.try_enqueue(snapshot) {
                Ok(()) => accepted += 1,
                Err(TrySendError::Full(snapshot)) => {
                    pending.push_front(snapshot);
                    break;
                }
                Err(TrySendError::Disconnected(snapshot)) => {
                    pending.push_front(snapshot);
                    return Err(worker_stopped());
                }
            }
        }
        Ok(accepted)
    }

    /// Close admission and drain every accepted submission, even after errors.
    pub fn shutdown(&mut self) -> io::Result<()> {
        check_barrier_thread()?;
        lock(&self.queue.sender).take();
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| worker_stopped())?;
        }
        self.queue.progress.result()
    }

    /// Drain the queue, stop the worker and report the first write failure.
    pub fn flush_and_shutdown(&mut self) -> io::Result<()> {
        self.shutdown()
    }
}

impl Drop for AsyncRegionSaver {
    fn drop(&mut self) {
        // Closing admission lets the worker finish accepted jobs and exit.
        lock(&self.queue.sender).take();
        if let Some(worker) = self.worker.take() {
            // A tick worker must not block on disk I/O, so its drop detaches.
            if !crate::scheduler::TickWorld::is_worker() {
                let _ = worker.join();
            }
        }
    }
}

fn check_barrier_thread() -> io::Result<()> {
    if crate::scheduler::TickWorld::is_worker() {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "checkpoint barrier on tick worker",
        ));
    }
    Ok(())
}

fn worker_stopped() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "region checkpoint worker stopped",
    )
}

fn run(
    receiver: Receiver<Work>,
    progress: &Progress,
    region: &Path,
    entities: &Path,
    minimum_free_mib: u64,
) {
    for work in receiver {
        match work {
            Work::Write(snapshot) => {
                progress.in_flight.fetch_add(1, Relaxed);
                progress.queued.fetch_sub(1, Relaxed);
                let pos = snapshot.chunk.pos();
                let result = write(snapshot, progress, region, entities, minimum_free_mib);
                if let Err(error) = result {
                    crate::util_runtime::eventlog::log_error(&format!(
                        "Region checkpoint failed for chunk [{}, {}]: {error}",
                        pos.x, pos.z
                    ));
                    progress.failed.fetch_add(1, Relaxed);
                    lock(&progress.error).get_or_insert(error);
                } else {
                    progress.completed.fetch_add(1, Relaxed);
                }
                progress.in_flight.fetch_sub(1, Relaxed);
            }
            Work::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

fn write(
    snapshot: ChunkSnapshot,
    progress: &Progress,
    region: &Path,
    entities: &Path,
    minimum_free_mib: u64,
) -> io::Result<()> {
    if let Some(warning) = check_disk_space(region, minimum_free_mib)? {
        *lock(&progress.warning) = Some(warning);
    }
    if snapshot.chunk.data_version() != DATA_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chunk data version requires conversion",
        ));
    }
    let chunk = snapshot.chunk.pos();
    let timestamp = super::save::timestamp();
    let chunk_bytes = nbt::write_file(&snapshot.chunk.to_nbt()).map_err(io::Error::other)?;
    let entity_bytes = snapshot
        .entities
        .as_deref()
        .map(nbt::write_file)
        .transpose()
        .map_err(io::Error::other)?;
    let record = |bytes| RegionChunk {
        chunk,
        timestamp,
        compression: Compression::Deflate,
        bytes,
    };
    write_record(region, record(&chunk_bytes), progress)?;
    if let Some(bytes) = entity_bytes.as_deref() {
        if let Some(warning) = check_disk_space(entities, minimum_free_mib)? {
            *lock(&progress.warning) = Some(warning);
        }
        write_record(entities, record(bytes), progress)?;
    }
    Ok(())
}

fn write_record(directory: &Path, record: RegionChunk<'_>, progress: &Progress) -> io::Result<()> {
    if record.bytes.len() > 100 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chunk exceeds decoded size limit",
        ));
    }
    let chunk = record.chunk;
    let region = RegionPos::from(chunk);
    storage::replace_inline(directory, record)?;
    let bytes = fs::metadata(directory.join(region.name()))?.len();
    progress.bytes_written.fetch_add(bytes, Relaxed);
    let file = RegionFile::open(directory, region)?;
    if file.entry(chunk)?.is_some_and(|entry| entry.external) {
        let sidecar = format!("c.{}.{}.mcc", chunk.x, chunk.z);
        progress
            .bytes_written
            .fetch_add(fs::metadata(directory.join(sidecar))?.len(), Relaxed);
    }
    Ok(())
}

pub fn check_disk_space(
    directory: &Path,
    minimum_mib: u64,
) -> io::Result<Option<LowDiskSpaceWarning>> {
    if minimum_mib == 0 {
        return Ok(None);
    }
    let available_bytes = available_disk_bytes(directory)?;
    Ok(
        (available_bytes / (1024 * 1024) < minimum_mib).then(|| LowDiskSpaceWarning {
            directory: directory.to_owned(),
            available_bytes,
            minimum_mib,
        }),
    )
}

#[cfg(target_os = "linux")]
fn available_disk_bytes(directory: &Path) -> io::Result<u64> {
    let stats = nix::sys::statvfs::statvfs(directory)?;
    let bytes = u128::from(stats.blocks_available()) * u128::from(stats.fragment_size());
    Ok(bytes.try_into().unwrap_or(u64::MAX))
}

#[cfg(not(target_os = "linux"))]
fn available_disk_bytes(_: &Path) -> io::Result<u64> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "disk space checks are unavailable on this platform",
    ))
}
