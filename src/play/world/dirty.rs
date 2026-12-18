//! Keep the current publication across unloads until a checkpoint succeeds.
//! Never snapshot a scheduled tick between dequeue and its effects, or part
//! of an owner's multi-chunk edit. Owners never wait for another owner or I/O.
use super::*;
use std::thread::{ThreadId, current};

mod region;

type Snapshots = HashMap<ChunkPos, Arc<ChunkData>>;

struct Capture {
    changed: HashMap<ChunkPos, Published>,
    done: mpsc::Sender<Snapshots>,
}

#[derive(Default)]
struct Pending {
    chunks: HashMap<ChunkPos, Published>,
    owners: HashMap<ThreadId, Option<Capture>>,
}

#[derive(Default)]
pub(super) struct Dirty {
    pending: Mutex<Pending>,
    checkpoint: Mutex<()>,
    save_started: Mutex<Option<Instant>>,
}

pub(super) struct Publication<'a>(&'a Dirty, ThreadId);

struct ActiveSave<'a>(&'a Dirty);

impl Drop for ActiveSave<'_> {
    fn drop(&mut self) {
        *self.0.save_started.lock().unwrap() = None;
    }
}

impl Drop for Publication<'_> {
    fn drop(&mut self) {
        let capture = self.0.pending.lock().unwrap().owners.remove(&self.1);
        if let Some(Some(capture)) = capture
            && !std::thread::panicking()
        {
            // This owner still has exclusive access to its region. Other
            // regions and unloads do not need to wait for these clones.
            let snapshots = capture
                .changed
                .into_iter()
                .map(|(pos, published)| (pos, published.read().unwrap().clone()))
                .collect();
            let _ = capture.done.send(snapshots);
        }
    }
}

impl Dirty {
    pub(super) fn publication(&self) -> Publication<'_> {
        let id = current().id();
        self.pending.lock().unwrap().owners.insert(id, None);
        Publication(self, id)
    }

    pub(super) fn mark(&self, pos: ChunkPos, loaded: &Loaded) {
        let mut state = self.pending.lock().unwrap();
        state.chunks.insert(pos, loaded.chunk.clone());
        if let Some(Some(capture)) = state.owners.get_mut(&current().id()) {
            capture.changed.insert(pos, loaded.chunk.clone());
        }
    }

    pub(super) fn pending(&self, pos: ChunkPos) -> Option<Published> {
        self.pending.lock().unwrap().chunks.get(&pos).cloned()
    }

    pub(super) fn pending_count(&self) -> usize {
        self.pending.lock().unwrap().chunks.len()
    }

    pub(super) fn has_pending(&self) -> bool {
        self.pending_count() != 0
    }

    pub(super) fn active_save_ms(&self) -> Option<u64> {
        self.save_started
            .lock()
            .unwrap()
            .map(|started| started.elapsed().as_millis() as u64)
    }

    #[cfg(test)]
    pub(super) fn capturing_owner(&self) -> bool {
        self.pending
            .lock()
            .unwrap()
            .owners
            .get(&current().id())
            .is_some_and(Option::is_some)
    }

    fn on_owner(&self) -> bool {
        self.pending
            .lock()
            .unwrap()
            .owners
            .contains_key(&current().id())
    }

    // Freeze the initial set, then finish only those turns already underway.
    // Late edits in those turns replace their early snapshots, including
    // newly dirty neighbors. Later turns remain dirty for the next save.
    fn capture(&self) -> io::Result<Snapshots> {
        let (send, recv) = mpsc::channel();
        let mut state = self.pending.lock().unwrap();
        let mut snapshots: Snapshots = state
            .chunks
            .iter()
            .map(|(&pos, published)| (pos, published.read().unwrap().clone()))
            .collect();
        for slot in state.owners.values_mut() {
            *slot = Some(Capture {
                changed: HashMap::new(),
                done: send.clone(),
            });
        }
        let count = state.owners.len();
        drop(state);
        drop(send);
        let deadline = Instant::now() + Duration::from_secs(10);
        for _ in 0..count {
            let updates = recv
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|error| match error {
                    mpsc::RecvTimeoutError::Timeout => {
                        io::Error::new(io::ErrorKind::TimedOut, "chunk publication did not finish")
                    }
                    mpsc::RecvTimeoutError::Disconnected => {
                        io::Error::other("chunk owner stopped during publication")
                    }
                })?;
            snapshots.extend(updates);
        }
        Ok(snapshots)
    }
}

impl World {
    pub(in crate::play) fn save_chunks(&self) -> io::Result<()> {
        if self.live.owns_global() || self.dirty.on_owner() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "cannot checkpoint from the tick owner",
            ));
        }
        let checkpoint = self.dirty.checkpoint.lock().unwrap();
        let started = Instant::now();
        *self.dirty.save_started.lock().unwrap() = Some(started);
        let saving = ActiveSave(&self.dirty);
        let mut written = 0;
        let result = self.write_chunk_checkpoint(&mut written);
        let elapsed = started.elapsed();
        drop(saving);
        drop(checkpoint);
        if elapsed >= Duration::from_millis(500) {
            crate::util_runtime::eventlog::log_error(&format!(
                "[WARN] Slow chunk save in {}: {written} chunks in {}ms",
                self.dimension().id(),
                elapsed.as_millis()
            ));
        }
        result
    }

    fn write_chunk_checkpoint(&self, written: &mut usize) -> io::Result<()> {
        // Keep player commits from overtaking an older checkpoint. Reserve
        // only dirty stripes, in the same order as player transactions. If
        // an in-flight owner also dirties a neighbor, release and recapture
        // with the expanded set. There are at most 32 stripes in the world.
        let mut stripes = [false; 32];
        for &pos in self.dirty.pending.lock().unwrap().chunks.keys() {
            stripes[stripe(pos)] = true;
        }
        while stripes.contains(&true) {
            let guards = self
                .files
                .iter()
                .enumerate()
                .filter(|(i, _)| stripes[*i])
                .map(|(i, file)| (i, file.lock().unwrap()))
                .collect::<Vec<_>>();
            let snapshots = self.dirty.capture()?;
            let mut expanded = false;
            for &pos in snapshots.keys() {
                let i = stripe(pos);
                expanded |= !stripes[i];
                stripes[i] = true;
            }
            if expanded {
                continue;
            }
            let mut snapshots = snapshots.into_values().collect::<Vec<_>>();
            snapshots.sort_unstable_by_key(|s| stripe(s.pos()));
            let mut iter = snapshots.into_iter().peekable();
            for (i, guard) in guards {
                let mut batch = Vec::new();
                while let Some(snapshot) = iter.next_if(|s| stripe(s.pos()) == i) {
                    batch.push(snapshot);
                }
                if !batch.is_empty() {
                    let refs: Vec<&ChunkData> = batch.iter().map(Arc::as_ref).collect();
                    self.save.write_group(&refs)?;
                    *written += batch.len();
                    let mut pending = self.dirty.pending.lock().unwrap();
                    for snapshot in batch {
                        let pos = snapshot.pos();
                        if pending.chunks.get(&pos).is_some_and(|p| {
                            p.try_read()
                                .is_ok_and(|current| Arc::ptr_eq(&snapshot, &current))
                        }) {
                            pending.chunks.remove(&pos);
                        }
                    }
                }
                drop(guard);
            }
            break;
        }
        self.sign_seams.checkpoint(&self.save)?;
        self.treasure.save()
    }
}
