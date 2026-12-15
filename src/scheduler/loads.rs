//! ChunkTaskScheduler completion requests. A request holds its delivery
//! section across split and merge. Optional load tickets survive the callback.
use super::*;
use crate::holder::ChunkStatus;
use crate::queue::{Priority, QueueKind};
use crate::ticket::{
    BLOCK_TICKING_LEVEL, ENTITY_TICKING_LEVEL, FullChunkStatus, MAX_TICKET_LEVEL, generation_status,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// A generation stage or a full chunk with its required neighbours active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkTarget {
    Generation(ChunkStatus),
    BlockTicking,
    EntityTicking,
}

impl ChunkTarget {
    /// Inverse of ChunkLevel.generationStatus, including the intermediate
    /// stages that share a level with another generation step.
    pub fn level(self) -> u8 {
        match self {
            Self::EntityTicking => ENTITY_TICKING_LEVEL,
            Self::BlockTicking => BLOCK_TICKING_LEVEL,
            Self::Generation(stage) => (0..=MAX_TICKET_LEVEL)
                .rev()
                .find(|&level| generation_status(level).map(ChunkStatus::from) >= Some(stage))
                .unwrap(),
        }
    }

    fn reached(self, state: ChunkState) -> bool {
        use FullChunkStatus::*;
        match self {
            Self::EntityTicking => state.status == EntityTicking,
            Self::BlockTicking => matches!(state.status, BlockTicking | EntityTicking),
            Self::Generation(ChunkStatus::Full) => state.status != Inaccessible,
            Self::Generation(stage) => state.generated >= Some(stage),
        }
    }
}

pub(super) struct LoadTicket {
    pub chunk: ChunkPos,
    pub id: u64,
    pub level: u8,
}

struct Request {
    chunk: ChunkPos,
    target: ChunkTarget,
    priority: Priority,
    ticket: Option<LoadTicket>,
    callback: Box<dyn FnOnce(Option<ChunkState>) + Send>,
}

#[derive(Default)]
pub(super) struct Loads {
    next: u64,
    sections: HashMap<i64, Vec<Request>>,
}

impl Scheduler {
    /// Enqueue one owner-side completion. A missing or demoted holder
    /// returns None. Shutdown drops callbacks that have not been claimed.
    pub fn schedule_chunk(
        &mut self,
        chunk: ChunkPos,
        target: ChunkTarget,
        add_ticket: bool,
        priority: Priority,
        callback: impl FnOnce(Option<ChunkState>) + Send + 'static,
    ) {
        self.drain_work_releases();
        let level = target.level();
        let ticket = add_ticket.then(|| {
            // Each consumer owns a distinct source in the upper half of u64.
            let id = (1 << 63) | self.loads.next;
            self.loads.next += 1;
            self.tickets.add(chunk, id, level, 0);
            self.propagate();
            LoadTicket { chunk, id, level }
        });
        let request = Request {
            chunk,
            target,
            priority,
            ticket,
            callback: Box::new(callback),
        };
        // A delivery hold cannot by itself make a missing chunk eligible.
        let eligible = self.ticket_level(chunk) <= level;
        self.reserve_work(chunk);
        if !eligible {
            self.deliver(request, None);
            return;
        }
        if let ChunkTarget::Generation(stage) = target {
            assert!(self.holders.request(chunk, stage));
        }
        if let Some(state) = self
            .chunk_state(chunk)
            .filter(|&state| target.reached(state))
        {
            self.deliver(request, Some(state));
        } else {
            let section = self.regions.section_key(chunk);
            self.loads
                .sections
                .entry(section)
                .or_default()
                .push(request);
        }
    }

    fn deliver(&mut self, request: Request, state: Option<ChunkState>) {
        self.submit_work(
            request.chunk,
            QueueKind::Chunk,
            request.priority,
            move |_| {
                let _ = catch_unwind(AssertUnwindSafe(|| (request.callback)(state)));
            },
            request.ticket,
        );
    }

    pub(super) fn dispatch_loads(&mut self, id: RegionId) {
        if self.loads.sections.is_empty() {
            return;
        }
        let keys: Vec<_> = self
            .regions
            .section_keys(id)
            .filter(|key| self.loads.sections.contains_key(key))
            .collect();
        for key in keys {
            for request in self.loads.sections.remove(&key).unwrap() {
                let state = self.chunk_state(request.chunk);
                if state.is_none_or(|s| s.level > request.target.level()) {
                    self.deliver(request, None);
                } else if state.is_some_and(|s| request.target.reached(s)) {
                    self.deliver(request, state);
                } else {
                    self.loads.sections.entry(key).or_default().push(request);
                }
            }
        }
    }
}
