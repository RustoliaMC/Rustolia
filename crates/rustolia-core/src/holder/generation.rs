use super::*;
use crate::ticket::{GenerationStatus, generation_status};

/// Ordered stages of the patched ChunkPyramid, including stages that do not
/// occur directly in ChunkLevel's ticket-to-status mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChunkStatus {
    Empty,
    StructureStarts,
    StructureReferences,
    Biomes,
    Terrain,
    Features,
    InitializeLight,
    Light,
    Spawn,
    Full,
}

impl From<GenerationStatus> for ChunkStatus {
    fn from(status: GenerationStatus) -> Self {
        match status {
            GenerationStatus::StructureStarts => Self::StructureStarts,
            GenerationStatus::Biomes => Self::Biomes,
            GenerationStatus::Terrain => Self::Terrain,
            GenerationStatus::InitializeLight => Self::InitializeLight,
            GenerationStatus::Full => Self::Full,
        }
    }
}

impl ChunkStatus {
    pub const ALL: [Self; 10] = [
        Self::Empty,
        Self::StructureStarts,
        Self::StructureReferences,
        Self::Biomes,
        Self::Terrain,
        Self::Features,
        Self::InitializeLight,
        Self::Light,
        Self::Spawn,
        Self::Full,
    ];

    /// Accumulated dependency radius, used by ChunkTaskScheduler.schedule.
    /// A step backed by persisted data follows the separate loading pyramid.
    pub fn radius(self, loading: bool) -> i32 {
        use ChunkStatus::*;
        if loading {
            return 0;
        }
        match self {
            Empty | StructureStarts => 0,
            StructureReferences | Biomes => 8,
            Terrain => 9,
            Features | InitializeLight => 10,
            Light | Spawn | Full => 11,
        }
    }

    pub fn requirement(self, distance: i32, loading: bool) -> Option<Self> {
        use ChunkStatus::*;
        let radius = self.radius(loading);
        if !(0..=radius).contains(&distance) {
            return None;
        }
        if distance == 0 {
            return Some(Self::ALL[(self as usize).saturating_sub(1)]);
        }
        Some(match radius - distance {
            10 => InitializeLight,
            9 => Terrain,
            8 => Biomes,
            _ => StructureStarts,
        })
    }
}

impl ChunkHolder {
    fn next(&self) -> ChunkStatus {
        self.generated.map_or(ChunkStatus::Empty, |stage| {
            ChunkStatus::ALL[stage as usize + 1]
        })
    }
}

/// A task belongs to exactly one holder incarnation. Completion checks the
/// identity as well as the position and stage to reject late callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenerationTask {
    pub chunk: ChunkPos,
    pub status: ChunkStatus,
    pub loading: bool,
    id: u64,
}

impl GenerationTask {
    pub(super) fn uses(self, pos: ChunkPos) -> bool {
        let radius = self.status.radius(self.loading) as u32;
        pos.x.wrapping_sub(self.chunk.x).unsigned_abs() <= radius
            && pos.z.wrapping_sub(self.chunk.z).unsigned_abs() <= radius
    }
}

impl HolderManager {
    /// Request a stage at or below the current ticket ceiling. Repeated
    /// requests coalesce and cannot lower a higher pending target.
    pub fn request(&mut self, chunk: ChunkPos, status: ChunkStatus) -> bool {
        let Some(holder) = self.holders.get_mut(&chunk) else {
            return false;
        };
        if generation_status(holder.level).map(ChunkStatus::from) < Some(status) {
            return false;
        }
        if holder.generated >= Some(status) || holder.requested >= Some(status) {
            return true;
        }
        if holder.requested.is_none() {
            self.work.insert((holder.next(), chunk));
        }
        holder.requested = Some(status);
        true
    }

    pub(super) fn clamp_request(&mut self, chunk: ChunkPos) {
        let holder = self.holders.get_mut(&chunk).unwrap();
        let Some(target) = holder.requested else {
            return;
        };
        let ceiling = generation_status(holder.level).map(ChunkStatus::from);
        if ceiling >= Some(target) {
            return;
        }
        if ceiling > holder.generated {
            // Only the final target changes. The next step is still valid.
            holder.requested = ceiling;
            return;
        }
        holder.requested = None;
        self.work.remove(&(holder.next(), chunk));
        self.active.remove(&chunk);
        for neighbour in std::mem::take(&mut holder.blockers) {
            self.holders
                .get_mut(&neighbour)
                .unwrap()
                .waiters
                .remove(&chunk);
        }
    }

    // Register both ends of each missing dependency. A neighbour completion
    // requeues the center only after the final prerequisite becomes available.
    fn prepare(&mut self, chunk: ChunkPos, status: ChunkStatus) -> Option<GenerationTask> {
        let loading = self.holders[&chunk].persisted >= Some(status);
        let radius = status.radius(loading);
        for (neighbour, dx, dz) in square(chunk, radius) {
            if dx == 0 && dz == 0 {
                continue;
            }
            let required = status.requirement(dx.abs().max(dz.abs()), loading).unwrap();
            if self.holders[&neighbour].generated >= Some(required) {
                continue;
            }
            assert!(
                self.request(neighbour, required),
                "incomplete ticket propagation"
            );
            self.holders
                .get_mut(&neighbour)
                .unwrap()
                .waiters
                .insert(chunk, required);
            self.holders
                .get_mut(&chunk)
                .unwrap()
                .blockers
                .insert(neighbour);
        }
        if !self.holders[&chunk].blockers.is_empty() {
            return None;
        }
        let task = GenerationTask {
            chunk,
            status,
            loading,
            id: task_id(),
        };
        self.active.insert(chunk, task);
        Some(task)
    }

