//! Translate changes in propagated levels to regionizer membership. Explicit
//! loads and task holds are independent sources with radius zero.
use super::*;
use crate::holder::{ChunkHolder, ChunkStatus};
use crate::ticket::{FullChunkStatus, MAX_TICKET_LEVEL};

// User IDs occupy the low 32 bits. Reserve a separate namespace for holds.
const EXPLICIT: u64 = 1 << 32;
pub(super) const TASK_HOLD: u64 = EXPLICIT + 1;
pub(super) const QUEUE_HOLD: u64 = EXPLICIT + 2;
pub(super) const ENTITY_HOLD: u64 = EXPLICIT + 3;

/// Instantaneous in-memory lifecycle state. `generated` tracks the completed
/// stage in the model. It does not imply that block data has been loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkState {
    pub level: u8,
    pub status: FullChunkStatus,
    pub pending: FullChunkStatus,
    /// First Full to BlockTicking promotion of this generated chunk, zero if none.
    pub tick_activation: u64,
    pub requested: Option<ChunkStatus>,
    pub generated: Option<ChunkStatus>,
    pub unloading: bool,
}

impl From<&ChunkHolder> for ChunkState {
    fn from(holder: &ChunkHolder) -> Self {
        Self {
            level: holder.level(),
            status: holder.status(),
            pending: holder.pending_status(),
            tick_activation: holder.tick_activation(),
            generated: holder.generated(),
            requested: holder.requested(),
            unloading: holder.is_unloading(),
        }
    }
}

impl Scheduler {
    pub fn chunk_state(&self, chunk: ChunkPos) -> Option<ChunkState> {
        self.holders.get(chunk).map(ChunkState::from)
    }

    pub fn ticket_level(&self, chunk: ChunkPos) -> u8 {
        self.tickets.level(chunk)
    }

    /// Returns false for a duplicate (refreshes its timeout) or invalid level.
    /// A zero timeout keeps the source until explicit removal.
    pub fn add_ticket(&mut self, chunk: ChunkPos, id: u32, level: u8, timeout: u64) -> bool {
        let added = self.tickets.add(chunk, id.into(), level, timeout);
        self.propagate();
        added
    }

    /// Removing the strongest ticket leaves a one-owner-tick grace period.
    pub fn remove_ticket(&mut self, chunk: ChunkPos, id: u32, level: u8) -> bool {
        self.tickets.remove(chunk, id.into(), level)
    }

    pub fn load(&mut self, chunk: ChunkPos) -> Result<RegionId, RegionError> {
        if !self.tickets.add(chunk, EXPLICIT, MAX_TICKET_LEVEL, 0) {
            return Err(RegionError::DuplicateChunk(chunk));
        }
        self.propagate();
        Ok(self.regions.owner(chunk).unwrap())
    }

    pub fn unload(&mut self, chunk: ChunkPos) -> Result<(), RegionError> {
        if !self
            .tickets
            .remove_immediate(chunk, EXPLICIT, MAX_TICKET_LEVEL)
        {
            return Err(RegionError::MissingChunk(chunk));
        }
        self.propagate();
        // Synthetic explicit loads have no generation work of their own.
        // A holder with dependencies, data or queued work must instead
        // finish unloading on its owner.
        if self.holders.unload_empty(chunk) {
            self.regions.remove_chunk(chunk)?;
        }
        Ok(())
    }

    pub(super) fn propagate(&mut self) {
        let levels = self.tickets.apply();
        for chunk in self.holders.apply(&levels) {
            let events = self.regions.add_chunk(chunk).expect("new holder");
            self.apply(events);
        }
    }

    pub(super) fn hold(&mut self, origin: ChunkPos, kind: u64) {
        let count = self.holds.entry((origin, kind)).or_default();
        *count += 1;
        if *count == 1 {
            self.tickets.add(origin, kind, MAX_TICKET_LEVEL, 0);
            self.propagate();
        }
    }

    pub(super) fn unhold(&mut self, origin: ChunkPos, kind: u64) {
        let count = self.holds.get_mut(&(origin, kind)).unwrap();
        *count -= 1;
        if *count == 0 {
            self.holds.remove(&(origin, kind));
            self.tickets.remove(origin, kind, MAX_TICKET_LEVEL);
        }
    }

    pub(super) fn release_holds(&mut self, id: RegionId, released: Vec<ChunkPos>, advance: bool) {
        self.pending_tasks -= released.len();
        for origin in released {
            self.unhold(origin, TASK_HOLD);
        }
        // ServerChunkCache.tick skips purging when game elements are paused
        // with the default unload-frozen-chunks=false.
        if advance {
            self.tickets.tick_sections(self.regions.section_keys(id));
        }
        self.propagate();
        let updates = self.holders.advance_sections(self.regions.section_keys(id));
        self.dispatch_loads(id);
        for chunk in updates.removed {
            self.regions.remove_chunk(chunk).expect("retired holder");
        }
    }
}
