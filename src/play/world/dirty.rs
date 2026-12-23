//! Keep the current publication across unloads until a checkpoint succeeds.
//! Never snapshot a scheduled tick between dequeue and its effects, or part
//! of an owner's multi-chunk edit. Owners never wait for another owner or I/O.
use super::*;
use crate::storage::{PairJournal, RegionPos};
use std::collections::{BTreeMap, HashSet};
use std::thread::{self, ThreadId, current};

mod region;

/// Every writer of a native column (including a synchronous player edit
/// overtaking an autosave) must index its pickup receipts before Anvil can
/// publish the column. The index alone has no effect on recovery.
pub(super) struct Terrain {
    store: Save,
    ground: Arc<OnceLock<ground::Ground>>,
    dirty: Arc<Dirty>,
}

impl std::ops::Deref for Terrain {
    type Target = Save;
    fn deref(&self) -> &Save {
        &self.store
    }
}

impl Terrain {
    pub(super) fn new(
        store: Save,
        ground: Arc<OnceLock<ground::Ground>>,
        dirty: Arc<Dirty>,
    ) -> Self {
        Self {
            store,
            ground,
            dirty,
        }
    }

    fn prepare(&self, chunks: &[&ChunkData]) -> io::Result<()> {
        if let Some(ground) = self.ground.get() {
            ground.index_pickups(&self.store, chunks)?;
        }
        Ok(())
    }

    fn check_transaction_members(&self, chunks: &[&ChunkData]) -> io::Result<()> {
        let pending = self.dirty.pending.lock().unwrap();
        if chunks
            .iter()
            .filter_map(|chunk| pending.groups.get(&chunk.pos()))
            .any(|group| {
                group
                    .iter()
                    .any(|pos| !chunks.iter().any(|chunk| chunk.pos() == *pos))
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "chunk has a pending hopper transfer",
            ));
        }
        Ok(())
    }

    pub(super) fn stage(
        &self,
        chunks: &[&ChunkData],
        menu: &[ChunkPos],
    ) -> io::Result<Option<save::Receipt>> {
        if let Err(error) = self.check_transaction_members(chunks) {
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(None);
            }
            return Err(error);
        }
        self.prepare(chunks)?;
        self.store.stage(chunks, menu)
    }

    pub(super) fn stage_edit(&self, chunks: &[&ChunkData]) -> io::Result<save::Receipt> {
        self.check_transaction_members(chunks)?;
        self.prepare(chunks)?;
        self.store.stage_edit(chunks)
    }

    pub(super) fn write_group(&self, chunks: &[&ChunkData]) -> io::Result<()> {
        self.check_transaction_members(chunks)?;
        self.prepare(chunks)?;
        self.store.write_group(chunks)
    }

    pub(super) fn write(&self, chunk: &ChunkData) -> io::Result<()> {
        self.check_transaction_members(&[chunk])?;
        self.prepare(&[chunk])?;
        self.store.write(chunk)
    }
}

type Snapshots = HashMap<ChunkPos, Arc<ChunkData>>;

const MAX_AUTOSAVE_STRIPE_CHUNKS: usize = 16;
const MAX_AUTOSAVE_PASS_CHUNKS: usize = 64;
const SLOW_CHUNK_SAVE: Duration = Duration::from_millis(1_500);
const MAX_STREAM_LIGHT_PENDING: usize = 512;

struct Capture {
    changed: HashMap<ChunkPos, Published>,
    selected: Option<Arc<HashSet<ChunkPos>>>,
    done: mpsc::Sender<Snapshots>,
}

#[derive(Default)]
struct Pending {
    chunks: HashMap<ChunkPos, Published>,
    groups: HashMap<ChunkPos, Arc<HashSet<ChunkPos>>>,
    // Suppressing a normal unload write must not discard the only
    // inventory credit for a ground debit that is still pending.
    pickups: HashSet<ChunkPos>,
    owners: HashMap<ThreadId, Option<Capture>>,
}