    /// Dispatch at most `limit` tasks. A blocked step can request prerequisites
    /// outside the region, but those tasks can only be claimed by their owner.
    pub fn take_work_where(
        &mut self,
        limit: usize,
        mut owns: impl FnMut(ChunkPos) -> bool,
    ) -> Vec<GenerationTask> {
        let mut tasks = Vec::new();
        while tasks.is_empty() {
            let candidates: Vec<_> = self
                .work
                .iter()
                .copied()
                .filter(|&(_, pos)| owns(pos))
                .take(limit)
                .collect();
            if candidates.is_empty() {
                break;
            }
            for (status, chunk) in candidates {
                self.work.remove(&(status, chunk));
                if let Some(task) = self.prepare(chunk, status) {
                    tasks.push(task);
                }
            }
        }
        tasks
    }

    /// Install terrain which the world has already loaded or generated
    /// through its synchronous storage path. Late scheduler work must not
    /// overwrite the completed holder or keep its waiters blocked.
    pub fn install_full(&mut self, chunk: ChunkPos) -> bool {
        let Some(holder) = self.holders.get_mut(&chunk) else {
            return false;
        };
        if generation_status(holder.level).map(ChunkStatus::from) < Some(ChunkStatus::Full)
            || holder.unloading.is_some()
        {
            return false;
        }
        if holder.generated != Some(ChunkStatus::Full) {
            self.work.remove(&(holder.next(), chunk));
            for neighbour in std::mem::take(&mut holder.blockers) {
                self.holders.get_mut(&neighbour).unwrap().waiters.remove(&chunk);
            }
            let task = GenerationTask { chunk, status: ChunkStatus::Full, loading: false, id: task_id() };
            self.active.insert(chunk, task);
            assert!(self.complete(task));
        }
        self.process_status_where(|position| position == chunk);
        true
    }

    /// Complete one stage, rejecting stale callbacks after cancellation,
    /// demotion or replacement.
    pub fn complete(&mut self, task: GenerationTask) -> bool {
        self.finish(task, None)
    }

    /// Report a stored chunk's highest stage while completing its EMPTY load.
    /// Subsequent steps through this stage use the loading dependency rules.
    pub fn complete_loaded(&mut self, task: GenerationTask, persisted: ChunkStatus) -> bool {
        task.status == ChunkStatus::Empty && self.finish(task, Some(persisted))
    }

    fn finish(&mut self, task: GenerationTask, persisted: Option<ChunkStatus>) -> bool {
        let GenerationTask { chunk, status, .. } = task;
        if self.active.get(&chunk) != Some(&task) {
            return false;
        }
        self.active.remove(&chunk);
        let holder = self.holders.get_mut(&chunk).unwrap();
        if persisted.is_some() {
            holder.persisted = persisted;
        }
        holder.generated = Some(status);
        if holder.requested > Some(status) {
            self.work.insert((holder.next(), chunk));
        } else {
            holder.requested = None;
        }
        let mut wake = Vec::new();
        holder.waiters.retain(|&pos, required| {
            if *required <= status {
                wake.push(pos);
                false
            } else {
                true
            }
        });
        for pos in wake {
            let waiter = self.holders.get_mut(&pos).unwrap();
            waiter.blockers.remove(&chunk);
            if waiter.blockers.is_empty() {
                self.work.insert((waiter.next(), pos));
            }
        }
        if status == ChunkStatus::Full {
            self.full_generation_complete(chunk);
        }
        true
    }

    /// A cancelled worker task may still be wanted. Retry if its generation
    /// request survived, issuing a new identity on the next dispatch.
    pub fn cancel(&mut self, task: GenerationTask) -> bool {
        if self.active.get(&task.chunk) != Some(&task) {
            return false;
        }
        self.active.remove(&task.chunk);
        self.work.insert((task.status, task.chunk));
        true
    }
}

#[test]
fn synchronous_full_install_retires_an_outstanding_generation_task() {
    use crate::ticket::{FULL_CHUNK_LEVEL, TicketManager};

    let mut holders = HolderManager::for_world(&Regionizer::default());
    let mut tickets = TicketManager::default();
    let pos = ChunkPos::new(0, 0);
    tickets.add(pos, 1, FULL_CHUNK_LEVEL, 0);
    holders.apply(&tickets.apply());
    let task = holders.take_work_where(1, |key| key == pos)[0];
    assert!(holders.install_full(pos));
    let holder = holders.get(pos).unwrap();
    assert_eq!(holder.generated(), Some(ChunkStatus::Full));
    assert_eq!(holder.status(), FullChunkStatus::Full);
    assert!(!holders.complete(task));
}
