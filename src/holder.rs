//! In-memory chunk holder lifecycle. Ticket changes are coordinator-owned.
//! Generation completion publishes a stage, while the owning region applies
//! full-status transitions and retires unused holders. No world data is created.

mod generation;
mod readiness;
mod unload;

pub use generation::{ChunkStatus, GenerationTask};
pub use readiness::{StatusChange, status_for_mask};
pub use unload::{UnloadBatch, UnloadTask};

use crate::region::{ChunkPos, Regionizer};
use crate::ticket::{FullChunkStatus, LevelChange, UNLOADED, full_status};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

// A callback can outlive its world. Two managers at the same position and
// stage must never accept one another's task.
fn task_id() -> u64 {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug)]
pub struct ChunkHolder {
    level: u8,
    generated: Option<ChunkStatus>,
    requested: Option<ChunkStatus>,
    persisted: Option<ChunkStatus>,
    // The two ends of each edge are updated together. A task may start only
    // after every neighbour has completed the stage required by its step.
    blockers: HashSet<ChunkPos>,
    waiters: HashMap<ChunkPos, ChunkStatus>,
    status: FullChunkStatus,
    pending: FullChunkStatus,
    tick_activation: u64,
    full_mask: u32,
    unloading: Option<UnloadTask>,
}

impl Default for ChunkHolder {
    fn default() -> Self {
        Self {
            level: UNLOADED,
            generated: None,
            requested: None,
            persisted: None,
            blockers: HashSet::new(),
            waiters: HashMap::new(),
            status: FullChunkStatus::Inaccessible,
            pending: FullChunkStatus::Inaccessible,
            tick_activation: 0,
            full_mask: 0,
            unloading: None,
        }
    }
}

impl ChunkHolder {
    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn status(&self) -> FullChunkStatus {
        self.status
    }

    pub fn pending_status(&self) -> FullChunkStatus {
        self.pending
    }

    /// World order of this generated chunk's first block-ticking promotion.
    /// Demotions keep it until the chunk's tick containers detach.
    pub fn tick_activation(&self) -> u64 {
        self.tick_activation
    }

    pub fn generated(&self) -> Option<ChunkStatus> {
        self.generated
    }

    pub fn requested(&self) -> Option<ChunkStatus> {
        self.requested
    }

    pub fn is_unloading(&self) -> bool {
        self.unloading.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HolderUpdates {
    pub statuses: Vec<StatusChange>,
    pub removed: Vec<ChunkPos>,
}

#[derive(Debug, Default)]
pub struct HolderManager {
    holders: HashMap<ChunkPos, ChunkHolder>,
    work: BTreeSet<(ChunkStatus, ChunkPos)>,
    active: HashMap<ChunkPos, GenerationTask>,
    changed: BTreeSet<ChunkPos>,
    tick_activations: u64,
    unload: unload::UnloadQueue,
    section_shift: u32,
}

impl HolderManager {
    pub fn for_world(regions: &Regionizer) -> Self {
        Self {
            section_shift: regions.section_shift(),
            unload: unload::UnloadQueue::new(regions.section_shift()),
            ..Self::default()
        }
    }

    pub fn get(&self, chunk: ChunkPos) -> Option<&ChunkHolder> {
        self.holders.get(&chunk)
    }

    /// Pass each complete TicketManager batch once, in order. Re-ticketing an
    /// existing unload candidate preserves its holder and region membership.
    /// Only the returned positions need adding to the regionizer.
    pub fn apply(&mut self, changes: &[LevelChange]) -> Vec<ChunkPos> {
        let mut created = Vec::new();
        for &LevelChange {
            chunk,
            old_level,
            new_level,
        } in changes
        {
            let holder = self.holders.entry(chunk).or_insert_with(|| {
                created.push(chunk);
                ChunkHolder::default()
            });
            assert_eq!(
                holder.level, old_level,
                "out-of-order level change at {chunk:?}"
            );
            holder.level = new_level;
            if new_level == UNLOADED && holder.status == FullChunkStatus::Inaccessible {
                self.unload.insert(chunk);
            } else if old_level == UNLOADED {
                self.unload.remove(&chunk);
            }
            // The ticket sets the ceiling. Only crossing into FULL requires
            // automatic generation. Other holders advance on demand.
            if new_level > old_level {
                self.clamp_request(chunk);
            } else if full_status(old_level) == FullChunkStatus::Inaccessible
                && full_status(new_level) != FullChunkStatus::Inaccessible
            {
                self.request(chunk, ChunkStatus::Full);
            }
            if full_status(old_level) != full_status(new_level) {
                self.refresh_status(chunk);
            }
        }
        created
    }

    fn idle(&self) -> bool {
        self.work.is_empty() && self.changed.is_empty() && self.unload.is_empty()
    }

    /// Complete ready lifecycle steps synchronously. An external generator
    /// may instead dispatch tasks with take_work_where and return them later.
    pub fn advance_where(&mut self, mut owns: impl FnMut(ChunkPos) -> bool) -> HolderUpdates {
        if self.idle() {
            return HolderUpdates::default();
        }
        loop {
            let tasks = self.take_work_where(usize::MAX, &mut owns);
            if tasks.is_empty() {
                break;
            }
            for task in tasks {
                assert!(self.complete(task));
            }
        }
        HolderUpdates {
            statuses: self.process_status_where(&mut owns),
            removed: self.unload_tick(owns),
        }
    }

    /// Resolve section ownership at dispatch so merged and split regions see
    /// the right pending work. Idle ticks do not visit sections or holders.
    pub fn advance_sections(&mut self, sections: impl IntoIterator<Item = i64>) -> HolderUpdates {
        if self.idle() {
            return HolderUpdates::default();
        }
        let shift = self.section_shift;
        let keys: HashSet<_> = sections.into_iter().collect();
        self.advance_where(|pos| {
            keys.contains(&ChunkPos::new(pos.x >> shift, pos.z >> shift).packed())
        })
    }
}

fn square(center: ChunkPos, radius: i32) -> impl Iterator<Item = (ChunkPos, i32, i32)> {
    (-radius..=radius).flat_map(move |dz| {
        (-radius..=radius).map(move |dx| {
            (
                ChunkPos::new(center.x.wrapping_add(dx), center.z.wrapping_add(dz)),
                dx,
                dz,
            )
        })
    })
}