#[derive(Default)]
pub(super) struct Dirty {
    pending: Arc<Mutex<Pending>>,
    // Serialize saves and remember the next stripe for the budgeted pass.
    checkpoint: Mutex<usize>,
    save_started: Mutex<Option<Instant>>,
}

// RegionEvents delivers unloads inside the current publication. Keep the
// decision local to that owner and restore the enclosing world on reentry.
thread_local! {
    static PUBLISHING: std::cell::Cell<Weak<Mutex<Pending>>> = const { std::cell::Cell::new(Weak::new()) };
}

pub(super) fn discard(pos: ChunkPos, unloading: &Published) {
    let owner = PUBLISHING.take();
    let pending = owner.upgrade();
    PUBLISHING.set(owner);
    if let Some(pending) = pending {
        discard_pending(&pending, pos, unloading);
    }
}

fn discard_pending(pending: &Mutex<Pending>, pos: ChunkPos, unloading: &Published) {
    let mut state = pending.lock().unwrap();
    if !state.pickups.contains(&pos)
        && !state.groups.contains_key(&pos)
        && state
            .chunks
            .get(&pos)
            .is_some_and(|chunk| Arc::ptr_eq(chunk, unloading))
    {
        state.chunks.remove(&pos);
        if let Some(Some(capture)) = state.owners.get_mut(&current().id()) {
            capture.changed.remove(&pos);
        }
    }
}

pub(super) struct Publication<'a>(&'a Dirty, ThreadId, Weak<Mutex<Pending>>);

struct ActiveSave<'a>(&'a Dirty);

impl Drop for ActiveSave<'_> {
    fn drop(&mut self) {
        *self.0.save_started.lock().unwrap() = None;
    }
}

