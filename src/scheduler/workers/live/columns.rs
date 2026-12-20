//! Holder promotions, demotions and tick registration run on release of
//! the region claim. Gameplay can reuse those fields during its callback.
//! Pending status and tickets can change concurrently and stay live.
use super::{ChunkPos, ChunkState, RegionId, TickWorld};
use crate::ticket::FullChunkStatus;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::marker::PhantomData;

#[derive(Clone, Copy)]
pub(crate) struct Readiness {
    pub(crate) status: FullChunkStatus,
    pub(crate) tick_activation: u64,
}

impl From<ChunkState> for Readiness {
    fn from(column: ChunkState) -> Self {
        Self {
            status: column.status,
            tick_activation: column.tick_activation,
        }
    }
}

thread_local! {
    static LEVEL: Cell<*const TickWorld> = const { Cell::new(std::ptr::null()) };
    static READY: RefCell<HashMap<ChunkPos, Readiness>> = RefCell::default();
}

/// Bound to a single worker. Drop before processing requests or releasing
/// the claim, including unwinding through a failed game tick.
pub(crate) struct ColumnScope<'a>(PhantomData<&'a TickWorld>, PhantomData<*const ()>);

impl Drop for ColumnScope<'_> {
    fn drop(&mut self) {
        LEVEL.set(std::ptr::null());
    }
}

impl TickWorld {
    pub(crate) fn tick_columns<T>(
        &self,
        owner: RegionId,
        columns: impl ExactSizeIterator<Item = (ChunkPos, T)>,
        mut visit: impl FnMut(ChunkPos, T, FullChunkStatus, u64),
    ) -> Option<ColumnScope<'_>> {
        if columns.len() == 0 || !LEVEL.get().is_null() {
            return None;
        }
        READY.with_borrow_mut(|ready| {
            ready.clear();
            ready.reserve(columns.len());
            let state = self.lock();
            for (pos, value) in columns {
                if state.world.regions.owner(pos) == Some(owner)
                    && let Some(column) = state.world.chunk_state(pos)
                {
                    visit(pos, value, column.status, column.tick_activation);
                    ready.insert(pos, column.into());
                }
            }
        });
        LEVEL.set(std::ptr::from_ref(self));
        Some(ColumnScope(PhantomData, PhantomData))
    }

    // The claim is stable until this worker returns to the dispatcher.
    // A miss says nothing about ownership of a buffer or dormant column.
    pub(super) fn owns_tick_column(&self, pos: ChunkPos) -> bool {
        std::ptr::eq(LEVEL.get(), self) && READY.with_borrow(|ready| ready.contains_key(&pos))
    }

    pub(crate) fn tick_readiness(&self, pos: ChunkPos) -> Option<Readiness> {
        if std::ptr::eq(LEVEL.get(), self)
            && let Some(state) = READY.with_borrow(|ready| ready.get(&pos).copied())
        {
            return Some(state);
        }
        // Dormant queues, out-of-view neighbors and off-tick work.
        self.chunk_state(pos).map(Into::into)
    }
}
