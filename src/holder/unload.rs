use super::*;

/// ChunkUnloadQueue drains the oldest section first, then uses FIFO order
/// within each section. Reviving a holder must also be able to unlink it.
#[derive(Debug, Default)]
pub(super) struct UnloadQueue {
    shift: u32,
    next: u64,
    sections: HashMap<i64, (u64, usize)>,
    order: HashMap<ChunkPos, u64>,
    entries: BTreeSet<(u64, u64, ChunkPos)>,
}

impl UnloadQueue {
    pub(super) fn new(shift: u32) -> Self {
        Self {
            shift,
            ..Self::default()
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn section(&self, pos: ChunkPos) -> i64 {
        ChunkPos::new(pos.x >> self.shift, pos.z >> self.shift).packed()
    }

    pub(super) fn insert(&mut self, pos: ChunkPos) {
        if self.order.contains_key(&pos) {
            return;
        }
        let key = self.section(pos);
        let (section_order, count) = self.sections.entry(key).or_insert((self.next, 0));
        *count += 1;
        self.order.insert(pos, self.next);
        self.entries.insert((*section_order, self.next, pos));
        self.next += 1;
    }

    pub(super) fn remove(&mut self, pos: &ChunkPos) {
        let Some(order) = self.order.remove(pos) else {
            return;
        };
        let key = self.section(*pos);
        let (section_order, count) = self.sections.get_mut(&key).unwrap();
        self.entries.remove(&(*section_order, order, *pos));
        *count -= 1;
        if *count == 0 {
            self.sections.remove(&key);
        }
    }
}

/// State detached under the coordinator lock. An external persistence layer
/// can use this token outside the lock before calling finish_unload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnloadTask {
    pub chunk: ChunkPos,
    pub generated: ChunkStatus,
    id: u64,
}

#[derive(Debug, Default)]
pub struct UnloadBatch {
    /// Empty holders removed immediately during stage one.
    pub removed: Vec<ChunkPos>,
    /// Generated holders detached for the second (save/unload) stage.
    pub detached: Vec<UnloadTask>,
}

impl HolderManager {
    fn safe_to_unload(&self, pos: ChunkPos) -> bool {
        self.holders.get(&pos).is_some_and(|holder| {
            holder.level == UNLOADED
                && holder.status == FullChunkStatus::Inaccessible
                && holder.requested.is_none()
                && holder.waiters.is_empty()
                && holder.unloading.is_none()
                && (self.active.is_empty() || !self.active.values().any(|task| task.uses(pos)))
        })
    }

    /// Fast path for releasing a radius-zero explicit load or task hold.
    pub fn unload_empty(&mut self, chunk: ChunkPos) -> bool {
        if !self.safe_to_unload(chunk) || self.holders[&chunk].generated.is_some() {
            return false;
        }
        self.unload.remove(&chunk);
        self.holders.remove(&chunk);
        true
    }

    /// Select up to `limit` safe candidates owned by this region. Detaching
    /// generated state allows another ticket to arrive while a save is running.
    pub fn begin_unload_where(
        &mut self,
        limit: usize,
        mut owns: impl FnMut(ChunkPos) -> bool,
    ) -> UnloadBatch {
        let candidates = self.candidates(limit, &mut owns);
        self.detach(candidates)
    }

    fn candidates(&self, limit: usize, mut owns: impl FnMut(ChunkPos) -> bool) -> Vec<ChunkPos> {
        self.unload
            .entries
            .iter()
            .map(|&(_, _, pos)| pos)
            .filter(|&pos| owns(pos) && self.safe_to_unload(pos))
            .take(limit)
            .collect()
    }

    fn detach(&mut self, candidates: Vec<ChunkPos>) -> UnloadBatch {
        let mut batch = UnloadBatch::default();
        for chunk in candidates {
            self.unload.remove(&chunk);
            let Some(generated) = self.holders[&chunk].generated else {
                self.holders.remove(&chunk);
                batch.removed.push(chunk);
                continue;
            };
            let task = UnloadTask {
                chunk,
                generated,
                id: task_id(),
            };
            let holder = self.holders.get_mut(&chunk).unwrap();
            holder.generated = None;
            // The old tick containers leave with their generated chunk,
            // even if a ticket revives the holder before stage three.
            holder.tick_activation = 0;
            holder.persisted = None;
            holder.unloading = Some(task);
            batch.detached.push(task);
        }
        batch
    }

    /// Stage three rechecks ticket and generation state. Return true only
    /// when this exact holder was removed and its region membership may end.
    pub fn finish_unload(&mut self, task: UnloadTask) -> bool {
        let Some(holder) = self.holders.get_mut(&task.chunk) else {
            return false;
        };
        if holder.unloading != Some(task) {
            return false;
        }
        holder.unloading = None;
        if holder.level == UNLOADED {
            if holder.generated.is_none() && self.safe_to_unload(task.chunk) {
                self.unload.remove(&task.chunk);
                self.holders.remove(&task.chunk);
                return true;
            }
            self.unload.insert(task.chunk);
        }
        false
    }

    /// In-memory stage two has no world payload to save.
    pub fn unload_where(
        &mut self,
        limit: usize,
        owns: impl FnMut(ChunkPos) -> bool,
    ) -> Vec<ChunkPos> {
        let batch = self.begin_unload_where(limit, owns);
        self.finish_batch(batch)
    }

    pub(super) fn unload_tick(&mut self, owns: impl FnMut(ChunkPos) -> bool) -> Vec<ChunkPos> {
        let mut candidates = self.candidates(usize::MAX, owns);
        // WorldConfiguration.Chunks defaults used by processUnloads().
        let limit = 50.max((candidates.len() as f64 * 0.05).round() as usize);
        candidates.truncate(limit);
        let batch = self.detach(candidates);
        self.finish_batch(batch)
    }

    fn finish_batch(&mut self, batch: UnloadBatch) -> Vec<ChunkPos> {
        let UnloadBatch {
            mut removed,
            detached,
        } = batch;
        for task in detached {
            if self.finish_unload(task) {
                removed.push(task.chunk);
            }
        }
        removed
    }
}
