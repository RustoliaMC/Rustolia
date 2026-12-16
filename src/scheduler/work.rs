//! RegionizedTaskQueue holds are separate from delayed location task holds.
//! Posting and claiming require the topology lock, running a task never does.
use super::loads::LoadTicket;
use super::*;
use crate::queue::{Priority, QueueKind, QueueTask};
use std::collections::{BTreeSet, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};

pub(super) type WorldTask = Box<dyn FnOnce() + Send + 'static>;

pub(super) struct Work {
    /// FIFO of owners with intermediate work. One turn per owner before
    /// returning to the back, to avoid monopolizing the pool between ticks.
    ready: BTreeSet<(u64, RegionId)>,
    next: u64,
    pub(super) world: VecDeque<WorldTask>,
    completed: Receiver<(ChunkPos, Option<LoadTicket>)>,
    pub(super) release: Sender<(ChunkPos, Option<LoadTicket>)>,
    pub(super) pending: usize,
}

impl Default for Work {
    fn default() -> Self {
        let (release, completed) = mpsc::channel();
        Self {
            ready: BTreeSet::new(),
            next: 0,
            world: VecDeque::new(),
            completed,
            release,
            pending: 0,
        }
    }
}

impl Work {
    pub(super) fn activate(&mut self, handle: &mut Handle) {
        if handle.work_order.is_none() && handle.queue.has_tasks() {
            let order = self.next;
            self.next = order.wrapping_add(1);
            self.ready.insert((order, handle.data.owner()));
            handle.work_order = Some(order);
        }
    }

    pub(super) fn deactivate(&mut self, handle: &mut Handle) {
        if let Some(order) = handle.work_order.take() {
            self.ready.remove(&(order, handle.data.owner()));
        }
    }

    pub(super) fn first(&self) -> Option<RegionId> {
        self.ready.first().map(|&(_, id)| id)
    }
}

impl Scheduler {
    /// Queue a task for the owning region. Unlike delayed callbacks these
    /// tasks can run between ticks without advancing the local clock.
    pub fn queue_task(
        &mut self,
        chunk: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        callback: impl FnOnce() + Send + 'static,
    ) -> QueueTask {
        self.queue_task_with_data(chunk, kind, priority, move |_| callback())
    }

    /// Resolve the mutable borrow when the task is claimed, after any
    /// queued migration, so it can never refer to a retired owner.
    pub fn queue_task_with_data(
        &mut self,
        chunk: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        callback: impl FnOnce(RegionDataMut<'_>) + Send + 'static,
    ) -> QueueTask {
        self.drain_work_releases();
        self.reserve_work(chunk);
        self.submit_work(chunk, kind, priority, callback, None)
    }

    pub(super) fn reserve_work(&mut self, chunk: ChunkPos) {
        let origin = self.regions.section_origin(chunk);
        self.hold(origin, chunks::QUEUE_HOLD);
        self.work.pending += 1;
    }

    pub(super) fn region_queue(&self, owner: RegionId) -> &RegionQueue {
        match self.in_flight.get(&owner) {
            Some(active) => &active.queue,
            None => &self.handles[&owner].queue,
        }
    }

    pub(super) fn submit_work(
        &mut self,
        chunk: ChunkPos,
        kind: QueueKind,
        priority: Priority,
        callback: impl FnOnce(RegionDataMut<'_>) + Send + 'static,
        ticket: Option<LoadTicket>,
    ) -> QueueTask {
        let origin = self.regions.section_origin(chunk);
        let owner = self.regions.owner(chunk).unwrap();
        let send = self.work.release.clone();
        let task = self.region_queue(owner).push_scoped(
            chunk,
            kind,
            priority,
            move |scope| {
                let scope = scope.expect("scheduler holds an exclusive region claim");
                callback(scope.data.view());
            },
            move || {
                // Cancellation can run on any thread, including a producer holding
                // its own locks. Never reenter the scheduler here.
                let _ = send.send((origin, ticket));
            },
        );
        self.enqueue(owner);
        task
    }

    pub(super) fn drain_work_releases(&mut self) {
        while let Ok((origin, ticket)) = self.work.completed.try_recv() {
            if let Some(ticket) = ticket {
                self.tickets.remove(ticket.chunk, ticket.id, ticket.level);
            }
            self.work.pending -= 1;
            self.unhold(origin, chunks::QUEUE_HOLD);
        }
    }
}