impl Drop for Publication<'_> {
    fn drop(&mut self) {
        PUBLISHING.set(std::mem::take(&mut self.2));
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
    pub(super) fn discard(&self, pos: ChunkPos, unloading: &Published) {
        discard_pending(&self.pending, pos, unloading);
    }

    pub(super) fn publication(&self) -> Publication<'_> {
        let id = current().id();
        self.pending.lock().unwrap().owners.insert(id, None);
        Publication(self, id, PUBLISHING.replace(Arc::downgrade(&self.pending)))
    }

    pub(super) fn retain_pickup(&self, pos: ChunkPos) {
        self.pending.lock().unwrap().pickups.insert(pos);
    }

    pub(super) fn mark(&self, pos: ChunkPos, loaded: &Loaded) {
        self.pending.lock().unwrap().mark(pos, &loaded.chunk);
    }

    pub(super) fn publish_hopper(
        &self,
        chunks: &mut Chunks,
        staged: BTreeMap<ChunkPos, ChunkData>,
    ) {
        let mut pending = self.pending.lock().unwrap();
        // Overlapping unsaved transfers share the same inventory snapshot.
        // Merge their membership before exposing any of the replacements.
        if staged.len() > 1 {
            let mut group = HashSet::new();
            for &pos in staged.keys() {
                group.insert(pos);
                if let Some(previous) = pending.groups.get(&pos) {
                    group.extend(previous.iter().copied());
                }
            }
            let group = Arc::new(group);
            for &pos in group.iter() {
                pending.groups.insert(pos, group.clone());
            }
        }
        for (pos, data) in staged {
            let loaded = chunks.get_mut(&pos).unwrap();
            *loaded.chunk.write().unwrap() = Arc::new(data);
            loaded.stands.current = false;
            loaded.furnaces = None;
            pending.mark(pos, &loaded.chunk);
        }
    }

    pub(super) fn stream_light_backpressured(&self) -> bool {
        self.pending_count() >= MAX_STREAM_LIGHT_PENDING
    }

    pub(super) fn try_publish_stream_light(&self, loaded: &Loaded, lit: &Arc<ChunkData>) -> bool {
        let mut state = self.pending.lock().unwrap();
        if state.chunks.len() >= MAX_STREAM_LIGHT_PENDING {
            return false;
        }
        let Ok(mut current) = loaded.chunk.try_write() else {
            return false;
        };
        *current = lit.clone();
        state.mark(lit.pos(), &loaded.chunk);
        true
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

    // Never subdivide an unsaved transfer. Plan independent snapshots by
    // stripe, including any regions touched by neighboring light updates.
    fn checkpoint_batches(&self, mut snapshots: Snapshots) -> Vec<Vec<Arc<ChunkData>>> {
        let mut transfers = Vec::new();
        {
            let pending = self.pending.lock().unwrap();
            for (&pos, group) in &pending.groups {
                if let Some(snapshot) = snapshots.remove(&pos) {
                    let mut batch = vec![snapshot];
                    batch.extend(group.iter().filter_map(|pos| snapshots.remove(pos)));
                    transfers.push(batch);
                }
            }
        }
        let mut transactions = Vec::new();
        let mut stripes: [Vec<_>; 32] = std::array::from_fn(|_| Vec::new());
        for snapshot in snapshots.into_values() {
            stripes[stripe(snapshot.pos())].push(snapshot);
        }
        for mut stripe in stripes.into_iter().filter(|s| !s.is_empty()) {
            // A 3x3 light neighborhood overlaps at most four Anvil regions.
            if stripe.len() <= PairJournal::MAX_REGIONS / 4 {
                transactions.push(stripe);
                continue;
            }
            stripe.sort_unstable_by_key(|chunk| chunk.pos());
            let mut regions = HashSet::new();
            let mut batch = Vec::new();
            for chunk in stripe {
                let footprint = || {
                    Save::write_footprint(&chunk).map(|pos| {
                        let region = RegionPos::from(pos);
                        (region.x, region.z)
                    })
                };
                regions.extend(footprint());
                if regions.len() > PairJournal::MAX_REGIONS {
                    transactions.push(std::mem::take(&mut batch));
                    regions.clear();
                    regions.extend(footprint());
                }
                batch.push(chunk);
            }
            transactions.push(batch);
        }
        // A failure in an indivisible transfer must not strand unrelated writes.
        transactions.extend(transfers);
        transactions
    }

    // Freeze the initial set, then finish only those turns already underway.
    // Late edits in those turns replace their early snapshots, including
    // newly dirty neighbors. Later turns remain dirty for the next save.
    fn capture(&self, selected: Option<Arc<HashSet<ChunkPos>>>) -> io::Result<Snapshots> {
        let (send, recv) = mpsc::channel();
        let mut state = self.pending.lock().unwrap();
        let selected = selected.map(|mut positions| {
            let neighbors: Vec<_> = positions
                .iter()
                .filter_map(|pos| state.groups.get(pos))
                .flat_map(|group| group.iter().copied())
                .collect();
            Arc::make_mut(&mut positions).extend(neighbors);
            positions
        });
        let mut snapshots: Snapshots = match &selected {
            Some(positions) => positions
                .iter()
                .filter_map(|pos| Some((*pos, state.chunks.get(pos)?.read().unwrap().clone())))
                .collect(),
            None => state
                .chunks
                .iter()
                .map(|(&pos, published)| (pos, published.read().unwrap().clone()))
                .collect(),
        };
        for slot in state.owners.values_mut() {
            *slot = Some(Capture {
                changed: HashMap::new(),
                selected: selected.clone(),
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
        // An unload can suppress a snapshot selected before the owner replied.
        let state = self.pending.lock().unwrap();
        snapshots.retain(|pos, _| state.chunks.contains_key(pos));
        Ok(snapshots)
    }
}

impl Pending {
    fn mark(&mut self, pos: ChunkPos, chunk: &Published) {
        self.chunks.insert(pos, chunk.clone());
        if let Some(Some(capture)) = self.owners.get_mut(&current().id())
            && capture
                .selected
                .as_ref()
                .is_none_or(|set| set.contains(&pos))
        {
            capture.changed.insert(pos, chunk.clone());
        }
    }

    fn contains_snapshot(&self, snapshot: &Arc<ChunkData>) -> bool {
        self.chunks.get(&snapshot.pos()).is_some_and(|published| {
            published
                .try_read()
                .is_ok_and(|current| Arc::ptr_eq(snapshot, &current))
        })
    }
}

impl World {
    pub(in crate::play) fn notify_saved(&self) {
        if let Some(notify) = &self.world_save_events {
            notify(self.dimension());
        }
    }

    pub(in crate::play) fn save_chunks(&self) -> io::Result<()> {
        self.save_chunks_with(|_, written| {
            self.write_chunk_checkpoint(written)?;
            self.sign_seams.checkpoint(&self.save)
        })
    }

    pub(super) fn save_chunks_incremental(&self) -> io::Result<()> {
        self.save_chunks_with(|next, written| {
            self.write_chunk_autosave(next, written)?;
            // Keep deferred sign checks on disk until the chunks they
            // may have changed have been saved.
            if !self.dirty.has_pending() {
                self.sign_seams.checkpoint(&self.save)?;
            }
            Ok(())
        })
    }

    fn save_chunks_with(
        &self,
        write: impl FnOnce(&mut usize, &mut usize) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.live.owns_global() || self.dirty.on_owner() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "cannot checkpoint from the tick owner",
            ));
        }
        let mut checkpoint = self.dirty.checkpoint.lock().unwrap();
        let started = Instant::now();
        *self.dirty.save_started.lock().unwrap() = Some(started);
        let saving = ActiveSave(&self.dirty);
        let mut written = 0;
        let result = write(&mut checkpoint, &mut written).and_then(|()| self.treasure.save());
        let elapsed = started.elapsed();
        drop(saving);
        drop(checkpoint);
        if elapsed >= SLOW_CHUNK_SAVE {
            crate::util_runtime::eventlog::log_error(&format!(
                "[WARN] Slow chunk save in {}: {written} chunks in {}ms",
                self.dimension().id(),
                elapsed.as_millis()
            ));
        }
        result
    }

    fn write_chunk_autosave(&self, next: &mut usize, written: &mut usize) -> io::Result<()> {
        let mut batches: [Vec<_>; 32] = std::array::from_fn(|_| Vec::new());
        for &pos in self.dirty.pending.lock().unwrap().chunks.keys() {
            let batch = &mut batches[stripe(pos)];
            if batch.len() < MAX_AUTOSAVE_STRIPE_CHUNKS {
                batch.push(pos);
            }
        }
        let mut remaining = MAX_AUTOSAVE_PASS_CHUNKS;
        for _ in 0..self.files.len() {
            let i = *next;
            *next = (i + 1) % self.files.len();
            let batch = &mut batches[i];
            batch.truncate(remaining);
            if batch.is_empty() {
                continue;
            }
            remaining -= batch.len();
            if *written != 0 {
                thread::sleep(Duration::from_millis(2));
            }
            // Wait for in-flight owner turns before reserving the file.
            // Once reserved, discard anything a newer publication replaced.
            let selected = std::mem::take(batch).into_iter().collect();
            let snapshots = self.dirty.capture(Some(Arc::new(selected)))?;
            if snapshots.len() <= PairJournal::MAX_REGIONS / 4 {
                self.write_current_chunk_batch(snapshots.into_values().collect(), written)?;
            } else {
                // Expanding the selection to unsaved transfers can exceed the budget.
                for batch in self.dirty.checkpoint_batches(snapshots) {
                    self.write_current_chunk_batch(batch, written)?;
                }
            }
            if remaining == 0 {
                break;
            }
        }
        Ok(())
    }

    fn write_chunk_checkpoint(&self, written: &mut usize) -> io::Result<()> {
        if !self.dirty.has_pending() {
            return Ok(());
        }
        // Finish a single world-wide capture before issuing any writes.
        // Recheck each snapshot under its stripe so a player commit that
        // overtook the capture cannot be overwritten by it.
        let snapshots = self.dirty.capture(None)?;
        let mut complete = true;
        for batch in self.dirty.checkpoint_batches(snapshots) {
            complete &= self.write_current_chunk_batch(batch, written)?;
        }
        if !complete {
            // An explicit checkpoint must also drain the work that lost
            // revalidation. Reserve its stripes so writers cannot keep
            // moving those snapshots ahead of the checkpoint.
            self.write_reserved_chunk_checkpoint(written)?;
        }
        Ok(())
    }

    fn write_current_chunk_batch(
        &self,
        mut batch: Vec<Arc<ChunkData>>,
        written: &mut usize,
    ) -> io::Result<bool> {
        if batch.is_empty() {
            return Ok(true);
        }
        let mut stripes: Vec<_> = batch
            .iter()
            .map(|snapshot| stripe(snapshot.pos()))
            .collect();
        stripes.sort_unstable();
        stripes.dedup();
        let _guards: Vec<_> = stripes
            .into_iter()
            .map(|i| self.files[i].lock().unwrap())
            .collect();
        self.write_checked_chunk_batch(&mut batch, written)
    }

    fn write_checked_chunk_batch(
        &self,
        batch: &mut Vec<Arc<ChunkData>>,
        written: &mut usize,
    ) -> io::Result<bool> {
        let captured = batch.len();
        let groups = {
            let pending = self.dirty.pending.lock().unwrap();
            let current: HashSet<_> = batch
                .iter()
                .filter(|snapshot| pending.contains_snapshot(snapshot))
                .map(|snapshot| snapshot.pos())
                .collect();
            batch.retain(|snapshot| {
                let pos = snapshot.pos();
                current.contains(&pos)
                    && pending
                        .groups
                        .get(&pos)
                        .is_none_or(|group| group.is_subset(&current))
            });
            batch
                .iter()
                .filter_map(|snapshot| {
                    let pos = snapshot.pos();
                    Some((pos, pending.groups.get(&pos)?.clone()))
                })
                .collect::<HashMap<_, _>>()
        };
        let complete = captured == batch.len();
        if batch.is_empty() {
            return Ok(complete);
        }
        if batch.len() > PairJournal::MAX_REGIONS && !groups.is_empty() {
            let regions: HashSet<_> = batch
                .iter()
                .map(|chunk| {
                    let region = RegionPos::from(chunk.pos());
                    (region.x, region.z)
                })
                .collect();
            if regions.len() > PairJournal::MAX_REGIONS {
                return Err(invalid("pending transfer exceeds region journal capacity"));
            }
        }
        let refs: Vec<_> = batch.iter().map(Arc::as_ref).collect();
        self.save.prepare(&refs)?;
        self.save.store.write_group(&refs)?;
        *written += batch.len();
        let mut pending = self.dirty.pending.lock().unwrap();
        // A transfer published during I/O can join this group to other
        // chunks. Keep every member dirty until that newer group commits.
        let clean: HashSet<_> = batch
            .iter()
            .filter(|snapshot| {
                let pos = snapshot.pos();
                pending.contains_snapshot(snapshot)
                    && match (groups.get(&pos), pending.groups.get(&pos)) {
                        (Some(saved), Some(current)) => Arc::ptr_eq(saved, current),
                        (None, None) => true,
                        _ => false,
                    }
            })
            .map(|snapshot| snapshot.pos())
            .collect();
        for pos in clean.iter().copied() {
            if groups.get(&pos).is_none_or(|group| group.is_subset(&clean)) {
                pending.chunks.remove(&pos);
                pending.pickups.remove(&pos);
                pending.groups.remove(&pos);
            }
        }
        Ok(complete)
    }

    fn write_reserved_chunk_checkpoint(&self, written: &mut usize) -> io::Result<()> {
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
            let snapshots = self.dirty.capture(None)?;
            let mut expanded = false;
            for &pos in snapshots.keys() {
                let i = stripe(pos);
                expanded |= !stripes[i];
                stripes[i] = true;
            }
            if expanded {
                continue;
            }
            let mut complete = true;
            for mut batch in self.dirty.checkpoint_batches(snapshots) {
                complete &= self.write_checked_chunk_batch(&mut batch, written)?;
            }
            drop(guards);
            if complete {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn mark_flat(world: &World, pos: ChunkPos) {
        let chunk = Arc::new(Snapshot::new(
            Arc::new(crate::storage::flat_chunk(pos)),
            false,
        ));
        world.dirty.pending.lock().unwrap().mark(pos, &chunk);
    }

    #[test]
    fn checkpoint_retries_only_the_unpublished_tail_of_a_dispersed_stripe() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let last = PairJournal::MAX_REGIONS as i32;
        for i in 0..=last {
            mark_flat(&world, ChunkPos::new(1024 * i, 0));
        }
        let tail = ChunkPos::new(1024 * last, 0);
        let blocked = dir.path().join(RegionPos::from(tail).name());
        std::fs::create_dir(&blocked)?;
        assert!(world.save_chunks().is_err());
        assert_eq!(world.dirty.pending_count(), 1);
        assert!(world.dirty.pending(tail).is_some());
        std::fs::remove_dir(blocked)?;
        let mut written = 0;
        world.write_reserved_chunk_checkpoint(&mut written)?;
        assert_eq!(written, 1);
        assert!(!world.dirty.has_pending());
        for pos in [ChunkPos::new(0, 0), tail] {
            assert_eq!(world.save.read_disk_chunk(pos)?.unwrap().pos(), pos);
        }
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn checkpoint_counts_light_neighbors_and_keeps_transfer_members_together() {
        let dirty = Dirty::default();
        let group = Arc::new(HashSet::from([ChunkPos::new(-1, 0), ChunkPos::new(0, 0)]));
        let mut snapshots = Snapshots::new();
        for &pos in group.iter() {
            dirty
                .pending
                .lock()
                .unwrap()
                .groups
                .insert(pos, group.clone());
            snapshots.insert(pos, Arc::new(crate::storage::flat_chunk(pos)));
        }
        for i in 1..=PairJournal::MAX_REGIONS as i32 / 4 + 1 {
            let pos = ChunkPos::new(1024 * i, 0);
            let mut data = crate::storage::flat_chunk(pos);
            data.set_block(pos.x * 16, 70, 0, BlockState::new("minecraft:stone"))
                .unwrap();
            snapshots.insert(pos, Arc::new(data));
        }
        let batches = dirty.checkpoint_batches(snapshots);
        assert_eq!(batches.len(), 3);
        assert_eq!(
            batches[2]
                .iter()
                .map(|data| data.pos())
                .collect::<HashSet<_>>(),
            *group
        );
        assert_eq!(batches[0].len(), PairJournal::MAX_REGIONS / 4);
        assert_eq!(batches[1].len(), 1);
    }

    #[test]
    fn unload_veto_discards_only_the_pending_residency() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (tx, rx) = mpsc::channel();
        let access = Arc::new(std::sync::OnceLock::<WorldAccess>::new());
        let lookup = access.clone();
        let settings = PlaySettings {
            chunk_lifecycle_events: Some(Arc::new(move |event| {
                if event.chunk == CENTER && !event.loaded {
                    event.suppress_save();
                    let access = lookup.get().unwrap();
                    let _ = tx.send((
                        access.scheduler().owns(CENTER),
                        access.owned_chunk(CENTER).is_some(),
                    ));
                }
            })),
            ..Default::default()
        };
        let (world, executor) = World::configured(dir.path(), &settings)?;
        access.get_or_init(|| world.access());
        let (view, _) = world.watch(CENTER)?;
        let other = ChunkPos::new(CENTER.x + i32::from(VIEW_RADIUS) + 1, CENTER.z);
        let (outer, _) = world.watch(other)?;
        let dirty = world.dirty.clone();
        world.call(CENTER, move |chunks| dirty.mark(CENTER, &chunks[&CENTER]))?;
        mark_flat(&world, other);
        drop(view);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            (true, true)
        );
        world.call(other, |_| ())?;
        assert!(rx.try_recv().is_err());
        assert!(world.dirty.pending(CENTER).is_none());
        assert!(world.dirty.pending(other).is_some());
        mark_flat(&world, CENTER);
        assert!(world.dirty.pending(CENTER).is_some());
        drop(outer);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn background_autosave_releases_each_stripe_before_waiting_for_the_next() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let world = Arc::new(world);
        world.weak.set(Arc::downgrade(&world)).unwrap();
        let first = ChunkPos::new(0, 0);
        let blocked = ChunkPos::new(0, 32);
        mark_flat(&world, first);
        mark_flat(&world, blocked);

        let blocked_guard = world.files[stripe(blocked)].lock().unwrap();
        world.trigger_background_autosave();
        let deadline = Instant::now() + Duration::from_secs(10);
        while world.dirty.pending(first).is_some() {
            assert!(Instant::now() < deadline, "first stripe did not save");
            thread::sleep(Duration::from_millis(2));
        }
        assert!(world.dirty.pending(blocked).is_some());
        // A live read on the first stripe can proceed while the second
        // stripe is still owned by another writer.
        let first_guard = loop {
            if let Ok(guard) = world.files[stripe(first)].try_read() {
                break guard;
            }
            assert!(Instant::now() < deadline, "first stripe was still reserved");
            thread::sleep(Duration::from_millis(2));
        };
        drop(blocked_guard);
        while world.autosave_running.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "second stripe did not save");
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(world.dirty.pending_count(), 0);
        assert!(
            world
                .save
                .read_columns([first, blocked].into_iter(), None)?
                .1
                .is_empty()
        );
        drop(first_guard);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn background_autosave_leaves_over_budget_chunks_for_the_next_pass() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let positions = (0..=MAX_AUTOSAVE_STRIPE_CHUNKS as i32)
            .map(|i| ChunkPos::new(i % 32, i / 32))
            .collect::<Vec<_>>();
        for &pos in &positions {
            mark_flat(&world, pos);
        }
        world.save_chunks_incremental()?;
        assert_eq!(world.dirty.pending_count(), 1);
        world.save_chunks()?;
        assert_eq!(world.dirty.pending_count(), 0);
        assert!(
            world
                .save
                .read_columns(positions.into_iter(), None)?
                .1
                .is_empty()
        );
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn background_autosave_caps_the_total_across_stripes() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        for i in 0..=MAX_AUTOSAVE_PASS_CHUNKS as i32 {
            mark_flat(&world, ChunkPos::new(i / 8 * 32, i % 8));
        }
        world.save_chunks_incremental()?;
        assert_eq!(world.dirty.pending_count(), 1);
        world.save_chunks_incremental()?;
        assert!(!world.dirty.has_pending());
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn removed_light_source_invalidates_saved_neighbor_across_restart() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let source_pos = ChunkPos::new(31, 0);
        let neighbor_pos = ChunkPos::new(32, 0);
        let source_block = [511, 70, 0];
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let mut source = crate::storage::flat_chunk(source_pos);
        source
            .set_block(511, 70, 0, BlockState::new("minecraft:torch"))
            .unwrap();
        source.mark_lit();
        let source = ChunkData::from_nbt(source.into_nbt()).unwrap();
        let mut neighbor = crate::storage::flat_chunk(neighbor_pos);
        neighbor
            .set_section_light(4, Some(vec![0xee; 2048]), Some(vec![0x99; 2048]))
            .unwrap();
        neighbor.mark_lit();
        world.save.write_group(&[&source, &neighbor])?;
        let (view, _) = world.watch(source_pos)?;
        assert!(world.set_block(&view, source_block, BlockState::new("minecraft:air"))?);

        // An older publication may still carry light while saving its own
        // terrain. Make sure it cannot restore the invalidated arrays.
        world.save.write(&neighbor)?;
        world.save_chunks()?;
        drop(view);
        executor.shutdown().unwrap();
        drop(world);

        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let (view, chunks) = world.watch(source_pos)?;
        assert_eq!(
            view.block(source_block),
            Some(BlockState::new("minecraft:air"))
        );
        let neighbor = chunks
            .iter()
            .find(|chunk| chunk.pos() == neighbor_pos)
            .unwrap();
        assert!(!neighbor.is_lit());
        assert!(neighbor.section(4).unwrap().block_light_bytes().is_none());
        assert!(neighbor.section(4).unwrap().sky_light_bytes().is_none());
        assert!(
            !world
                .reusable_view_lights(&chunks, &chunks)
                .contains_key(&neighbor_pos)
        );
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn reusable_view_lights_accept_clean_boundaries_but_reject_pending_neighbors() -> io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let center = ChunkPos::new(10, 10);
        let stored = grid(center)
            .map(|pos| {
                let mut chunk = crate::storage::flat_chunk(pos);
                chunk.mark_lit();
                chunk
            })
            .collect::<Vec<_>>();
        world.save.write_group(&stored.iter().collect::<Vec<_>>())?;
        let (view, chunks) = world.watch(center)?;
        assert_eq!(world.reusable_view_lights(&chunks, &chunks).len(), 25);
        assert!(world.reusable_view_lights(&chunks, &[]).is_empty());
        let edge = ChunkPos::new(12, 10);
        mark_flat(&world, ChunkPos::new(13, 10));
        let reusable = world.reusable_view_lights(&chunks, &chunks);
        assert_eq!(reusable.len(), 22);
        assert!(!reusable.contains_key(&edge));
        assert!(reusable.contains_key(&center));
        world.edit(
            &view,
            [160, 70, 160],
            Some(BlockState::new("minecraft:stone")),
        )?;
        let reusable = world.reusable_view_lights(&chunks, &chunks);
        assert!(!reusable.contains_key(&center));
        assert!(reusable.contains_key(&ChunkPos::new(8, 8)));
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn stream_light_stays_reusable_when_the_dirty_budget_is_full() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let center = ChunkPos::new(0, 0);
        let dim = world.dimension();
        let original = grid(center)
            .map(|pos| {
                ChunkData::new_flat(
                    pos,
                    dim.min_section(),
                    dim.sections(),
                    &[],
                    "minecraft:plains",
                )
                .map_err(io::Error::other)
            })
            .collect::<io::Result<Vec<_>>>()?;
        world
            .save
            .write_group(&original.iter().collect::<Vec<_>>())?;
        let (view, _) = world.watch(center)?;
        let mut chunks = grid(center)
            .map(|pos| world.resident_column(pos).unwrap())
            .collect::<Vec<_>>();
        let registry = crate::registry::terrain_registry(&[]);
        let lights = crate::lighting::compute(
            chunks.iter().map(Arc::as_ref),
            &registry,
            dim.sections(),
            dim.skylight(),
        )?;
        {
            let holder = world.index.lock().unwrap()[&center].upgrade().unwrap();
            let mut pending = world.dirty.pending.lock().unwrap();
            for x in 100..100 + MAX_STREAM_LIGHT_PENDING as i32 {
                pending.chunks.insert(ChunkPos::new(x, 0), holder.clone());
            }
        }
        world.persist_stream_light(center, &mut chunks, lights.iter())?;
        assert!(world.dirty.pending(center).is_none());
        let column = world.resident_column(center).unwrap();
        assert!(!column.is_lit());
        world.publish_light(chunks.iter(), &lights);
        assert!(
            world
                .reusable_view_lights(&[column], &chunks)
                .contains_key(&center)
        );
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn checkpoint_batch_cannot_overwrite_a_newer_player_commit() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let pos = ChunkPos::new(0, 0);
        let (view, _) = world.watch(pos)?;
        let dirty = world.dirty.clone();
        world.call(pos, move |chunks| dirty.mark(pos, &chunks[&pos]))?;
        let snapshots = world.dirty.capture(None)?;
        let gold = BlockState::new("minecraft:gold_block");
        assert!(world.set_block(&view, [0, 100, 0], gold.clone())?);
        let mut written = 0;
        assert!(
            !world.write_current_chunk_batch(snapshots.into_values().collect(), &mut written,)?
        );
        assert_eq!(written, 0);
        let (saved, missing) = world.save.read_columns(std::iter::once(pos), None)?;
        assert!(missing.is_empty());
        assert_eq!(saved[0].data.block(0, 100, 0), Some(&gold));
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }
}
